//! Opt-in Codex App Server transport. Never reuse the default CLI config or
//! credentials; Codex manages sign-in in a dedicated profile.
use crate::provider::{AgentMcp, Approval, Event, Run};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

struct Server {
    _lock: File,
    child: Child,
    input: ChildStdin,
    rx: mpsc::Receiver<Value>,
}
impl Drop for Server {
    fn drop(&mut self) {
        crate::provider::terminate_child(&mut self.child);
    }
}
impl Server {
    fn open(root: &Path) -> Result<Self, String> {
        Self::open_with_mcp(root, None)
    }
    fn open_with_mcp(root: &Path, mcp_override: Option<&str>) -> Result<Self, String> {
        let home = root.join("profile");
        let work = root.join("workspace");
        std::fs::create_dir_all(&home)
            .and_then(|_| std::fs::create_dir_all(&work))
            .map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("session.lock"))
            .map_err(|_| "Не удалось открыть профиль Codex Streaming")?;
        lock.try_lock()
            .map_err(|_| "Профиль Codex Streaming уже используется")?;
        let mut cmd = if mcp_override.is_some() {
            Command::new(crate::provider::native_codex()?)
        } else {
            Command::new(if cfg!(windows) { "codex.cmd" } else { "codex" })
        };
        cmd.args(["app-server", "--listen", "stdio://"])
            .env("CODEX_HOME", &home)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env_remove("CODEX_ACCESS_TOKEN")
            .env_remove("OPENAI_BASE_URL")
            .current_dir(&work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(config) = mcp_override {
            cmd.arg("-c").arg(config);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| "Не удалось запустить Codex App Server")?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            crate::provider::terminate_child(&mut child);
            return Err("Не удалось открыть каналы Codex".into());
        };
        let (tx, rx) = mpsc::sync_channel(256);
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Self {
            _lock: lock,
            child,
            input,
            rx,
        })
    }
    fn send(&mut self, value: Value) -> Result<(), String> {
        writeln!(self.input, "{value}")
            .and_then(|_| self.input.flush())
            .map_err(|_| "Соединение с Codex закрыто".into())
    }
    fn next(&mut self, deadline: Instant, cancel: &AtomicBool) -> Result<Value, String> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Остановлено пользователем".into());
            }
            if Instant::now() >= deadline {
                return Err("Истекло время ожидания Codex".into());
            }
            match self.rx.recv_timeout(Duration::from_millis(80)) {
                Ok(value) => {
                    // No implicit permission approval or dynamic tool execution.
                    if value.get("method").is_some() && value.get("id").is_some() {
                        self.send(json!({"id":value["id"],"error":{"code":-32601,"message":"This client does not authorize server requests"}}))?;
                        continue;
                    }
                    return Ok(value);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err("Codex App Server завершился".into()),
            }
        }
    }
    fn request(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
        cancel: &AtomicBool,
    ) -> Result<Value, String> {
        self.send(json!({"id":id,"method":method,"params":params}))?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let value = self.next(deadline, cancel)?;
            if value["id"].as_u64() == Some(id) {
                return value
                    .get("result")
                    .cloned()
                    .ok_or_else(|| format!("Codex отклонил {method}"));
            }
        }
    }
    fn initialize(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        self.request(
            1,
            "initialize",
            json!({"clientInfo":{"name":"rust-cos-stream","version":env!("CARGO_PKG_VERSION")}}),
            cancel,
        )?;
        self.send(json!({"method":"initialized"}))
    }
    fn account(&mut self, id: u64, cancel: &AtomicBool) -> Result<Option<String>, String> {
        let value = self.request(id, "account/read", json!({"refreshToken":false}), cancel)?;
        if value["account"].is_null() {
            return Ok(None);
        }
        if value["account"]["type"] != "chatgpt" {
            return Err("Разрешён только вход через аккаунт ChatGPT".into());
        }
        value["account"]["email"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| Some(format!("{:x}", Sha256::digest(s.as_bytes()))))
            .ok_or("Codex не подтвердил аккаунт".into())
    }
}

