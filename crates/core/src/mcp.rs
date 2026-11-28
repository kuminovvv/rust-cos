//! Explicit, short-lived local stdio MCP sessions. No agent grants or
//! implicit server execution. A trusted executable runs as the Windows user.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 1024 * 1024;
pub const SETTINGS_KEY: &str = "mcp_local_servers_v1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    pub executable: String,
    pub args: Vec<String>,
}
impl ServerConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.is_empty()
            || self.name.len() > 48
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Имя: до 48 латинских букв, цифр, дефисов и подчёркиваний".into());
        }
        let p = Path::new(&self.executable);
        if !p.is_absolute()
            || !p.is_file()
            || (cfg!(windows) && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        {
            return Err(
                "Укажите абсолютный путь к существующему исполняемому файлу (.exe на Windows)"
                    .into(),
            );
        }
        if self.args.len() > 32
            || self.args.iter().any(|a| a.len() > 4096 || a.contains('\0'))
            || self.args.iter().map(String::len).sum::<usize>() > 16000
        {
            return Err("Слишком много аргументов или недопустимый аргумент".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
}

/// A snapshot of one explicitly selected tool. Never persisted as a grant.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentGrant {
    pub server: ServerConfig,
    pub tool: Tool,
}

impl AgentGrant {
    pub fn validate(&self) -> Result<(), String> {
        self.server.validate()?;
        if self.tool.name.is_empty()
            || self.tool.name.len() > 128
            || !self
                .tool
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || !self.tool.input_schema.is_object()
            || serde_json::to_vec(self)
                .map_err(|_| "Некорректное разрешение")?
                .len()
                > LIMIT
        {
            return Err("Инструмент не подходит для разрешения агента".into());
        }
        Ok(())
    }
}

/// The broker exposes only the selected tool and accepts at most one call
/// across restarts of this broker for the current turn. The server itself
/// remains a trusted local executable, not a sandboxed process.
pub fn serve_agent_bridge(path: &Path) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|_| "Разрешение недоступно")?;
    let mut data = Vec::new();
    file.take((LIMIT + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| "Разрешение недоступно")?;
    if data.len() > LIMIT {
        return Err("Разрешение слишком большое".into());
    }
    let grant: AgentGrant = serde_json::from_slice(&data).map_err(|_| "Некорректное разрешение")?;
    grant.validate()?;
    let marker = path.with_extension("used");
    let approved = path.with_extension("approved");
    let mut input = std::io::BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stdout().lock();
    let mut initialized = false;
    let mut negotiated = false;
    loop {
        let mut line = Vec::new();
        let n = (&mut input)
            .take((LIMIT + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| "Канал агента закрыт")?;
        if n == 0 {
            return Ok(());
        }
        if n > LIMIT || !line.ends_with(b"\n") {
            return Err("Некорректный запрос агента".into());
        }
        let request: Value = serde_json::from_slice(&line).map_err(|_| "Некорректный JSON-RPC")?;
        if request["jsonrpc"] != "2.0" {
            return Err("Некорректный JSON-RPC".into());
        }
        let method = request["method"].as_str().unwrap_or("");
        let Some(id) = request.get("id") else {
            if method == "notifications/initialized" && negotiated {
                initialized = true;
            }
            continue;
        };
        let params = &request["params"];
        let result: Result<Value, String> = match method {
            "initialize" if !negotiated => {
                negotiated = true;
                let version = params["protocolVersion"]
                    .as_str()
                    .filter(|v| {
                        matches!(
                            *v,
                            "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
                        )
                    })
                    .unwrap_or("2025-11-25");
                Ok(
                    json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"rust-cos-grant","version":env!("CARGO_PKG_VERSION")}}),
                )
            }
            "ping" => Ok(json!({})),
            "tools/list" if initialized => Ok(json!({"tools":[grant.tool]})),
            "tools/call" if initialized => (|| {
                if params["name"] != grant.tool.name {
                    return Err("Tool not granted".into());
                }
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                if !arguments.is_object() {
                    return Err("Arguments must be an object".into());
                }
                if !approved.is_file() {
                    return Err("Explicit human approval is required".into());
                }
                // Atomic one-shot reservation across broker subprocess restarts.
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&marker)
                    .map_err(|_| "Grant already used or unavailable".to_string())?;
                let mut session = Session::open(&grant.server, Arc::new(AtomicBool::new(false)))?;
                session.initialize()?;
                let tools = session.list()?;
                if !tools.iter().any(|t| t == &grant.tool) {
                    return Err("Tool definition changed; approve again".into());
                }
                session.request(
                    "tools/call",
                    json!({"name":grant.tool.name,"arguments":arguments}),
                )
            })(),
            _ => Err("Capability not granted".into()),
        };
        let response = match result {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(message) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}})
            }
        };
        if response.to_string().len() > LIMIT {
            return Err("Ответ инструмента слишком большой".into());
        }
        writeln!(output, "{response}")
            .and_then(|_| output.flush())
            .map_err(|_| "Канал агента закрыт")?;
    }
}
#[derive(Debug)]
pub enum Output {
    Catalog(Vec<Tool>),
    Result(Value),
}
pub enum Operation {
    List,
    Call { name: String, arguments: Value },
}
pub struct Job {
    pub rx: mpsc::Receiver<Result<Output, String>>,
    pub cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Session {
    child: Child,
    writer: mpsc::SyncSender<Value>,
    reader: mpsc::Receiver<Result<Value, String>>,
    next_id: u64,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    _directory: tempfile::TempDir,
}
impl Drop for Session {
    fn drop(&mut self) {
        crate::provider::terminate_child(&mut self.child);
    }
}
impl Session {
    fn open(config: &ServerConfig, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        config.validate()?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Остановлено".into());
        }
        let directory = tempfile::tempdir().map_err(|_| "Не удалось создать временную папку")?;
        let exe = Path::new(&config.executable)
            .canonicalize()
            .map_err(|_| "Файл сервера недоступен")?;
        let mut cmd = Command::new(exe);
        cmd.args(&config.args)
            .current_dir(directory.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Only runtime basics; no inherited API keys, account tokens or custom variables.
        for key in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "PATH",
            "COMSPEC",
            "PATHEXT",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd.spawn().map_err(|_| "Не удалось запустить MCP-сервер")?;
        let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            crate::provider::terminate_child(&mut child);
            return Err("Не удалось открыть каналы MCP".into());
        };
        let (writer, messages) = mpsc::sync_channel::<Value>(16);
        thread::spawn(move || {
            while let Ok(value) = messages.recv() {
                if writeln!(input, "{value}")
                    .and_then(|_| input.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let (tx, reader) = mpsc::sync_channel(16);
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut line = Vec::new();
                match (&mut reader)
                    .take((LIMIT + 1) as u64)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) => break,
                    Ok(_) if line.len() <= LIMIT && line.ends_with(b"\n") => {
                        match serde_json::from_slice(&line) {
                            Ok(value) => {
                                if tx.send(Ok(value)).is_err() {
                                    break;
                                }
                            }
                            Err(_) => {
                                let _ = tx.send(Err("Некорректный JSON-RPC от сервера".into()));
                                break;
                            }
                        }
                    }
                    _ => {
                        let _ = tx.send(Err("Ответ MCP превышает лимит или оборван".into()));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            child,
            writer,
            reader,
            next_id: 0,
            deadline: Instant::now() + Duration::from_secs(30),
            cancel,
            _directory: directory,
        })
    }
    fn send(&self, value: Value) -> Result<(), String> {
        if value.to_string().len() > 65536 {
            return Err("Запрос MCP слишком большой".into());
        }
        self.writer
            .try_send(value)
            .map_err(|_| "Канал MCP закрыт или переполнен".into())
    }
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Остановлено".into());
            }
            if Instant::now() >= self.deadline {
                return Err("Сервер не ответил за 30 секунд".into());
            }
            match self.reader.recv_timeout(Duration::from_millis(80)) {
                Ok(Ok(v)) => {
                    if v["jsonrpc"] != "2.0" {
                        return Err("Некорректная версия JSON-RPC".into());
                    }
                    if v.get("method").is_some() && v.get("id").is_some() {
                        if v["method"] == "ping" {
                            self.send(json!({"jsonrpc":"2.0","id":v["id"],"result":{}}))?;
                        } else {
                            self.send(json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Client capability not granted"}}))?;
                        }
                    } else if v["id"] == id {
                        return v
                            .get("result")
                            .cloned()
                            .ok_or_else(|| format!("Сервер отклонил {method}"));
                    }
                }
                Ok(Err(e)) => return Err(e),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err("MCP-сервер завершился".into()),
            }
        }
    }
    fn initialize(&mut self) -> Result<(), String> {
        let result = self.request("initialize", json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"rust-cos","version":env!("CARGO_PKG_VERSION")}}))?;
        if !matches!(
            result["protocolVersion"].as_str(),
            Some("2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05")
        ) {
            return Err("Версия протокола MCP не поддерживается".into());
        }
        if !result["capabilities"]["tools"].is_object() {
            return Err("Сервер не предоставляет инструменты".into());
        }
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
    }
    fn list(&mut self) -> Result<Vec<Tool>, String> {
        let mut tools = Vec::new();
        let mut names = HashSet::new();
        let mut cursors = HashSet::new();
        let mut params = json!({});
        for _ in 0..16 {
            let value = self.request("tools/list", params)?;
            let page: Vec<Tool> = serde_json::from_value(value["tools"].clone())
                .map_err(|_| "Некорректный каталог MCP")?;
            for tool in page {
                if tool.name.is_empty()
                    || tool.name.len() > 256
                    || tool.description.len() > 16384
                    || !tool.input_schema.is_object()
                    || !names.insert(tool.name.clone())
                    || tools.len() >= 256
                {
                    return Err(
                        "Каталог MCP превышает лимит или содержит некорректный инструмент".into(),
                    );
                }
                tools.push(tool);
            }
            match value.get("nextCursor") {
                None | Some(Value::Null) => return Ok(tools),
                Some(Value::String(cursor))
                    if cursor.len() <= 4096 && cursors.insert(cursor.clone()) =>
                {
                    params = json!({"cursor":cursor})
                }
                _ => return Err("Некорректная пагинация MCP".into()),
            }
        }
        Err("Слишком много страниц MCP".into())
    }
}

