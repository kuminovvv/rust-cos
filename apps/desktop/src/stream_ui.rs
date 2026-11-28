use eframe::egui;
use rust_cos_core::app_server::{self, Connection, ConnectionEvent};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc},
};

pub struct StreamUi {
    pub root: PathBuf,
    pub open: bool,
    connection: Option<Connection>,
    account: Option<String>,
    checked: bool,
    error: Option<String>,
}

impl StreamUi {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            open: false,
            connection: None,
            account: None,
            checked: false,
            error: None,
        }
    }
    pub fn busy(&self) -> bool {
        self.connection.is_some()
    }
    pub fn cancel(&self) {
        if let Some(connection) = &self.connection {
            connection.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn open(&mut self, active: bool) {
        self.open = true;
        if !active && !self.busy() {
            self.begin(false);
        }
    }
    fn begin(&mut self, login: bool) {
        if self.busy() {
            return;
        }
        self.error = None;
        self.connection = Some(app_server::connect(self.root.clone(), login));
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Some(connection) = &self.connection {
            match connection.rx.try_recv() {
                Ok(ConnectionEvent::Browser(url)) => {
                    if !connection.cancel.load(Ordering::Relaxed) {
                        ctx.open_url(egui::OpenUrl::new_tab(url));
                    }
                }
                Ok(ConnectionEvent::Done(result)) => {
                    self.connection = None;
                    self.checked = true;
                    match result {
                        Ok(account) => self.account = account,
                        Err(error) => {
                            self.error = Some(error);
                            self.account = None;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.connection = None;
                    self.error = Some("Подключение прервано".into());
                    self.account = None;
                }
            }
        }
    }
    pub fn ready_for(&self, account: &str) -> bool {
        !self.busy() && self.account.as_deref() == Some(account)
    }
    pub fn show(&mut self, ctx: &egui::Context, active: bool) -> Option<String> {
        if !self.open {
            return None;
        }
        let mut created = None;
        let dismissed = super::ui::dialog(ctx, "Codex Streaming · Beta", 440.0, |ui| {
            ui.label(super::ui::section_title("Потоковые ответы Codex"));
            ui.label("Отдельный профиль Codex App Server. Для нового профиля требуется вход через ChatGPT; используется лимит Codex, а не отдельный API-ключ.");
            ui.add_space(8.0);
            ui.label("Текстовые чаты, автоматическая модель, режим только чтения. Рабочие проекты пока не подключены. MCP — экспериментальный один вызов с отдельным подтверждением.");
            ui.add_space(8.0);
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Проверка подключения / ожидание входа…");
                });
                if ui.button("Отменить").clicked() {
                    self.cancel();
                }
            } else if active {
                ui.label("Дождитесь завершения текущей задачи.");
            } else {
                if let Some(account) = &self.account {
                    ui.label("Вход через ChatGPT подтверждён");
                    if ui
                        .add(super::ui::primary_button(ui, "Новый потоковый чат"))
                        .clicked()
                    {
                        created = Some(account.clone());
                    }
                } else {
                    if self.checked {
                        ui.label("Отдельный профиль ещё не авторизован.");
                    }
                    if ui
                        .add(super::ui::primary_button(ui, "Войти через ChatGPT"))
                        .clicked()
                    {
                        self.begin(true);
                    }
                }
                if ui.button("Проверить подключение").clicked() {
                    self.begin(false);
                }
            }
        });
        if dismissed {
            self.cancel();
        }
        self.open = !dismissed && created.is_none();
        created
    }
}
impl Drop for StreamUi {
    fn drop(&mut self) {
        self.cancel();
    }
}
