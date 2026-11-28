#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui::{self, Align, Color32, Frame, Layout, RichText, ScrollArea, TextEdit, Vec2};
use rust_cos_core::{
    provider::{self, Event, Run},
    Chat, Message, Store,
};
use std::{path::PathBuf, sync::atomic::Ordering, time::Duration};

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([720.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rust CoS",
        opts,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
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
    messages: Vec<Message>,
    search: String,
    prompt: String,
    workspace: String,
    status: String,
    active: Option<(i64, Run)>,
    dark: bool,
    sidebar: bool,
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
            messages: vec![],
            search: String::new(),
            prompt: String::new(),
            workspace: workspace.display().to_string(),
            status: "Готово к работе".into(),
            active: None,
            dark: true,
            sidebar: true,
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
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        if self.active.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80))
        }
        let bg = if self.dark {
            Color32::from_rgb(33, 33, 33)
        } else {
            Color32::WHITE
        };
        let side = if self.dark {
            Color32::from_rgb(23, 23, 23)
        } else {
            Color32::from_rgb(247, 247, 247)
        };
        let bubble = if self.dark {
            Color32::from_rgb(48, 48, 48)
        } else {
            Color32::from_rgb(241, 241, 241)
        };
        if self.sidebar {
            egui::SidePanel::left("sidebar")
                .resizable(true)
                .default_width(258.0)
                .frame(Frame::new().fill(side).inner_margin(12))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading("Rust CoS");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("◀").clicked() {
                                self.sidebar = false
                            }
                        });
                    });
                    ui.add_space(18.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 35.0],
                            egui::Button::new("+  Новый чат"),
                        )
                        .clicked()
                    {
                        self.new_chat()
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(TextEdit::singleline(&mut self.search).hint_text("Поиск по чатам"))
                        .changed()
                    {
                        self.reload()
                    }
                    ui.add_space(16.0);
                    ui.label(RichText::new("ИСТОРИЯ").weak().small());
                    let mut open = None;
                    ScrollArea::vertical()
                        .max_height((ui.available_height() - 85.0).max(80.0))
                        .show(ui, |ui| {
                            for chat in &self.chats {
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 30.0],
                                        egui::Button::new(&chat.title)
                                            .selected(self.selected == Some(chat.id)),
                                    )
                                    .clicked()
                                {
                                    open = Some(chat.id)
                                }
                            }
                        });
                    if let Some(id) = open {
                        self.select(id)
                    }
                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        if ui.button("Настройки").clicked() {
                            self.settings = true
                        }
                        ui.label(RichText::new("Локальный архив • v0.1.0").weak().small());
                    });
                });
        }
        egui::TopBottomPanel::top("top")
            .frame(Frame::new().fill(bg).inner_margin(12))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if !self.sidebar && ui.button("▶").clicked() {
                        self.sidebar = true
                    }
                    ui.label(RichText::new("Rust CoS").strong().size(17.0));
                    ui.label(RichText::new(" /  Codex CLI (агент)").weak());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(if self.dark {
                                "Светлая тема"
                            } else {
                                "Тёмная тема"
                            })
                            .clicked()
                        {
                            self.dark = !self.dark;
                            ctx.set_visuals(if self.dark {
                                egui::Visuals::dark()
                            } else {
                                egui::Visuals::light()
                            })
                        }
                        if self.selected.is_some()
                            && self.active.is_none()
                            && ui.button("Удалить чат").clicked()
                        {
                            self.confirm_delete = true
                        }
                    });
                });
            });
        egui::CentralPanel::default().frame(Frame::new().fill(bg).inner_margin(20)).show(ctx,|ui|{
            let width=ui.available_width().min(760.0);
            let space=((ui.available_width()-width)/2.0).max(0.0);
            ui.horizontal(|ui|{
                ui.add_space(space);
                ui.allocate_ui_with_layout(Vec2::new(width,ui.available_height()),Layout::top_down(Align::Min),|ui|{
                    ui.set_width(width);
                    let height=(ui.available_height()-160.0).max(60.0);
                    ScrollArea::vertical().stick_to_bottom(true).max_height(height).min_scrolled_height(height).show(ui,|ui|{
                        if self.messages.is_empty(){
                            ui.add_space(90.0);
                            ui.vertical_centered(|ui|{
                                ui.heading(RichText::new("Чем могу помочь?").size(30.0));
                                ui.add_space(10.0);
                                ui.label(RichText::new("Нативное рабочее пространство. История сохраняется на компьютере.").weak());
                            });
                        }
                        for msg in &self.messages{
                            if msg.role=="user" {
                                ui.with_layout(Layout::right_to_left(Align::TOP),|ui|{
                                    Frame::new().fill(bubble).corner_radius(16).inner_margin(13).show(ui,|ui|{
                                        ui.set_max_width((width*0.74).max(100.0));
                                        ui.label(RichText::new(&msg.content).size(15.0));
                                    });
                                });
                            }else{
                                ui.label(RichText::new(if msg.role=="note"{"Система"}else{"Ассистент"}).weak().small());
                                ui.label(RichText::new(&msg.content).size(15.0));
                                if ui.small_button("Копировать").clicked(){ctx.copy_text(msg.content.clone())}
                            }
                            ui.add_space(16.0);
                        }
                    });
                    ui.add_space(8.0);
                    let archive=self.chats.iter().any(|c|Some(c.id)==self.selected && c.archive);
                    if archive {ui.label(RichText::new("Архив ChatGPT · Только чтение").weak());} else {Frame::new().fill(bubble).corner_radius(22).inner_margin(12).show(ui,|ui|{
                        ui.set_width(width-24.0);
                        let enter=ui.add(TextEdit::multiline(&mut self.prompt).desired_width(f32::INFINITY).desired_rows(3).hint_text("Напишите сообщение…").frame(false));
                        let submit=enter.has_focus() && ui.input(|i|i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui|{
                            ui.label(RichText::new(if self.allow_write{"Запись в рабочую папку"}else{"Только чтение"}).weak().small());
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                if let Some((_,run))=&self.active {
                                    if ui.button("■ Остановить").clicked(){run.cancel.store(true,Ordering::Relaxed)}
                                }else if ui.add_enabled(!self.prompt.trim().is_empty(),egui::Button::new("↑ Отправить")).clicked() || submit {self.send()}
                            });
                        });
                    });}
                    ui.horizontal(|ui|{
                        ui.label(RichText::new(&self.status).weak().small());
                        ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                            ui.label(RichText::new("Codex • лимиты аккаунта").weak().small());
                        });
                    });
                    if let Some(e)=&self.error{ui.colored_label(Color32::LIGHT_RED,e);}
                });
            });
        });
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
