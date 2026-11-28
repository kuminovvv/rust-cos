#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui::{self, TextEdit};
use rust_cos_core::{
    attachments::{Attachment, MAX_ATTACHMENTS},
    models::{self, Model, Options},
    provider::{self, Event, Run},
    Chat, Message, Store,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};
mod attachment_ui;
mod design;
mod icons;
mod plan_ui;
mod stream_ui;
mod ui;

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([760.0, 520.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Rust CoS",
        opts,
        Box::new(|cc| {
            ui::configure_fonts(&cc.egui_ctx);
            let dir = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("RustCoS");
            std::fs::create_dir_all(dir.join("workspace"))?;
            let store = Store::open(dir.join("history.sqlite"))?;
            let app = App::new(store, dir.join("workspace"));
            ui::configure_style(&cc.egui_ctx, app.dark);
            Ok(Box::new(app))
        }),
    )
}

struct App {
    store: Store,
    chats: Vec<Chat>,
    selected: Option<i64>,
    current: Option<Chat>,
    messages: Vec<Message>,
    search: String,
    prompt: String,
    workspace: String,
    status: String,
    active: Option<(i64, Run)>,
    dark: bool,
    sidebar: bool,
    inspector: bool,
    focus_search: bool,
    settings: bool,
    allow_write: bool,
    error: Option<String>,
    confirm_delete: bool,
    import_path: String,
    import_account: String,
    projects: Vec<String>,
    markdown: egui_commonmark::CommonMarkCache,
    drafts: HashMap<i64, String>,
    rename: Option<(i64, String)>,
    saved_preferences: (bool, bool, bool, String),
    closing: bool,
    project_picker: Option<ProjectPicker>,
    export_picker: Option<(i64, String)>,
    pending_attachments: Vec<Attachment>,
    attachment_drafts: HashMap<i64, Vec<Attachment>>,
    provider_options: Options,
    models: Vec<Model>,
    model_request: Option<mpsc::Receiver<Result<Vec<Model>, String>>>,
    model_error: Option<String>,
    model_picker: bool,
    plan: plan_ui::PlanUi,
    streaming: String,
    attachment_preview: Option<attachment_ui::Preview>,
    stream: stream_ui::StreamUi,
}

#[derive(Clone, Copy)]
enum PickerPurpose {
    Project(bool),
    Attach(Option<i64>),
    Import,
}

struct ProjectPicker {
    path: String,
    purpose: PickerPurpose,
    directories: Vec<PathBuf>,
    files: Vec<PathBuf>,
    error: Option<String>,
}

impl ProjectPicker {
    fn new(path: String, purpose: PickerPurpose) -> Self {
        let mut picker = Self {
            path,
            purpose,
            directories: Vec::new(),
            files: Vec::new(),
            error: None,
        };
        picker.refresh();
        picker
    }
    fn refresh(&mut self) {
        self.directories.clear();
        self.files.clear();
        self.error = None;
        match std::fs::read_dir(self.path.trim()) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    if let Ok(kind) = entry.file_type() {
                        if kind.is_dir() {
                            self.directories.push(entry.path());
                        } else if kind.is_file()
                            && !matches!(self.purpose, PickerPurpose::Project(_))
                        {
                            self.files.push(entry.path());
                        }
                    }
                }
                self.directories.sort();
                self.files.sort();
            }
            Err(e) => self.error = Some(format!("Не удалось открыть папку: {e}")),
        }
    }
}