pub fn start(config: ServerConfig, operation: Operation) -> Job {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    thread::spawn(move || {
        let result = (|| {
            let mut session = Session::open(&config, flag)?;
            session.initialize()?;
            let tools = session.list()?;
            match operation {
                Operation::List => Ok(Output::Catalog(tools)),
                Operation::Call { name, arguments } => {
                    if !arguments.is_object() || !tools.iter().any(|t| t.name == name) {
                        return Err(
                            "Выберите существующий инструмент и JSON-объект аргументов".into()
                        );
                    }
                    if session.cancel.load(Ordering::Relaxed) {
                        return Err("Остановлено".into());
                    }
                    let result = session
                        .request("tools/call", json!({"name":name,"arguments":arguments}))?;
                    Ok(Output::Result(result))
                }
            }
        })();
        let _ = tx.send(result);
    });
    Job { rx, cancel }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires built mcp_fixture example"]
    fn live_stdio_fixture() {
        let executable = std::env::var("RUST_COS_MCP_FIXTURE").unwrap();
        let config = ServerConfig {
            name: "fixture".into(),
            executable,
            args: vec![],
        };
        let list = start(config.clone(), Operation::List);
        match list
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap()
        {
            Output::Catalog(tools) => assert_eq!(
                tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
                vec!["echo", "marker"]
            ),
            _ => panic!("Expected catalog"),
        }
        let call = start(
            config.clone(),
            Operation::Call {
                name: "echo".into(),
                arguments: json!({"text":"RUST_COS_MCP_OK"}),
            },
        );
        match call
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap()
        {
            Output::Result(v) => assert_eq!(v["content"][0]["text"], "RUST_COS_MCP_OK"),
            _ => panic!("Expected tool result"),
        }
        let invalid = start(
            config.clone(),
            Operation::Call {
                name: "unknown".into(),
                arguments: json!({}),
            },
        );
        assert!(invalid
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .is_err());
        let slow = start(
            ServerConfig {
                args: vec!["--slow".into()],
                ..config
            },
            Operation::List,
        );
        std::thread::sleep(Duration::from_millis(300));
        slow.cancel.store(true, Ordering::Relaxed);
        assert!(slow
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_err());
    }
    #[test]
    fn configuration_rejects_relative_and_invalid_names() {
        let mut config = ServerConfig {
            name: "test".into(),
            executable: "cmd.exe".into(),
            args: vec![],
        };
        assert!(config.validate().is_err());
        config.executable = std::env::current_exe().unwrap().display().to_string();
        assert!(config.validate().is_ok());
        config.name = "bad.name".into();
        assert!(config.validate().is_err());
    }
}