pub enum ConnectionEvent {
    Browser(String),
    Done(Result<Option<String>, String>),
}
pub struct Connection {
    pub rx: mpsc::Receiver<ConnectionEvent>,
    pub cancel: Arc<AtomicBool>,
}
pub fn connect(root: PathBuf, login: bool) -> Connection {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    thread::spawn(move || {
        let result = (|| {
            let mut server = Server::open(&root)?;
            server.initialize(&flag)?;
            let account = server.account(2, &flag)?;
            if account.is_some() || !login {
                return Ok(account);
            }
            let response =
                server.request(3, "account/login/start", json!({"type":"chatgpt"}), &flag)?;
            let login_id = response["loginId"]
                .as_str()
                .ok_or("Нет идентификатора входа")?;
            let auth = response["authUrl"].as_str().ok_or("Нет адреса входа")?;
            let url = url::Url::parse(auth).map_err(|_| "Некорректный адрес входа")?;
            if url.scheme() != "https"
                || url.host_str() != Some("auth.openai.com")
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err("Неожиданный адрес авторизации Codex".into());
            }
            tx.send(ConnectionEvent::Browser(auth.to_owned()))
                .map_err(|_| "Окно входа закрыто")?;
            let deadline = Instant::now() + Duration::from_secs(300);
            loop {
                let value = server.next(deadline, &flag)?;
                if value["method"] == "account/login/completed"
                    && value["params"]["loginId"] == login_id
                {
                    if value["params"]["success"] != true {
                        return Err("Вход не подтверждён".into());
                    }
                    return server.account(4, &flag);
                }
            }
        })();
        let _ = tx.send(ConnectionEvent::Done(result));
    });
    Connection { rx, cancel }
}

#[derive(Default)]
struct TurnEvents {
    completed: HashSet<String>,
    active: Option<String>,
}
impl TurnEvents {
    fn handle(
        &mut self,
        value: &Value,
        thread: &str,
        turn: &str,
        tx: &mpsc::Sender<Event>,
    ) -> Result<Option<bool>, String> {
        let p = &value["params"];
        if p["threadId"] != thread {
            return Ok(None);
        }
        if value["method"] == "turn/completed" && p["turn"]["id"] == turn {
            return Ok(Some(p["turn"]["status"] == "completed"));
        }
        if p["turnId"] != turn {
            return Ok(None);
        }
        match value["method"].as_str().unwrap_or("") {
            "item/agentMessage/delta" => {
                let id = p["itemId"].as_str().ok_or("Нет идентификатора сообщения")?;
                if self.completed.contains(id) {
                    return Ok(None);
                }
                if self.active.as_deref().is_some_and(|a| a != id) {
                    return Err("Пересекающиеся потоки сообщений пока не поддерживаются".into());
                }
                self.active = Some(id.into());
                if let Some(delta) = p["delta"].as_str() {
                    let _ = tx.send(Event::Delta(delta.into()));
                }
            }
            "item/completed" if p["item"]["type"] == "agentMessage" => {
                let id = p["item"]["id"]
                    .as_str()
                    .ok_or("Нет идентификатора сообщения")?;
                if self.completed.insert(id.into()) {
                    let text = p["item"]["text"].as_str().ok_or("Нет текста ответа")?;
                    let _ = tx.send(Event::Answer(text.into()));
                    self.active = None;
                }
            }
            "item/completed"
                if p["item"]["type"] == "mcpToolCall"
                    && p["item"]["server"] == "rust_cos_grant" =>
            {
                let _ = tx.send(Event::Tool(crate::provider::tool_note(&p["item"])));
            }
            "item/started" => {
                let label = match p["item"]["type"].as_str().unwrap_or("") {
                    "commandExecution" => "Команда терминала",
                    "reasoning" => "Анализ задачи",
                    "mcpToolCall" => "Вызов MCP",
                    _ => "Работа агента",
                };
                let _ = tx.send(Event::Activity(label.into()));
            }
            _ => {}
        }
        Ok(None)
    }
}

