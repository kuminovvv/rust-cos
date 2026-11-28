use base64::{engine::general_purpose::STANDARD, Engine};
use eframe::egui::{self, RichText, Ui};
use rust_cos_core::mcp::{self, Job, Operation, Output, ServerConfig};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, mpsc::TryRecvError};

#[derive(Default)]
pub struct DesktopUi {
    job: Option<Job>,
    operation: String,
    discard: bool,
    windows: Vec<Value>,
    selected: Option<usize>,
    preview: Option<egui::TextureHandle>,
    error: Option<String>,
    loaded: bool,
    x: i32,
    y: i32,
    input: String,
    status: Option<String>,
}
impl DesktopUi {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn clear(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
            self.discard = true;
        }
        self.windows.clear();
        self.selected = None;
        self.preview = None;
        self.error = None;
        self.loaded = false;
        self.input.clear();
        self.status = None;
    }
    fn start(&mut self, operation: &str, arguments: Value) {
        if self.busy() {
            return;
        }
        self.preview = None;
        self.error = None;
        self.operation = operation.into();
        self.status = None;
        self.discard = false;
        match std::env::current_exe() {
            Ok(exe) => {
                self.job = Some(mcp::start(
                    ServerConfig {
                        name: super::desktop_tools::SERVER.into(),
                        executable: exe.display().to_string(),
                        args: vec![super::desktop_tools::CONTROL_ARG.into()],
                    },
                    Operation::Call {
                        name: operation.into(),
                        arguments,
                    },
                ))
            }
            Err(_) => self.error = Some("Не удалось определить путь приложения".into()),
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            return;
        };
        let result = match job.rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Запрос прерван".into()),
        };
        self.job = None;
        if self.discard {
            self.discard = false;
            return;
        }
        match result {
            Ok(Output::Result(value)) if value["isError"] == false => {
                if self.operation == "capture_window" {
                    let result = value["content"]
                        .as_array()
                        .and_then(|c| {
                            c.iter()
                                .find(|v| v["type"] == "image" && v["mimeType"] == "image/jpeg")
                        })
                        .and_then(|v| v["data"].as_str())
                        .filter(|s| s.len() <= 800_000)
                        .ok_or_else(|| "Снимок отсутствует".to_string())
                        .and_then(|s| {
                            STANDARD
                                .decode(s)
                                .map_err(|_| "Некорректный снимок".to_string())
                        })
                        .and_then(|bytes| super::attachment_ui::decode_image(&bytes));
                    match result {
                        Ok(image) => {
                            self.preview = Some(ctx.load_texture(
                                "desktop-window-preview",
                                image,
                                egui::TextureOptions::LINEAR,
                            ))
                        }
                        Err(e) => self.error = Some(e),
                    }
                } else if self.operation == "list_windows" {
                    match value["content"][0]["text"]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
                    {
                        Some(windows) if windows.len() <= 128 => {
                            self.windows = windows;
                            self.loaded = true;
                        }
                        _ => self.error = Some("Некорректный список окон".into()),
                    }
                } else {
                    self.status = Some("Windows приняла действие. Обновите список или снимок для проверки результата.".into());
                    if let Some(window) = self.selected.and_then(|i| self.windows.get_mut(i)) {
                        match self.operation.as_str() {
                            "activate_window" => window["minimized"] = json!(false),
                            "minimize_window" => window["minimized"] = json!(true),
                            _ => {}
                        }
                    }
                    self.input.clear();
                }
            }
            Ok(Output::Result(value)) => {
                self.error = Some(
                    value["content"][0]["text"]
                        .as_str()
                        .unwrap_or("Ошибка Windows")
                        .to_owned(),
                )
            }
            Ok(_) => self.error = Some("Неожиданный ответ".into()),
            Err(e) => self.error = Some(e),
        }
    }
    pub fn show(&mut self, ui: &mut Ui, blocked: bool) {
        ui.label(RichText::new("Список окон и снимки остаются в этом окне настроек. Они не сохраняются в истории и не передаются модели.").size(13.0).color(super::ui::settings_muted(ui)));
        ui.add_space(8.0);
        if ui
            .add_enabled(
                !blocked && !self.busy() && cfg!(windows),
                super::ui::primary_button(ui, "Обновить список окон"),
            )
            .clicked()
        {
            self.windows.clear();
            self.selected = None;
            self.loaded = false;
            self.start("list_windows", json!({}));
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Выполняется…");
                if ui.button("Остановить").clicked() {
                    self.clear();
                }
            });
        }
        if self.loaded {
            ui.label(super::ui::section_title(&format!(
                "Окна · {}",
                self.windows.len()
            )));
            for (i, window) in self.windows.iter().enumerate() {
                let title = window["title"].as_str().unwrap_or("Без названия");
                let minimized = window["minimized"] == true;
                let label = if minimized {
                    format!("{title} · свёрнуто")
                } else {
                    title.to_owned()
                };
                if ui
                    .add_enabled(
                        !self.busy() && !blocked,
                        egui::Button::new(label)
                            .selected(self.selected == Some(i))
                            .wrap(),
                    )
                    .clicked()
                {
                    self.selected = Some(i);
                    self.preview = None;
                    self.error = None;
                    self.input.clear();
                    self.status = None;
                }
            }
        }
        if let Some(window) = self.selected.and_then(|i| self.windows.get(i)) {
            let arguments =
                json!({"handle":window["handle"],"pid":window["pid"],"title":window["title"]});
            let minimized = window["minimized"] == true;
            ui.add_space(8.0);
            ui.label(super::ui::section_title("Выбранное окно"));
            ui.label(window["title"].as_str().unwrap_or(""));
            if minimized {
                ui.label("Разверните окно и обновите список.");
            }
            if ui
                .add_enabled(
                    !blocked && !self.busy() && !minimized,
                    super::ui::primary_button(ui, "Сделать снимок"),
                )
                .clicked()
            {
                self.start("capture_window", arguments.clone());
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!blocked && !self.busy(), egui::Button::new("Активировать"))
                    .clicked()
                {
                    self.start("activate_window", arguments.clone());
                }
                if ui
                    .add_enabled(
                        !blocked && !self.busy() && !minimized,
                        egui::Button::new("Свернуть окно"),
                    )
                    .clicked()
                {
                    self.start("minimize_window", arguments.clone());
                }
            });
            ui.add_space(8.0);
            ui.collapsing("Действия с элементами окна", |ui| {
                ui.label("Координаты в физических пикселях от левого верхнего угла клиентской области (без заголовка и рамки). Поддерживаются стандартные кнопки и текстовые поля Windows, не глобальная мышь или клавиатура.");
                ui.add_enabled_ui(!blocked && !self.busy() && !minimized, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("X");
                        ui.add(egui::DragValue::new(&mut self.x).range(0..=32767));
                        ui.label("Y");
                        ui.add(egui::DragValue::new(&mut self.y).range(0..=32767));
                    });
                    let mut args = arguments.clone();
                    args["x"] = json!(self.x);
                    args["y"] = json!(self.y);
                    if ui.button("Нажать кнопку").clicked() { self.start("click_control", args.clone()); }
                    ui.add(egui::TextEdit::singleline(&mut self.input).hint_text("Обычный текст (не пароль)").desired_width(f32::INFINITY).char_limit(1024));
                    if ui.add_enabled(!self.busy() && !self.input.is_empty(), egui::Button::new("Вставить текст в поле")).clicked() {
                        args["text"] = json!(self.input);
                        self.start("insert_text",args);
                    }
                });
            });
        }
        if let Some(status) = &self.status {
            ui.label(status);
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(texture) = &self.preview {
            ui.add_space(8.0);
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x).min(320.0 / size.y).min(1.0);
            ui.add(egui::Image::new((texture.id(), size * scale)));
            if ui.button("Очистить снимок").clicked() {
                self.preview = None;
            }
        }
    }
}
