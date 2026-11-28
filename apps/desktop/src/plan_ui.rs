use eframe::egui;
use rust_cos_core::{
    subscription::{AccountInfo, PlanModel, Subscription},
    Store,
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

enum JobResult {
    Signed(Result<AccountInfo, String>),
    Catalog(String, Result<Vec<PlanModel>, String>),
    SignedOut(Result<bool, String>),
}

pub struct PlanUi {
    client: Result<Subscription, String>,
    accounts: Vec<AccountInfo>,
    selected: Option<String>,
    catalog_account: Option<String>,
    models: Vec<PlanModel>,
    model: Option<String>,
    job: Option<mpsc::Receiver<JobResult>>,
    login_cancel: Option<Arc<AtomicBool>>,
    error: Option<String>,
    pub open: bool,
}

impl PlanUi {
    pub fn new(root: &Path) -> Self {
        let client = Subscription::open(root);
        let accounts = client
            .as_ref()
            .ok()
            .and_then(|c| c.accounts().ok())
            .unwrap_or_default();
        Self {
            client,
            accounts,
            selected: None,
            catalog_account: None,
            models: Vec::new(),
            model: None,
            job: None,
            login_cancel: None,
            error: None,
            open: false,
        }
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    fn client(&self) -> Result<Subscription, String> {
        self.client.clone()
    }
    fn selected_permitted(&self) -> bool {
        self.accounts
            .iter()
            .any(|a| Some(&a.id) == self.selected.as_ref() && a.permitted)
    }
    fn select(&mut self, account: Option<String>) {
        if self.selected != account {
            self.selected = account;
            self.catalog_account = None;
            self.models.clear();
            self.model = None;
            self.error = None;
        }
    }
    pub fn open_for(&mut self, account: Option<&str>, active: bool) {
        self.open = true;
        if self.busy() {
            return;
        }
        if let Some(id) = account {
            self.select(Some(id.to_owned()));
        } else if self.selected.is_none() {
            self.select(self.accounts.first().map(|a| a.id.clone()));
        }
        if !active && self.models.is_empty() && self.selected_permitted() {
            self.refresh();
        }
    }
    fn refresh(&mut self) {
        if self.busy() || !self.selected_permitted() {
            return;
        }
        let Some(account) = self.selected.clone() else {
            return;
        };
        let client = match self.client() {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        self.models.clear();
        self.model = None;
        self.catalog_account = None;
        self.error = None;
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        std::thread::spawn(move || {
            let result = client.models(&account);
            let _ = tx.send(JobResult::Catalog(account, result));
        });
    }
    fn sign_in(&mut self, ctx: &egui::Context, account: Option<&str>) {
        if self.busy() {
            return;
        }
        let client = match self.client() {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let signin = match client.begin_sign_in(account) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        // Only an explicit click on the sign-in button opens the consent flow.
        ctx.open_url(egui::OpenUrl::new_tab(signin.authorization_url.clone()));
        let flag = Arc::new(AtomicBool::new(false));
        self.login_cancel = Some(flag.clone());
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let result = client.finish_sign_in(signin, &flag);
            let _ = tx.send(JobResult::Signed(result));
        });
    }
    fn sign_out(&mut self) {
        if self.busy() {
            return;
        }
        let Some(account) = self.selected.clone() else {
            return;
        };
        let client = match self.client() {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.error = None;
        self.catalog_account = None;
        self.models.clear();
        self.model = None;
        std::thread::spawn(move || {
            let _ = tx.send(JobResult::SignedOut(client.sign_out(&account)));
        });
    }
    pub fn poll(&mut self, store: &Store) {
        let Some(rx) = &self.job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                self.login_cancel = None;
                self.error = Some("Операция подключения прервана".into());
                return;
            }
        };
        self.job = None;
        self.login_cancel = None;
        if let Ok(client) = &self.client {
            if let Ok(accounts) = client.accounts() {
                self.accounts = accounts;
            }
        }
        match result {
            JobResult::Signed(Ok(account)) => {
                self.select(Some(account.id));
                if account.permitted {
                    self.refresh();
                } else {
                    self.error =
                        Some("Вход выполнен, но использование подписки не разрешено.".into());
                }
            }
            JobResult::Catalog(account, Ok(models)) => {
                if self.selected.as_ref() == Some(&account) {
                    let preferred = store
                        .setting(&format!("plan_model:{account}"))
                        .ok()
                        .flatten();
                    self.model = preferred.filter(|id| models.iter().any(|m| &m.slug == id));
                    self.catalog_account = Some(account);
                    self.models = models;
                }
            }
            JobResult::SignedOut(Ok(revoked)) => {
                if !revoked {
                    self.error = Some("Выход выполнен локально. Отзыв сессии не подтверждён; отключите Rust CoS в настройках ChatGPT.".into());
                }
            }
            JobResult::Signed(Err(e))
            | JobResult::Catalog(_, Err(e))
            | JobResult::SignedOut(Err(e)) => self.error = Some(e),
        }
    }
    pub fn label(&self, account: &str) -> String {
        if self.catalog_account.as_deref() == Some(account) {
            if let Some(model) = self
                .models
                .iter()
                .find(|m| Some(&m.slug) == self.model.as_ref())
            {
                return format!("ChatGPT · {}", model.name);
            }
        }
        "ChatGPT · Модель".into()
    }
    pub fn connection(&self, account: &str) -> Option<(Subscription, String)> {
        if self.busy()
            || self.catalog_account.as_deref() != Some(account)
            || !self.selected_permitted()
        {
            return None;
        }
        let model = self
            .model
            .as_ref()
            .filter(|id| self.models.iter().any(|m| &m.slug == *id))?;
        Some((self.client().ok()?, model.clone()))
    }
    pub fn show(&mut self, ctx: &egui::Context, store: &Store, active: bool) -> Option<String> {
        if !self.open {
            return None;
        }
        let mut create = None;
        let dismissed = super::ui::dialog(ctx, "ChatGPT · Подписка", 464.0, |ui| {
            ui.label(super::ui::section_title("Подключение к ChatGPT"));
            ui.label("Используйте подписку ChatGPT без отдельного API-ключа.");
            ui.add_space(8.0);
            if let Err(error) = &self.client {
                ui.label(error);
                return;
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.login_cancel.is_some() {
                        "Подтвердите вход в браузере"
                    } else {
                        "Подключение к OpenAI…"
                    });
                    if let Some(flag) = &self.login_cancel {
                        if ui.button("Отменить вход").clicked() {
                            flag.store(true, Ordering::Relaxed);
                        }
                    }
                });
            }
            if active {
                ui.label("Дождитесь завершения текущего запроса.");
            }
            ui.add_enabled_ui(!active && !self.busy(), |ui| {
                ui.label(super::ui::section_title("Аккаунты"));
                let mut selection = self.selected.clone();
                for account in &self.accounts {
                    let name = format!("{} · {}", account.label, if account.permitted { "Подписка разрешена" } else { "Требуется вход" });
                    if ui.selectable_label(selection.as_ref() == Some(&account.id), name).clicked() { selection = Some(account.id.clone()); }
                }
                if selection != self.selected { self.select(selection); if self.selected_permitted() { self.refresh(); } }
                if self.accounts.is_empty() {
                    ui.label(egui::RichText::new("Войдите в браузере и подтвердите доступ к подписке.").weak());
                    ui.add_space(8.0);
                    if ui.add_sized([ui.available_width(), 36.0], super::ui::primary_button(ui, "Continue with ChatGPT")).clicked() {
                        self.sign_in(ctx, None);
                    }
                    return;
                }
                if ui.button("Добавить другой аккаунт ChatGPT").clicked() { self.sign_in(ctx, None); }
                if let Some(id) = self.selected.clone() {
                    ui.horizontal(|ui| {
                        if ui.button("Войти снова / разрешить подписку").clicked() { self.sign_in(ctx, Some(&id)); }
                        if self.selected_permitted() && ui.button("Выйти").clicked() { self.sign_out(); }
                    });
                }
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(super::ui::section_title("Модели ChatGPT"));
                if ui.add_enabled(self.selected_permitted() && !self.busy(), egui::Button::new("Обновить каталог")).clicked() { self.refresh(); }
                let mut model = self.model.clone();
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for m in &self.models {
                        if ui.selectable_label(model.as_ref() == Some(&m.slug), &m.name).on_hover_text(&m.slug).clicked() { model = Some(m.slug.clone()); }
                    }
                });
                if model != self.model {
                    if let (Some(id), Some(model)) = (&self.selected, &model) {
                        if let Err(e) = store.set_setting(&format!("plan_model:{id}"), model) { self.error = Some(e.to_string()); }
                    }
                    self.model = model;
                }
                let ready = self.selected.as_ref().is_some_and(|id| self.connection(id).is_some());
                ui.add_space(8.0);
                if ui.add_enabled(ready, super::ui::primary_button(ui, "Новый чат через подписку")).clicked() {
                    create = self.selected.clone();
                }
                if !ready { ui.label("Для нового чата войдите, разрешите использование подписки и выберите модель."); }
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Лимиты и кредиты определяет ChatGPT. Здесь создаются локальные текстовые чаты, а не история сайта. Инструменты и вложения пока доступны в Codex.").size(12.0).weak());
            ui.hyperlink_to(
                "Управление лимитами подписки",
                "https://chatgpt.com/settings/usage",
            );
        });
        self.open = !dismissed && create.is_none();
        create
    }
}
impl Drop for PlanUi {
    fn drop(&mut self) {
        if let Some(flag) = &self.login_cancel {
            flag.store(true, Ordering::Relaxed);
        }
    }
}