impl App {
    fn new(store: Store, workspace: PathBuf) -> Self {
        let plan = plan_ui::PlanUi::new(
            &workspace
                .parent()
                .unwrap_or(&workspace)
                .join("subscription"),
        );
        let stream = stream_ui::StreamUi::new(
            workspace
                .parent()
                .unwrap_or(&workspace)
                .join("codex-stream"),
        );
        let dark = store.setting("theme").ok().flatten().as_deref() != Some("light");
        let sidebar = store.setting("sidebar").ok().flatten().as_deref() != Some("0");
        let inspector = store.setting("inspector").ok().flatten().as_deref() != Some("0");
        let workspace = store
            .setting("workspace")
            .ok()
            .flatten()
            .filter(|p| PathBuf::from(p).is_dir())
            .unwrap_or_else(|| workspace.display().to_string());
        let provider_options = Options {
            model: store
                .setting("codex_model")
                .ok()
                .flatten()
                .filter(|s| !s.is_empty()),
            effort: store
                .setting("codex_effort")
                .ok()
                .flatten()
                .filter(|s| !s.is_empty()),
        };
        let mut s = Self {
            store,
            chats: vec![],
            selected: None,
            current: None,
            messages: vec![],
            search: String::new(),
            prompt: String::new(),
            workspace: workspace.clone(),
            status: "Готово к работе".into(),
            active: None,
            dark,
            sidebar,
            inspector,
            focus_search: false,
            settings: false,
            allow_write: false,
            error: None,
            confirm_delete: false,
            import_path: String::new(),
            import_account: String::new(),
            projects: vec![],
            markdown: Default::default(),
            drafts: HashMap::new(),
            rename: None,
            saved_preferences: (dark, sidebar, inspector, workspace),
            closing: false,
            project_picker: None,
            export_picker: None,
            pending_attachments: Vec::new(),
            attachment_drafts: HashMap::new(),
            provider_options,
            models: Vec::new(),
            model_request: None,
            model_error: None,
            model_picker: false,
            plan,
            streaming: String::new(),
            attachment_preview: None,
            stream,
        };
        s.reload();
        if let Some(id) = s.chats.first().map(|c| c.id) {
            s.select(id)
        }
        s
    }
    fn reload(&mut self) {
        match self.store.chats(&self.search) {
            Ok(v) => self.chats = v,
            Err(e) => self.error = Some(e.to_string()),
        }
        match self.store.projects() {
            Ok(v) => self.projects = v,
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn select(&mut self, id: i64) {
        if self.selected != Some(id) {
            self.attachment_preview = None;
            if let Some(previous) = self.selected {
                self.drafts
                    .insert(previous, std::mem::take(&mut self.prompt));
                self.attachment_drafts
                    .insert(previous, std::mem::take(&mut self.pending_attachments));
            }
            self.prompt = self.drafts.remove(&id).unwrap_or_default();
            self.pending_attachments = self.attachment_drafts.remove(&id).unwrap_or_default();
            self.allow_write = false;
        }
        self.selected = Some(id);
        self.current = self
            .store
            .chats("")
            .ok()
            .and_then(|v| v.into_iter().find(|c| c.id == id));
        self.confirm_delete = false;
        match self.store.messages(id) {
            Ok(v) => self.messages = v,
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn new_chat(&mut self) {
        if !PathBuf::from(&self.workspace).is_dir() {
            self.error = Some("Выберите существующую рабочую папку в настройках.".into());
            self.settings = true;
            return;
        }
        match self.store.new_chat(&self.workspace) {
            Ok(id) => {
                self.search.clear();
                self.reload();
                self.select(id)
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn new_plan_chat(&mut self, account: &str) {
        if self.active.is_some() || self.plan.connection(account).is_none() {
            return;
        }
        match self.store.new_plan_chat(account) {
            Ok(id) => {
                self.search.clear();
                self.reload();
                self.select(id);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn new_stream_chat(&mut self, account: &str) {
        if self.active.is_some() || self.stream.busy() {
            return;
        }
        match self.store.new_stream_chat(account) {
            Ok(id) => {
                self.search.clear();
                self.reload();
                self.select(id);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn choose_project(&mut self, start_chat: bool) {
        self.project_picker = Some(ProjectPicker::new(
            self.workspace.clone(),
            PickerPurpose::Project(start_chat),
        ));
    }

    fn choose_attachment(&mut self) {
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.plan_account.is_some() || c.stream_account.is_some())
        {
            self.error = Some("Вложения в этом режиме пока не поддерживаются.".into());
            return;
        }
        let path = self
            .current
            .as_ref()
            .filter(|c| !c.archive)
            .map(|c| c.workspace.clone())
            .unwrap_or_else(|| self.workspace.clone());
        self.project_picker = Some(ProjectPicker::new(
            path,
            PickerPurpose::Attach(self.selected),
        ));
    }

    fn add_attachment(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.pending_attachments.len() >= MAX_ATTACHMENTS {
            return Err("Не более четырёх вложений на сообщение".into());
        }
        if self.current.as_ref().is_some_and(|c| c.archive) {
            return Err("Архив доступен только для чтения".into());
        }
        self.pending_attachments.push(Attachment::load(path)?);
        self.error = None;
        Ok(())
    }

    fn add_project_path(&mut self, path: PathBuf, start_chat: bool) {
        if !path.is_absolute() || !path.is_dir() {
            self.error = Some("Выберите существующую папку по абсолютному пути.".into());
            return;
        }
        let path = path.display().to_string();
        if let Err(e) = self.store.add_project(&path) {
            self.error = Some(e.to_string());
            return;
        }
        self.workspace = path;
        self.error = None;
        self.reload();
        if start_chat {
            self.new_chat();
        }
    }

    fn persist_preferences(&mut self) {
        let now = (
            self.dark,
            self.sidebar,
            self.inspector,
            self.workspace.clone(),
        );
        if now == self.saved_preferences {
            return;
        }
        let values = [
            ("theme", if now.0 { "dark" } else { "light" }),
            ("sidebar", if now.1 { "1" } else { "0" }),
            ("inspector", if now.2 { "1" } else { "0" }),
            ("workspace", now.3.as_str()),
        ];
        for (key, value) in values {
            if let Err(e) = self.store.set_setting(key, value) {
                self.error = Some(e.to_string());
                return;
            }
        }
        self.saved_preferences = now;
    }

    fn export_chat(&mut self, id: i64) {
        let folder = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|p| p.join("Downloads"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| PathBuf::from(&self.workspace));
        self.export_picker = Some((
            id,
            folder.join(format!("chat-{id}.md")).display().to_string(),
        ));
    }
    fn refresh_models(&mut self) {
        if self.model_request.is_some() || self.active.is_some() {
            return;
        }
        let workspace = self
            .current
            .as_ref()
            .filter(|c| !c.archive)
            .map(|c| c.workspace.clone())
            .unwrap_or_else(|| self.workspace.clone());
        let workspace = PathBuf::from(workspace);
        let (tx, rx) = mpsc::channel();
        self.model_request = Some(rx);
        self.models.clear();
        self.model_error = None;
        std::thread::spawn(move || {
            let _ = tx.send(models::discover(&workspace));
        });
    }
    fn poll_models(&mut self) {
        let Some(rx) = &self.model_request else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Не удалось получить каталог моделей".into())
            }
        };
        self.model_request = None;
        match result {
            Ok(models) => self.models = models,
            Err(error) => self.model_error = Some(error),
        }
    }
    fn open_models(&mut self) {
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.stream_account.is_some())
        {
            self.stream.open(self.active.is_some());
            return;
        }
        if let Some(account) = self
            .current
            .as_ref()
            .and_then(|c| c.plan_account.as_deref())
        {
            self.plan.open_for(Some(account), self.active.is_some());
            return;
        }
        self.model_picker = true;
        if self.models.is_empty() && self.model_error.is_none() {
            self.refresh_models();
        }
    }
    fn save_model_options(&mut self, options: Options) {
        if let Err(e) = self
            .store
            .set_setting("codex_model", options.model.as_deref().unwrap_or(""))
            .and_then(|_| {
                self.store
                    .set_setting("codex_effort", options.effort.as_deref().unwrap_or(""))
            })
        {
            self.model_error = Some(e.to_string());
            return;
        }
        self.provider_options = options;
        self.error = None;
    }
    fn model_label(&self) -> String {
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.stream_account.is_some())
        {
            return "Codex Streaming · Авто".into();
        }
        if let Some(account) = self
            .current
            .as_ref()
            .and_then(|c| c.plan_account.as_deref())
        {
            return self.plan.label(account);
        }
        match &self.provider_options.model {
            Some(id) => {
                let name = self
                    .models
                    .iter()
                    .find(|m| &m.id == id)
                    .map(|m| m.name.as_str())
                    .unwrap_or(id);
                if let Some(effort) = &self.provider_options.effort {
                    format!("{name} · {effort}")
                } else {
                    name.into()
                }
            }
            None => "Codex · Авто".into(),
        }
    }
    fn send(&mut self) {
        if self.active.is_some()
            || (self.prompt.trim().is_empty() && self.pending_attachments.is_empty())
        {
            return;
        }
        if self.selected.is_none() {
            let draft = std::mem::take(&mut self.prompt);
            let attachments = std::mem::take(&mut self.pending_attachments);
            self.new_chat();
            self.prompt = draft;
            self.pending_attachments = attachments;
        }
        let Some(id) = self.selected else { return };
        let Some(chat) = self
            .store
            .chats("")
            .ok()
            .and_then(|v| v.into_iter().find(|c| c.id == id))
        else {
            return;
        };
        let prompt = if self.prompt.trim().is_empty() {
            "Посмотри прикреплённые файлы.".into()
        } else {
            self.prompt.trim().to_owned()
        };
        if chat.archive {
            self.error = Some("Импортированные чаты доступны только для чтения.".into());
            return;
        }
        if let Some(account) = chat.plan_account {
            self.send_plan(id, account, prompt);
            return;
        }
        if let Some(account) = chat.stream_account {
            if !self.stream.ready_for(&account) {
                self.error = Some("Подтвердите подключение исходного аккаунта этого чата.".into());
                self.stream.open(false);
                return;
            }
            if self.stream.busy() || !self.pending_attachments.is_empty() {
                self.error = Some(
                    "Дождитесь подключения; потоковый режим пока поддерживает только текст.".into(),
                );
                return;
            }
            if let Err(e) = self.store.add_message(id, "user", &prompt) {
                self.error = Some(e.to_string());
                return;
            }
            self.prompt.clear();
            self.error = None;
            self.streaming.clear();
            self.reload();
            self.select(id);
            self.status = "Codex Streaming…".into();
            self.active = Some((
                id,
                rust_cos_core::app_server::start(
                    self.stream.root.clone(),
                    account,
                    prompt,
                    chat.thread,
                ),
            ));
            return;
        }
        if !PathBuf::from(&chat.workspace).is_dir() {
            self.error = Some(
                "Рабочая папка этого чата недоступна. Создайте чат в существующей папке.".into(),
            );
            return;
        }
        if let Err(error) = self.provider_options.validate(
            &self.models,
            self.pending_attachments.iter().any(Attachment::is_image),
        ) {
            self.error = Some(error);
            self.open_models();
            return;
        }
        self.error = None;
        if let Err(e) =
            self.store
                .add_message_with_attachments(id, "user", &prompt, &self.pending_attachments)
        {
            self.error = Some(e.to_string());
            return;
        }
        self.prompt.clear();
        let attachments = std::mem::take(&mut self.pending_attachments);
        self.reload();
        self.select(id);
        self.status = "Агент работает…".into();
        self.streaming.clear();
        self.active = Some((
            id,
            provider::start_configured(
                PathBuf::from(chat.workspace),
                prompt,
                chat.thread,
                self.allow_write,
                attachments,
                self.provider_options.clone(),
            ),
        ));
    }
    fn send_plan(&mut self, id: i64, account: String, prompt: String) {
        if self.plan.busy() {
            self.error = Some("Дождитесь завершения подключения ChatGPT.".into());
            return;
        }
        if !self.pending_attachments.is_empty() {
            self.error = Some("Вложения через подписку пока не поддерживаются.".into());
            return;
        }
        let Some((client, model)) = self.plan.connection(&account) else {
            self.error = Some("Подключите исходный аккаунт этого чата и выберите модель.".into());
            self.plan.open_for(Some(&account), false);
            return;
        };
        let mut input = match self.store.messages(id) {
            Ok(messages) => messages
                .into_iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| (m.role, m.content))
                .collect::<Vec<_>>(),
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        input.push(("user".into(), prompt.clone()));
        if let Err(e) = self.store.add_message(id, "user", &prompt) {
            self.error = Some(e.to_string());
            return;
        }
        self.error = None;
        self.prompt.clear();
        self.streaming.clear();
        self.reload();
        self.select(id);
        self.status = "ChatGPT отвечает…".into();
        self.active = Some((id, client.start(account, model, input)));
    }
    fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some((id, run)) = &self.active {
            events.extend(run.rx.try_iter().map(|e| (*id, e)))
        }
        for (id, event) in events {
            if let Event::Delta(delta) = &event {
                self.streaming.push_str(delta);
                continue;
            }
            let result = match event {
                Event::Thread(t) => self.store.set_thread(id, &t),
                Event::Delta(_) => unreachable!(),
                Event::Answer(a) => {
                    self.streaming.clear();
                    self.store.add_message(id, "assistant", &a)
                }
                Event::Activity(a) => {
                    self.status = a;
                    Ok(())
                }
                Event::Error(e) => {
                    self.error = Some(e.clone());
                    self.store.add_message(id, "note", &e)
                }
                Event::Finished(ok) => {
                    self.active = None;
                    self.streaming.clear();
                    if ok {
                        self.error = None;
                    }
                    self.status = if ok {
                        "Готово".into()
                    } else {
                        "Остановлено или ошибка".into()
                    };
                    Ok(())
                }
            };
            if let Err(e) = result {
                self.error = Some(e.to_string())
            }
            if self.selected == Some(id) {
                self.select(id)
            }
            self.reload();
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if let Some((_, r)) = &self.active {
            r.cancel.store(true, Ordering::Relaxed)
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        ui::workspace_background(self.dark)
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.style().visuals.dark_mode != self.dark {
            ui::configure_style(ctx, self.dark);
        }
        self.poll();
        self.poll_models();
        self.plan.poll(&self.store);
        self.stream.poll(ctx);
        if (self.active.is_some() || self.stream.busy())
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
            self.stream.cancel();
            if let Some((_, run)) = &self.active {
                run.cancel.store(true, Ordering::Relaxed);
            }
        }
        if self.closing && self.active.is_none() && !self.stream.busy() {
            self.persist_preferences();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.active.is_some()
            || self.model_request.is_some()
            || self.plan.busy()
            || self.stream.busy()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        self.render_workspace(ctx);
        if let Some(account) = self.plan.show(ctx, &self.store, self.active.is_some()) {
            self.new_plan_chat(&account);
        }
        if let Some(account) = self.stream.show(ctx, self.active.is_some()) {
            self.new_stream_chat(&account);
        }
        let modal_open = self.settings
            || self.model_picker
            || self.plan.open
            || self.stream.open
            || self.confirm_delete
            || self.project_picker.is_some()
            || self.export_picker.is_some()
            || self.rename.is_some()
            || self.attachment_preview.is_some();
        if !modal_open && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::N)) {
            self.new_chat();
        }
        if !modal_open && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
            self.sidebar = true;
            self.focus_search = true;
        }
        if self.settings && self.project_picker.is_none() {
            let mut open = true;
            let dismissed = ui::dialog(ctx, "Настройки", 490.0, |ui| {
                ui.label(ui::section_title("Рабочее пространство"));
                ui.label("Папка для новых чатов. Старые чаты сохраняют исходную папку.");
                ui.text_edit_singleline(&mut self.workspace);
                if ui.button("Выбрать папку…").clicked() {
                    self.choose_project(false);
                }
                ui.checkbox(
                    &mut self.allow_write,
                    "Разрешить Codex запись в рабочую папку",
                );
                ui.separator();
                ui.label(ui::section_title("Подключение"));
                ui.label(
                    "Codex CLI — агент разработки. ChatGPT через подписку — отдельное подключение.",
                );
                if ui.button("ChatGPT · Подписка").clicked() {
                    self.plan.open_for(None, self.active.is_some());
                    open = false;
                }
                if ui.button(self.model_label()).clicked() {
                    self.open_models();
                    open = false;
                }
                if ui.button("Открыть ChatGPT в браузере").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab("https://chatgpt.com/"))
                }
                ui.label("Локальная история: %LOCALAPPDATA%/RustCoS/history.sqlite");
                ui.separator();
                ui.label(ui::section_title("Импорт истории ChatGPT"));
                ui.label("Укажите извлечённый файл conversations.json из официального экспорта. Импортируется текст текущей ветки. Вложения и альтернативные ветки пока не поддерживаются.");
                ui.add(
                    TextEdit::singleline(&mut self.import_account).hint_text("Название аккаунта"),
                );
                ui.add(
                    TextEdit::singleline(&mut self.import_path)
                        .hint_text("Путь к conversations.json"),
                );
                if ui.button("Выбрать файл…").clicked() {
                    self.project_picker = Some(ProjectPicker::new(
                        self.workspace.clone(),
                        PickerPurpose::Import,
                    ));
                }
                if ui
                    .add_enabled(
                        self.active.is_none()
                            && !self.import_path.trim().is_empty()
                            && !self.import_account.trim().is_empty(),
                        ui::primary_button(ui, "Импортировать локально"),
                    )
                    .clicked()
                {
                    let result = std::fs::read_to_string(self.import_path.trim())
                        .map_err(|e| e.to_string())
                        .and_then(|json| self.store.import_archive(&json, &self.import_account));
                    match result {
                        Ok(n) => {
                            self.status = format!("Импортировано чатов: {n}");
                            self.error = None;
                            self.reload()
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), design::CONTROL_SIZE),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui.button("Готово").clicked() {
                            open = false;
                        }
                    },
                );
            });
            self.settings = open && !dismissed;
        }
        if self.model_picker {
            let mut open = true;
            let mut options = self.provider_options.clone();
            let dismissed = ui::dialog(ctx, "Модель Codex", 420.0, |ui| {
                ui.label(
                    "Каталог официального Codex. Доступность при отправке проверяет провайдер.",
                );
                if ui.button("ChatGPT · Подписка (новый чат)").clicked() {
                    self.plan.open_for(None, self.active.is_some());
                    open = false;
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.model_request.is_none() && self.active.is_none(),
                            egui::Button::new("Обновить список"),
                        )
                        .clicked()
                    {
                        self.refresh_models();
                    }
                    if self.model_request.is_some() {
                        ui.spinner();
                        ui.label("Загрузка моделей…");
                    }
                });
                if let Some(error) = &self.model_error {
                    ui.label(error);
                }
                if self.active.is_some() {
                    ui.label("Настройки доступны после завершения запроса.");
                }
                ui.add_enabled_ui(self.active.is_none(), |ui| {
                    ui.separator();
                    if ui.selectable_label(options.model.is_none(), "Автоматически (Codex)").clicked() { options = Options::default(); }
                    egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                        for model in &self.models {
                            let title = if model.default { format!("{} · по умолчанию", model.name) } else { model.name.clone() };
                            if ui.selectable_label(options.model.as_ref() == Some(&model.id), title).on_hover_text(&model.id).clicked() && options.model.as_ref() != Some(&model.id) {
                                options.model = Some(model.id.clone());
                                options.effort = None;
                            }
                        }
                    });
                    if let Some(model) = self.models.iter().find(|m| options.model.as_ref() == Some(&m.id)) {
                        ui.separator();
                        ui.label(ui::section_title("Уровень рассуждений"));
                        if ui.selectable_label(options.effort.is_none(), format!("По умолчанию ({})", model.default_effort)).clicked() { options.effort = None; }
                        ui.horizontal_wrapped(|ui| {
                            for effort in &model.efforts {
                                if ui.selectable_label(options.effort.as_ref() == Some(effort), effort).clicked() { options.effort = Some(effort.clone()); }
                            }
                        });
                    } else if options.model.is_some() {
                        ui.label("Сохранённая модель не подтверждена текущим каталогом. Обновите список или выберите автоматический режим.");
                    }
                });
                if options != self.provider_options {
                    self.save_model_options(options);
                }
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), design::CONTROL_SIZE),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui.add(ui::primary_button(ui, "Готово")).clicked() {
                            open = false;
                        }
                    },
                );
            });
            self.model_picker = open && !dismissed;
        }
        if self.confirm_delete {
            let dismissed = ui::dialog(
                ctx,
                "Удалить локальный чат?",
                360.0,
                |ui| {
                    ui.label("Это удалит только локальную копию, не историю провайдера.");
                    ui.add_space(12.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), design::CONTROL_SIZE),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add(egui::Button::new(
                                    egui::RichText::new("Удалить")
                                        .color(ui.visuals().error_fg_color),
                                ))
                                .clicked()
                            {
                                if let Some(id) = self.selected {
                                    if let Err(e) = self.store.delete_chat(id) {
                                        self.error = Some(e.to_string())
                                    } else {
                                        self.selected = None;
                                        self.current = None;
                                        self.messages.clear();
                                        self.prompt.clear();
                                        self.drafts.remove(&id);
                                        self.pending_attachments.clear();
                                        self.attachment_drafts.remove(&id);
                                        self.allow_write = false;
                                        self.reload();
                                    }
                                }
                                self.confirm_delete = false;
                            }
                            if ui.add(ui::primary_button(ui, "Отмена")).clicked() {
                                self.confirm_delete = false;
                            }
                        },
                    );
                },
            );
            if dismissed {
                self.confirm_delete = false;
            }
        }
        if let Some(mut picker) = self.project_picker.take() {
            let mut keep = true;
            let title = match picker.purpose {
                PickerPurpose::Project(_) => "Выберите папку проекта",
                PickerPurpose::Attach(_) => "Добавить вложение",
                PickerPurpose::Import => "Выберите conversations.json",
            };
            let dismissed = ui::dialog(ctx, title, 520.0, |ui| {
                if matches!(picker.purpose, PickerPurpose::Attach(_)) {
                    ui.label(
                        "PNG/JPEG до 8 МБ, UTF-8 до 64 КБ. При отправке содержимое получит Codex.",
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Вверх").clicked() {
                        if let Some(parent) = PathBuf::from(picker.path.trim()).parent() {
                            picker.path = parent.display().to_string();
                            picker.refresh();
                        }
                    }
                    let edit = ui.add_sized(
                        [(ui.available_width() - 90.0).max(100.0), 24.0],
                        TextEdit::singleline(&mut picker.path),
                    );
                    if ui.button("Открыть").clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        picker.refresh();
                    }
                });
                if let Some(error) = &picker.error {
                    ui.label(error);
                }
                let mut next = None;
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for path in &picker.directories {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            if ui.selectable_label(false, format!("{name}/")).clicked() {
                                next = Some(path.display().to_string());
                            }
                        }
                        for path in &picker.files {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            if ui.selectable_label(false, name).clicked() {
                                next = Some(path.display().to_string());
                            }
                        }
                    });
                if let Some(path) = next {
                    picker.path = path;
                    if PathBuf::from(&picker.path).is_dir() {
                        picker.refresh();
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        keep = false;
                    }
                    let path = PathBuf::from(picker.path.trim());
                    let folder = matches!(picker.purpose, PickerPurpose::Project(_));
                    if ui
                        .add_enabled(
                            path.is_absolute()
                                && if folder {
                                    path.is_dir()
                                } else {
                                    path.is_file()
                                },
                            ui::primary_button(
                                ui,
                                if folder {
                                    "Выбрать папку"
                                } else {
                                    "Выбрать файл"
                                },
                            ),
                        )
                        .clicked()
                    {
                        match picker.purpose {
                            PickerPurpose::Project(start_chat) => {
                                self.add_project_path(path, start_chat);
                                keep = false;
                            }
                            PickerPurpose::Attach(chat) => {
                                if self.selected != chat {
                                    picker.error = Some(
                                        "Чат изменился. Откройте выбор вложения заново.".into(),
                                    );
                                } else {
                                    match self.add_attachment(&path) {
                                        Ok(()) => keep = false,
                                        Err(error) => picker.error = Some(error),
                                    }
                                }
                            }
                            PickerPurpose::Import => {
                                self.import_path = path.display().to_string();
                                keep = false;
                            }
                        }
                    }
                });
            });
            if keep && !dismissed {
                self.project_picker = Some(picker);
            }
        }
        if let Some((id, mut path)) = self.export_picker.take() {
            let mut keep = true;
            let dismissed = ui::dialog(ctx, "Экспорт чата", 520.0, |ui| {
                ui.label("Путь к новому Markdown-файлу. Существующие файлы не перезаписываются.");
                ui.add(TextEdit::singleline(&mut path).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        keep = false;
                    }
                    if ui
                        .add(ui::primary_button(ui, "Сохранить Markdown"))
                        .clicked()
                    {
                        use std::io::Write;
                        let target = PathBuf::from(path.trim());
                        let result = if !target.is_absolute()
                            || !target
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                        {
                            Err("Укажите абсолютный путь к файлу .md".into())
                        } else {
                            self.store
                                .export_markdown(id)
                                .map_err(|e| e.to_string())
                                .and_then(|md| {
                                    std::fs::OpenOptions::new()
                                        .write(true)
                                        .create_new(true)
                                        .open(&target)
                                        .and_then(|mut file| file.write_all(md.as_bytes()))
                                        .map_err(|e| e.to_string())
                                })
                        };
                        match result {
                            Ok(()) => {
                                self.status = "Чат экспортирован".into();
                                self.error = None;
                                keep = false;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                });
                if let Some(error) = &self.error {
                    ui.label(error);
                }
            });
            if keep && !dismissed {
                self.export_picker = Some((id, path));
            }
        }
        if let Some((id, mut title)) = self.rename.take() {
            let mut keep = true;
            let dismissed = ui::dialog(ctx, "Переименовать чат", 380.0, |ui| {
                ui.text_edit_singleline(&mut title);
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        keep = false;
                    }
                    if ui
                        .add_enabled(
                            !title.trim().is_empty(),
                            ui::primary_button(ui, "Сохранить"),
                        )
                        .clicked()
                    {
                        match self.store.rename_chat(id, &title) {
                            Ok(true) => {
                                keep = false;
                                self.reload();
                                if self.selected == Some(id) {
                                    self.select(id);
                                }
                            }
                            Ok(false) => self.error = Some("Чат не найден".into()),
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                });
            });
            if keep && !dismissed {
                self.rename = Some((id, title));
            }
        }
        if let Some(mut preview) = self.attachment_preview.take() {
            if !preview.show(ctx) {
                self.attachment_preview = Some(preview);
            }
        }
        self.persist_preferences();
    }
}
