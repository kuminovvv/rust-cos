//! Catalog discovery through the official Codex app-server stdio protocol.
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub default_effort: String,
    pub efforts: Vec<String>,
    pub default: bool,
    pub image: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Options {
    pub fn args(&self) -> Result<Vec<String>, String> {
        let mut args = Vec::new();
        if let Some(model) = &self.model {
            if !safe_identifier(model) {
                return Err("Некорректный идентификатор модели".into());
            }
            args.push(format!("--model={model}"));
        }
        if let Some(effort) = &self.effort {
            if self.model.is_none() || !safe_identifier(effort) {
                return Err("Некорректный уровень рассуждений".into());
            }
            args.push("-c".into());
            args.push(format!("model_reasoning_effort={effort}"));
        }
        Ok(args)
    }
    pub fn validate(&self, models: &[Model], image: bool) -> Result<(), String> {
        self.args()?;
        if let Some(id) = &self.model {
            let model = models
                .iter()
                .find(|m| &m.id == id)
                .ok_or("Обновите список моделей и выберите доступную модель.")?;
            if self
                .effort
                .as_ref()
                .is_some_and(|effort| !model.efforts.contains(effort))
            {
                return Err("Выбранный уровень рассуждений не поддерживается этой моделью.".into());
            }
            if image && !model.image {
                return Err("Выбранная модель не поддерживает изображения.".into());
            }
        }
        Ok(())
    }
}

fn parse_page(value: &Value) -> Result<(Vec<Model>, Option<String>), String> {
    let data = value["data"]
        .as_array()
        .ok_or("Codex не вернул список моделей")?;
    let models = data
        .iter()
        .filter_map(|item| {
            if item["hidden"].as_bool() == Some(true) {
                return None;
            }
            let id = item["model"].as_str()?;
            if !safe_identifier(id) {
                return None;
            }
            let efforts = item["supportedReasoningEfforts"]
                .as_array()?
                .iter()
                .filter_map(|e| e["reasoningEffort"].as_str())
                .filter(|e| safe_identifier(e))
                .map(str::to_owned)
                .collect();
            Some(Model {
                id: id.into(),
                name: item["displayName"].as_str().unwrap_or(id).into(),
                default_effort: item["defaultReasoningEffort"].as_str().unwrap_or("").into(),
                efforts,
                default: item["isDefault"].as_bool().unwrap_or(false),
                image: item["inputModalities"]
                    .as_array()
                    .is_none_or(|a| a.iter().any(|v| v == "image")),
            })
        })
        .collect();
    Ok((models, value["nextCursor"].as_str().map(str::to_owned)))
}

pub fn discover(workspace: &Path) -> Result<Vec<Model>, String> {
    let mut command = Command::new(if cfg!(windows) { "codex.cmd" } else { "codex" });
    command
        .args(["app-server", "--listen", "stdio://"])
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Не удалось запустить Codex: {e}"))?;
    let result = (|| {
        let mut input = child.stdin.take().ok_or("Нет stdin")?;
        let output = child.stdout.take().ok_or("Нет stdout")?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut send = |v: Value| -> Result<(), String> {
            writeln!(input, "{v}")
                .and_then(|_| input.flush())
                .map_err(|e| e.to_string())
        };
        let receive = |id: u64| -> Result<Value, String> {
            loop {
                let remaining = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or("Время ожидания списка моделей истекло")?;
                let value = rx
                    .recv_timeout(remaining)
                    .map_err(|_| "Codex не вернул каталог моделей")?;
                if value["id"].as_u64() == Some(id) {
                    if value.get("error").is_some() {
                        return Err("Codex отклонил запрос каталога моделей".into());
                    }
                    return value
                        .get("result")
                        .cloned()
                        .ok_or("Пустой ответ Codex".into());
                }
            }
        };
        send(
            json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"rust-cos","version":env!("CARGO_PKG_VERSION")}}}),
        )?;
        receive(1)?;
        send(json!({"method":"initialized"}))?;
        let mut models = Vec::new();
        let mut cursor = None::<String>;
        for id in 2..22 {
            send(
                json!({"id":id,"method":"model/list","params":{"includeHidden":false,"limit":100,"cursor":cursor}}),
            )?;
            let (page, next) = parse_page(&receive(id)?)?;
            for model in page {
                if !models.iter().any(|m: &Model| m.id == model.id) {
                    models.push(model);
                }
            }
            if next.is_none() {
                return if models.is_empty() {
                    Err("Каталог Codex пуст".into())
                } else {
                    Ok(models)
                };
            }
            if cursor == next {
                return Err("Некорректная пагинация каталога".into());
            }
            cursor = next;
        }
        Err("Слишком большой каталог моделей".into())
    })();
    crate::provider::terminate_child(&mut child);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_advertised_models_and_efforts() {
        let (models, cursor) = parse_page(&json!({"data":[
            {"model":"test-model","displayName":"Test","hidden":false,"defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low"}],"inputModalities":["text"],"isDefault":true},
            {"model":"hidden","hidden":true}
        ],"nextCursor":"page-2"})).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(cursor.as_deref(), Some("page-2"));
        let options = Options {
            model: Some("test-model".into()),
            effort: Some("low".into()),
        };
        assert!(options.validate(&models, false).is_ok());
        assert!(options.validate(&models, true).is_err());
        assert_eq!(
            options.args().unwrap(),
            ["--model=test-model", "-c", "model_reasoning_effort=low"]
        );
        assert!(Options {
            effort: Some("high".into()),
            ..options.clone()
        }
        .validate(&models, false)
        .is_err());
        assert!(Options {
            model: Some("x&whoami".into()),
            effort: None
        }
        .args()
        .is_err());
    }
    #[test]
    #[ignore = "Requires installed authorized Codex"]
    fn live_catalog() {
        let temp = tempfile::tempdir().unwrap();
        let models = discover(temp.path()).unwrap();
        for model in &models {
            println!(
                "{}: {:?} default={}",
                model.id, model.efforts, model.default
            );
        }
        assert!(!models.is_empty());
    }
}