fn scoped_approval(value: &Value, thread: &str, turn: &str, tool: &str) -> Option<Approval> {
    let p = &value["params"];
    let schema = &p["requestedSchema"];
    let message = p["message"].as_str()?;
    // Only a typed, one-shot approval form from the registered broker.
    // Arbitrary forms, URLs, device verification and other server requests are denied.
    (value["method"] == "mcpServer/elicitation/request"
        && value
            .get("id")
            .is_some_and(|id| id.is_string() || id.is_i64() || id.is_u64())
        && p["threadId"] == thread
        && p["turnId"] == turn
        && p["serverName"] == "rust_cos_grant"
        && p["mode"] == "form"
        && p["_meta"]["codex_approval_kind"] == "mcp_tool_call"
        && schema["type"] == "object"
        && schema["properties"]
            .as_object()
            .is_some_and(|v| v.is_empty())
        && schema
            .get("required")
            .is_none_or(|v| v.is_null() || v.as_array().is_some_and(|a| a.is_empty()))
        && !message.trim().is_empty()
        && message.len() <= 16384)
        .then(|| Approval::new(tool.to_owned(), message.to_owned()))
}

struct PendingApproval {
    id: Value,
    approval: Approval,
    deadline: Instant,
}
impl Drop for PendingApproval {
    fn drop(&mut self) {
        self.approval.expire();
    }
}

