#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui::{self, TextEdit};
use rust_cos_core::{
    provider::{self, Event, Run},
    Chat, Message, Store,
};
use std::{path::PathBuf, sync::atomic::Ordering, time::Duration};
mod icons;
mod ui;

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rust CoS",
        opts,
        Box::new(|cc| {
            ui::configure_fonts(&cc.egui_ctx);
            ui::configure_style(&cc.egui_ctx, true);
            let dir = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("RustCoS");
            std::fs::create_dir_all(dir.join("workspace"))?;
            let store = Store::open(dir.join("history.sqlite"))?;
            Ok(Box::new(App::new(store, dir.join("workspace"))))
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
}

impl App {
    fn new(store: Store, workspace: PathBuf) -> Self {
        let mut s = Self {
            store,
            chats: vec![],
            selected: None,
            current: None,
            messages: vec![],
            search: String::new(),
            prompt: String::new(),
            workspace: workspace.display().to_string(),
            status: "Готово к работе".into(),
            active: None,
            dark: true,
            sidebar: true,
            inspector: true,
            focus_search: false,
            settings: false,
            allow_write: false,
            error: None,
            confirm_delete: false,
            import_path: String::new(),
            import_account: String::new(),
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
    }
    fn select(&mut self, id: i64) {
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
        match self.store.new_chat(&self.workspace) {
            Ok(id) => {
                self.search.clear();
                self.reload();
                self.select(id)
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn send(&mut self) {
        if self.active.is_some() || self.prompt.trim().is_empty() {
            return;
        }
        if self.selected.is_none() {
            self.new_chat()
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
        let prompt = self.prompt.trim().to_owned();
        if chat.archive {
            self.error = Some("Импортированные чаты доступны только для чтения.".into());
            return;
        }
        self.error = None;
        if let Err(e) = self.store.add_message(id, "user", &prompt) {
            self.error = Some(e.to_string());
            return;
        }
        self.prompt.clear();
        self.reload();
        self.select(id);
        self.status = "Агент работает…".into();
        self.active = Some((
            id,
            provider::start(
                PathBuf::from(chat.workspace),
                prompt,
                chat.thread,
                self.allow_write,
            ),
        ));
    }
    fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some((id, run)) = &self.active {
            events.extend(run.rx.try_iter().map(|e| (*id, e)))
        }
        for (id, event) in events {
            let result = match event {
                Event::Thread(t) => self.store.set_thread(id, &t),
                Event::Answer(a) => self.store.add_message(id, "assistant", &a),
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
        if self.dark {
            egui::Color32::from_gray(24).to_normalized_gamma_f32()
        } else {
            egui::Color32::WHITE.to_normalized_gamma_f32()
        }
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.style().visuals.dark_mode != self.dark {
            ui::configure_style(ctx, self.dark);
        }
        self.poll();
        if self.active.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        self.render_workspace(ctx);
        if self.settings {
            let mut open = true;
            egui::Window::new("Настройки").open(&mut open).collapsible(false).default_width(490.0).show(ctx,|ui|{
                ui.heading("Рабочее пространство");
                ui.label("Папка для новых чатов. Старые чаты сохраняют исходную папку.");
                ui.text_edit_singleline(&mut self.workspace);
                ui.checkbox(&mut self.allow_write,"Разрешить Codex запись в рабочую папку");
                ui.separator();
                ui.heading("Подключение");
                ui.label("Используется установленный официальный Codex CLI. Вход выполняется через codex login. Это агент, не обычный чат ChatGPT.");
                if ui.button("Открыть ChatGPT в браузере").clicked(){ctx.open_url(egui::OpenUrl::new_tab("https://chatgpt.com/"))}
                ui.label("Локальная история: %LOCALAPPDATA%/RustCoS/history.sqlite");
                ui.separator();
                ui.heading("Импорт истории ChatGPT");
                ui.label("Укажите извлечённый файл conversations.json из официального экспорта. Импортируется текст текущей ветки. Вложения и альтернативные ветки пока не поддерживаются.");
                ui.add(TextEdit::singleline(&mut self.import_account).hint_text("Название аккаунта"));
                ui.add(TextEdit::singleline(&mut self.import_path).hint_text("Путь к conversations.json"));
                if ui.add_enabled(self.active.is_none() && !self.import_path.trim().is_empty() && !self.import_account.trim().is_empty(),egui::Button::new("Импортировать локально")).clicked(){
                    let result=std::fs::read_to_string(self.import_path.trim()).map_err(|e|e.to_string()).and_then(|json|self.store.import_archive(&json,&self.import_account));
                    match result {Ok(n)=>{self.status=format!("Импортировано чатов: {n}");self.error=None;self.reload()},Err(e)=>self.error=Some(e)}
                }
            });
            self.settings = open;
        }
        if self.confirm_delete {
            egui::Window::new("Удалить локальный чат?")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Это удалит только локальную копию, не историю провайдера.");
                    ui.horizontal(|ui| {
                        if ui.button("Отмена").clicked() {
                            self.confirm_delete = false
                        }
                        if ui.button("Удалить").clicked() {
                            if let Some(id) = self.selected {
                                if let Err(e) = self.store.delete_chat(id) {
                                    self.error = Some(e.to_string())
                                } else {
                                    self.selected = None;
                                    self.current = None;
                                    self.messages.clear();
                                    self.reload();
                                }
                            }
                            self.confirm_delete = false;
                        }
                    });
                });
        }
    }
}
