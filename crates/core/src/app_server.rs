//! Opt-in Codex App Server transport. Never reuse the default CLI config or
//! credentials; Codex manages sign-in in a dedicated profile.
use crate::provider::{Event, Run};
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
        let mut cmd = Command::new(if cfg!(windows) { "codex.cmd" } else { "codex" });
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

pub fn start(root: PathBuf, account: String, prompt: String, resume: Option<String>) -> Run {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    thread::spawn(move || {
        let result = (|| {
            let mut server = Server::open(&root)?;
            server.initialize(&flag)?;
            if server.account(2, &flag)?.as_deref() != Some(account.as_str()) {
                return Err("Подключите исходный аккаунт Codex Streaming".into());
            }
            let cwd = root
                .join("workspace")
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let mut params = json!({"cwd":cwd,"sandbox":"read-only","approvalPolicy":"on-request","modelProvider":"openai"});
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
            server.send(json!({"id":4,"method":"turn/start","params":{"threadId":id,"input":[{"type":"text","text":prompt}],"cwd":cwd,"approvalPolicy":"on-request","sandboxPolicy":{"type":"readOnly","networkAccess":false}}}))?;
            let deadline = Instant::now() + Duration::from_secs(300);
            let mut turn = None;
            let mut events = TurnEvents::default();
            loop {
                if flag.load(Ordering::Relaxed) {
                    if let Some(turn) = &turn {
                        let _ = server.send(json!({"id":5,"method":"turn/interrupt","params":{"threadId":id,"turnId":turn}}));
                    }
                    return Ok(false);
                }
                let value = match server.next(deadline, &flag) {
                    Ok(value) => value,
                    Err(_) if flag.load(Ordering::Relaxed) => {
                        if let Some(turn) = &turn {
                            let _ = server.send(json!({"id":5,"method":"turn/interrupt","params":{"threadId":id,"turnId":turn}}));
                        }
                        return Ok(false);
                    }
                    Err(error) => return Err(error),
                };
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