pub fn start(root: PathBuf, account: String, prompt: String, resume: Option<String>) -> Run {
    start_with_mcp(root, account, prompt, resume, None)
}
pub fn start_with_mcp(
    root: PathBuf,
    account: String,
    prompt: String,
    resume: Option<String>,
    mcp: Option<AgentMcp>,
) -> Run {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    thread::spawn(move || {
        let result = (|| {
            let dir = mcp
                .as_ref()
                .map(|_| tempfile::tempdir())
                .transpose()
                .map_err(|e| e.to_string())?;
            let config = mcp
                .as_ref()
                .zip(dir.as_ref())
                .map(|(mcp, dir)| mcp.prepare(dir.path()))
                .transpose()?;
            let mut server = Server::open_with_mcp(&root, config.as_deref())?;
            server.initialize(&flag)?;
            if server.account(2, &flag)?.as_deref() != Some(account.as_str()) {
                return Err("Подключите исходный аккаунт Codex Streaming".into());
            }
            let cwd = root
                .join("workspace")
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let mut params = json!({"cwd":cwd,"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user","modelProvider":"openai"});
            let method = if let Some(id) = &resume {
                if uuid::Uuid::parse_str(id).is_err() {
                    return Err("Некорректный идентификатор диалога".into());
                }
                params["threadId"] = json!(id);
                params["excludeTurns"] = json!(true);
                "thread/resume"
            } else {
                "thread/start"
            };
            let response = server.request(3, method, params, &flag)?;
            if response["sandbox"]["type"] != "readOnly"
                || response["sandbox"]
                    .get("networkAccess")
                    .is_some_and(|v| v != false)
                || response["approvalPolicy"] != "on-request"
                || (mcp.is_some() && response["approvalsReviewer"] != "user")
                || response["modelProvider"] != "openai"
                || response["cwd"]
                    .as_str()
                    .and_then(|p| Path::new(p).canonicalize().ok())
                    .as_ref()
                    != Some(&cwd)
            {
                return Err("Codex не подтвердил ограниченный режим работы".into());
            }
            let id = response["thread"]["id"]
                .as_str()
                .ok_or("Нет идентификатора диалога")?
                .to_owned();
            if uuid::Uuid::parse_str(&id).is_err() || resume.as_ref().is_some_and(|r| r != &id) {
                return Err("Codex вернул другой диалог".into());
            }
            let _ = tx.send(Event::Thread(id.clone()));
            // The server may emit notifications before the turn/start response.
            server.send(json!({"id":4,"method":"turn/start","params":{"threadId":id,"input":[{"type":"text","text":prompt}],"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user","sandboxPolicy":{"type":"readOnly","networkAccess":false}}}))?;
            let deadline = Instant::now() + Duration::from_secs(300);
            let mut turn = None;
            let mut events = TurnEvents::default();
            let mut pending: Option<PendingApproval> = None;
            let mut prompted = false;
            loop {
                if flag.load(Ordering::Relaxed) {
                    if let Some(turn) = &turn {
                        let _ = server.send(json!({"id":5,"method":"turn/interrupt","params":{"threadId":id,"turnId":turn}}));
                    }
                    return Ok(false);
                }
                if Instant::now() >= deadline {
                    return Err("Истекло время ожидания Codex".into());
                }
                // Process server notifications first so a resolved request cannot be
                // accepted from a stale dialog. Never send session/persistent approval.
                let value = match server.rx.recv_timeout(Duration::from_millis(80)) {
                    Ok(value) => value,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(request) = &pending {
                            if request.approval.decision().is_some()
                                || Instant::now() >= request.deadline
                            {
                                let allow = request.approval.decision() == Some(true)
                                    && Instant::now() < request.deadline
                                    && dir.as_ref().is_some_and(|dir| {
                                        OpenOptions::new()
                                            .write(true)
                                            .create_new(true)
                                            .open(dir.path().join("grant.approved"))
                                            .is_ok()
                                    });
                                server.send(json!({"id":request.id,"result":{"action":if allow {"accept"} else {"decline"},"content":if allow {json!({})} else {Value::Null}}}))?;
                                pending = None;
                            }
                        }
                        continue;
                    }
                    Err(_) => return Err("Codex App Server завершился".into()),
                };
                if value.get("method").is_some() && value.get("id").is_some() {
                    let approval = if !prompted {
                        turn.as_deref().zip(mcp.as_ref()).and_then(|(turn, mcp)| {
                            scoped_approval(&value, &id, turn, &mcp.grant.tool.name)
                        })
                    } else {
                        None
                    };
                    if let Some(approval) = approval {
                        prompted = true;
                        let _ = tx.send(Event::Approval(approval.clone()));
                        pending = Some(PendingApproval {
                            id: value["id"].clone(),
                            approval,
                            deadline: Instant::now() + Duration::from_secs(90),
                        });
                    } else if value["method"] == "mcpServer/elicitation/request" {
                        server.send(
                            json!({"id":value["id"],"result":{"action":"decline","content":null}}),
                        )?;
                    } else {
                        server.send(json!({"id":value["id"],"error":{"code":-32601,"message":"This client does not authorize server requests"}}))?;
                    }
                    continue;
                }
                if value["method"] == "serverRequest/resolved"
                    && value["params"]["threadId"] == id
                    && pending
                        .as_ref()
                        .is_some_and(|p| p.id == value["params"]["requestId"])
                {
                    pending = None;
                }
                if value["id"] == 4 {
                    let returned = value["result"]["turn"]["id"]
                        .as_str()
                        .ok_or("Codex не начал запрос")?;
                    if turn.as_deref().is_some_and(|t| t != returned) {
                        return Err("Не совпадает идентификатор запроса".into());
                    }
                    turn = Some(returned.to_owned());
                } else if value["method"] == "turn/started"
                    && value["params"]["threadId"] == id
                    && turn.is_none()
                {
                    turn = value["params"]["turn"]["id"].as_str().map(str::to_owned);
                }
                if let Some(turn) = &turn {
                    if let Some(ok) = events.handle(&value, &id, turn, &tx)? {
                        return Ok(ok && !events.completed.is_empty());
                    }
                }
            }
        })();
        match result {
            Ok(ok) => {
                let _ = tx.send(Event::Finished(ok));
            }
            Err(e) => {
                if !flag.load(Ordering::Relaxed) {
                    let _ = tx.send(Event::Error(e));
                }
                let _ = tx.send(Event::Finished(false));
            }
        }
    });
    Run { rx, cancel }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_approval_is_explicit_and_fails_closed() {
        let value = json!({"id":8,"method":"mcpServer/elicitation/request","params":{"threadId":"t","turnId":"v","serverName":"rust_cos_grant","mode":"form","message":"Call marker with {}?","_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"]},"requestedSchema":{"type":"object","properties":{}}}});
        assert!(scoped_approval(&value, "other", "v", "marker").is_none());
        assert!(scoped_approval(&value, "t", "other", "marker").is_none());
        for (field, bad) in [
            ("serverName", json!("other")),
            ("mode", json!("url")),
            ("_meta", json!({})),
            (
                "requestedSchema",
                json!({"type":"object","properties":{"x":{"type":"string"}}}),
            ),
        ] {
            let mut wrong = value.clone();
            wrong["params"][field] = bad;
            assert!(scoped_approval(&wrong, "t", "v", "marker").is_none());
        }
        let approval = scoped_approval(&value, "t", "v", "marker").unwrap();
        assert!(approval.pending());
        assert_eq!(approval.decision(), None);
        approval.respond(false);
        approval.respond(true);
        assert_eq!(approval.decision(), Some(false));
        let approval = scoped_approval(&value, "t", "v", "marker").unwrap();
        approval.expire();
        approval.respond(true);
        assert_eq!(approval.decision(), Some(false));
        let approval = scoped_approval(&value, "t", "v", "marker").unwrap();
        approval.respond(true);
        assert_eq!(approval.decision(), Some(true));
    }
    #[test]
    #[ignore = "Requires Codex and built fixture/bridge, no inference"]
    fn isolated_mcp_inventory() {
        let root = tempfile::tempdir().unwrap();
        let grant_dir = tempfile::tempdir().unwrap();
        let server_config = crate::mcp::ServerConfig {
            name: "fixture".into(),
            executable: std::env::var("RUST_COS_MCP_FIXTURE").unwrap(),
            args: vec![],
        };
        let job = crate::mcp::start(server_config.clone(), crate::mcp::Operation::List);
        let crate::mcp::Output::Catalog(tools) = job
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap()
        else {
            panic!("No catalog");
        };
        let tool = tools.into_iter().find(|t| t.name == "marker").unwrap();
        let mcp = AgentMcp {
            grant: crate::mcp::AgentGrant {
                server: server_config,
                tool,
            },
            bridge: PathBuf::from(std::env::var_os("RUST_COS_MCP_BRIDGE").unwrap()),
        };
        let config = mcp.prepare(grant_dir.path()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut server = Server::open_with_mcp(root.path(), Some(&config)).unwrap();
        server.initialize(&cancel).unwrap();
        assert_eq!(server.account(2, &cancel).unwrap(), None);
        let result = server
            .request(
                3,
                "mcpServerStatus/list",
                json!({"detail":"toolsAndAuthOnly"}),
                &cancel,
            )
            .unwrap();
        let broker = result["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "rust_cos_grant")
            .expect("Broker in app-server inventory");
        let tools = broker["tools"].as_object().unwrap();
        assert_eq!(tools.len(), 1);
        assert!(tools.contains_key("marker"));
        assert!(!grant_dir.path().join("grant.used").exists());
    }
    #[test]
    fn real_delta_contract_and_deduplication() {
        let (tx, rx) = mpsc::channel();
        let mut state = TurnEvents::default();
        let delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"t","turnId":"v","itemId":"a","delta":"hello"}});
        state.handle(&delta, "other", "v", &tx).unwrap();
        assert!(rx.try_recv().is_err());
        state.handle(&delta, "t", "v", &tx).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Event::Delta("hello".into()));
        let final_item = json!({"method":"item/completed","params":{"threadId":"t","turnId":"v","item":{"type":"agentMessage","id":"a","text":"hello!"}}});
        state.handle(&final_item, "t", "v", &tx).unwrap();
        state.handle(&final_item, "t", "v", &tx).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Event::Answer("hello!".into()));
        assert!(rx.try_recv().is_err());
        assert_eq!(state.handle(&json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"v","status":"completed"}}}),"t","v",&tx).unwrap(),Some(true));
    }
    #[test]
    #[ignore = "Requires installed Codex CLI; isolated profile, no inference"]
    fn isolated_handshake() {
        let root = tempfile::tempdir().unwrap();
        let conn = connect(root.path().into(), false);
        match conn.rx.recv_timeout(Duration::from_secs(40)).unwrap() {
            ConnectionEvent::Done(Ok(None)) => {}
            _ => panic!("Expected fresh profile without authorization"),
        }
    }
}
