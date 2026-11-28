use super::ui;
use eframe::egui::{self, RichText, TextEdit, Ui};
use rust_cos_core::{
    mcp::{self, AgentGrant, Job, Operation, Output, ServerConfig, Tool},
    Store,
};
use std::sync::{atomic::Ordering, mpsc::TryRecvError};

pub struct McpUi {
    servers: Vec<ServerConfig>,
    selected: Option<usize>,
    name: String,
    executable: String,
    args: String,
    adding: bool,
    job: Option<Job>,
    tools: Vec<Tool>,
    tool: Option<usize>,
    arguments: String,
    result: Option<String>,
    error: Option<String>,
    trusted: bool,
    grant: Option<(i64, AgentGrant)>,
}

impl McpUi {
    pub fn new(store: &Store) -> Self {
        let (servers, error) = match store.setting(mcp::SETTINGS_KEY) {
            Ok(Some(raw)) => match serde_json::from_str::<Vec<ServerConfig>>(&raw) {
                Ok(servers) if servers.len() <= 32 => (servers, None),
                _ => (vec![], Some("Не удалось прочитать список MCP".into())),
            },
            Ok(None) => (vec![], None),
            Err(e) => (vec![], Some(e.to_string())),
        };
        Self {
            servers,
            selected: None,
            name: String::new(),
            executable: String::new(),
            args: "[]".into(),
            adding: false,
            job: None,
            tools: vec![],
            tool: None,
            arguments: "{}".into(),
            result: None,
            error,
            trusted: false,
            grant: None,
        }
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn revoke(&mut self) {
        self.grant = None;
    }
    pub fn pending(&self, chat: Option<i64>) -> Option<String> {
        self.grant
            .as_ref()
            .filter(|(id, _)| Some(*id) == chat)
            .map(|(_, g)| format!("{} / {}", g.server.name, g.tool.name))
    }
    pub fn take_grant(&mut self, chat: i64) -> Option<AgentGrant> {
        self.grant
            .take()
            .filter(|(id, _)| *id == chat)
            .map(|(_, g)| g)
    }
    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let result = match job.rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Операция MCP прервана".into()),
        };
        self.job = None;
        match result {
            Ok(Output::Catalog(tools)) => {
                self.tools = tools;
                self.tool = None;
                self.result = Some(format!("Инструментов получено: {}", self.tools.len()));
            }
            Ok(Output::Result(value)) => {
                self.result = Some(serde_json::to_string_pretty(&value).unwrap_or_default());
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn reset(&mut self) {
        self.tools.clear();
        self.tool = None;
        self.result = None;
        self.error = None;
        self.trusted = false;
        self.arguments = "{}".into();
    }
    fn persist(store: &Store, servers: &[ServerConfig]) -> Result<(), String> {
        let json = serde_json::to_string(servers).map_err(|e| e.to_string())?;
        store
            .set_setting(mcp::SETTINGS_KEY, &json)
            .map_err(|e| e.to_string())
    }
    fn save(&mut self, store: &Store) -> Result<(), String> {
        let config = ServerConfig {
            name: self.name.trim().into(),
            executable: self.executable.trim().into(),
            args: serde_json::from_str(&self.args)
                .map_err(|_| "Аргументы должны быть JSON-массивом строк")?,
        };
        config.validate()?;
        if self.servers.len() >= 32
            || self
                .servers
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&config.name))
        {
            return Err("Имя уже используется или достигнут лимит серверов".into());
        }
        let mut updated = self.servers.clone();
        updated.push(config);
        Self::persist(store, &updated)?;
        self.servers = updated;
        self.selected = Some(self.servers.len() - 1);
        self.adding = false;
        self.name.clear();
        self.executable.clear();
        self.args = "[]".into();
        self.reset();
        Ok(())
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        store: &Store,
        agent_active: bool,
        chat: Option<i64>,
    ) -> bool {
        let mut leave = false;
        let busy = self.busy();
        ui.label(RichText::new("Локальные MCP-серверы").strong());
        ui.label(RichText::new("Проверяйте инструменты вручную. Один вызов агента доступен экспериментально в чате Codex Streaming · Beta с дополнительным подтверждением от Codex. Обычный Codex CLI не поддерживает интерактивное подтверждение.").color(super::ui::settings_muted(ui)).size(13.0));
        if let Some(label) = self.pending(chat) {
            ui.horizontal(|ui| {
                ui.label(format!("Разрешено: {label}"));
                if ui.button("Отозвать").clicked() {
                    self.revoke();
                }
            });
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(!busy && !agent_active, |ui| {
            if self.servers.is_empty() {
                ui.label("Нет добавленных серверов");
            }
            for i in 0..self.servers.len() {
                if ui
                    .selectable_label(self.selected == Some(i), &self.servers[i].name)
                    .clicked()
                {
                    self.selected = Some(i);
                    self.adding = false;
                    self.reset();
                }
            }
            if ui.button("Добавить сервер").clicked() {
                self.adding = true;
                self.selected = None;
                self.reset();
            }
        });
        ui.separator();
        if self.adding {
            ui.label("Имя сервера");
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text("my-server")
                    .desired_width(f32::INFINITY),
            );
            ui.label("Путь к исполняемому файлу (.exe)");
            ui.add(
                TextEdit::singleline(&mut self.executable)
                    .hint_text("C:\\path\\server.exe")
                    .desired_width(f32::INFINITY),
            );
            ui.label("Аргументы (JSON-массив строк)");
            ui.add(
                TextEdit::multiline(&mut self.args)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui.label(RichText::new("Не указывайте токены или пароли в аргументах. Конфигурация хранится локально без шифрования.").color(super::ui::settings_muted(ui)).size(12.0));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !busy && !agent_active,
                        super::ui::primary_button(ui, "Сохранить сервер"),
                    )
                    .clicked()
                {
                    if let Err(e) = self.save(store) {
                        self.error = Some(e);
                    }
                }
                if ui.button("Отмена").clicked() {
                    self.adding = false;
                    self.reset();
                }
            });
        } else if let Some(i) = self.selected.filter(|i| *i < self.servers.len()) {
            let server = self.servers[i].clone();
            ui.label(super::ui::section_title(&server.name));
            ui.label(RichText::new(&server.executable).size(12.0));
            ui.label(
                RichText::new(serde_json::to_string(&server.args).unwrap_or_default()).size(12.0),
            );
            ui.label(
                "Внешний процесс работает с правами вашего пользователя, вне песочницы Codex.",
            );
            let trust_changed = ui
                .add_enabled(
                    !busy && !agent_active,
                    egui::Checkbox::new(
                        &mut self.trusted,
                        "Я доверяю этому исполняемому файлу и аргументам",
                    ),
                )
                .changed();
            if trust_changed && !self.trusted {
                self.revoke();
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !busy && !agent_active && self.trusted,
                        ui::primary_button(ui, "Получить инструменты"),
                    )
                    .clicked()
                {
                    self.tools.clear();
                    self.tool = None;
                    self.result = None;
                    self.error = None;
                    self.job = Some(mcp::start(server.clone(), Operation::List));
                }
                if ui
                    .add_enabled(!busy && !agent_active, egui::Button::new("Удалить сервер"))
                    .clicked()
                {
                    let mut updated = self.servers.clone();
                    updated.remove(i);
                    match Self::persist(store, &updated) {
                        Ok(()) => {
                            self.revoke();
                            self.servers = updated;
                            self.selected = None;
                            self.reset();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            });
            if !self.tools.is_empty() {
                ui.add_space(8.0);
                ui.label(super::ui::section_title("Инструменты"));
                for (index, tool) in self.tools.iter().enumerate() {
                    if ui
                        .add_enabled(
                            !busy && !agent_active,
                            egui::Button::new(&tool.name).selected(self.tool == Some(index)),
                        )
                        .clicked()
                    {
                        self.tool = Some(index);
                        self.arguments = "{}".into();
                        self.result = None;
                        self.error = None;
                    }
                }
                if let Some(tool) = self.tool.and_then(|index| self.tools.get(index)) {
                    ui.label(&tool.description);
                    ui.collapsing("Схема аргументов", |ui| {
                        ui.label(
                            RichText::new(
                                serde_json::to_string_pretty(&tool.input_schema)
                                    .unwrap_or_default(),
                            )
                            .monospace()
                            .size(12.0),
                        );
                    });
                    ui.label(RichText::new("Для следующего сообщения потокового чата: один вызов с дополнительным подтверждением. Результат попадёт в локальную историю.").size(12.0).color(super::ui::settings_muted(ui)));
                    if ui
                        .add_enabled(
                            !busy && !agent_active && self.trusted && chat.is_some(),
                            egui::Button::new("Разрешить один вызов агенту"),
                        )
                        .clicked()
                    {
                        let grant = AgentGrant {
                            server: server.clone(),
                            tool: tool.clone(),
                        };
                        match grant.validate() {
                            Ok(()) => {
                                self.grant = chat.map(|id| (id, grant));
                                leave = true;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                    ui.label("Аргументы вызова (JSON)");
                    ui.add_enabled(
                        !busy && !agent_active,
                        TextEdit::multiline(&mut self.arguments)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    if ui
                        .add_enabled(
                            !busy && !agent_active && self.trusted,
                            ui::primary_button(ui, "Выполнить инструмент"),
                        )
                        .clicked()
                    {
                        match serde_json::from_str::<serde_json::Value>(&self.arguments) {
                            Ok(arguments) if arguments.is_object() => {
                                self.result = None;
                                self.error = None;
                                self.job = Some(mcp::start(
                                    server,
                                    Operation::Call {
                                        name: tool.name.clone(),
                                        arguments,
                                    },
                                ));
                            }
                            _ => self.error = Some("Аргументы должны быть JSON-объектом".into()),
                        }
                    }
                }
            }
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Запрос MCP…");
                if ui.button("Остановить").clicked() {
                    self.cancel();
                }
            });
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        if let Some(result) = &self.result {
            ui.separator();
            ui.label(super::ui::section_title("Результат"));
            ui.label(RichText::new(result).monospace().size(12.0));
            if ui.button("Копировать результат").clicked() {
                ui.ctx().copy_text(result.clone());
            }
        }
        leave
    }
}
