use super::{ui, App, PickerPurpose, ProjectPicker};
use eframe::egui::{self, Align, Button, Frame, Layout, RichText, ScrollArea, TextEdit, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Connections,
    Mcp,
    Desktop,
    Workspace,
    Data,
}

impl Page {
    const ALL: [(Self, &'static str, &'static str); 6] = [
        (Self::General, "Общие", "settings-01"),
        (Self::Connections, "Подключения", "computer"),
        (Self::Mcp, "MCP", "file-02"),
        (Self::Desktop, "Компьютер", "computer"),
        (Self::Workspace, "Рабочая папка", "folder-01"),
        (Self::Data, "Данные и история", "database-01"),
    ];
    fn heading(self) -> (&'static str, &'static str) {
        match self {
            Self::General => ("Общие", "Внешний вид и навигация приложения"),
            Self::Connections => ("Подключения", "Выберите, как Rust CoS работает с моделями"),
            Self::Mcp => ("MCP и инструменты", "Подключение внешних инструментов"),
            Self::Desktop => ("Компьютер", "Локальные инструменты Windows"),
            Self::Workspace => ("Рабочая папка", "Папки проектов и права агента"),
            Self::Data => ("Данные и история", "Локальное хранение и импорт диалогов"),
        }
    }
}

fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let fill = ui.visuals().extreme_bg_color;
    Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            body(ui);
        });
    ui.add_space(8.0);
}

fn description(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(ui::settings_muted(ui)).size(13.0));
}

fn action(ui: &mut Ui, title: &str, detail: &str, label: &str) -> bool {
    let mut clicked = false;
    group(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(ui::section_title(title));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clicked = ui
                    .add(Button::new(label).min_size(Vec2::new(0.0, 30.0)))
                    .clicked();
            });
        });
        description(ui, detail);
    });
    clicked
}

impl App {
    pub(super) fn open_settings(&mut self, page: Page) {
        if page != Page::Desktop {
            self.desktop.clear();
        }
        self.settings_page = page;
        self.settings_notice = None;
        self.settings = true;
    }

    pub(super) fn render_settings(&mut self, ctx: &egui::Context) {
        let mut leave = false;
        let height = (ctx.screen_rect().height() - 166.0).clamp(220.0, 500.0);
        let dismissed = ui::dialog(ctx, "Настройки", 680.0, |ui| {
            let width = ui.available_width();
            let nav_width = 160.0;
            let gutter = 16.0;
            let body_width = (width - nav_width - gutter).max(100.0);
            ui.allocate_ui_with_layout(Vec2::new(width, height), Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = gutter;
                ui.allocate_ui_with_layout(Vec2::new(nav_width, height), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(nav_width);
                    ui.set_height(height);
                    for (page, label, icon) in Page::ALL {
                        if ui::settings_nav(ui, icon, label, page == self.settings_page).clicked() {
                            self.settings_page = page;
                            self.settings_notice = None;
                        }
                    }
                });
                ui.allocate_ui_with_layout(Vec2::new(body_width, height), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(body_width);
                    ui.set_height(height);
                    let (title, subtitle) = self.settings_page.heading();
                    ui.heading(title);
                    description(ui, subtitle);
                    ui.add_space(8.0);
                    ScrollArea::vertical().id_salt(("settings", self.settings_page as u8))
                        .max_height((ui.available_height() - 44.0).max(80.0))
                        .auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            match self.settings_page {
                                Page::General => {
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Оформление"));
                                        ui.horizontal(|ui| {
                                            ui.selectable_value(&mut self.dark, false, "Светлая");
                                            ui.selectable_value(&mut self.dark, true, "Тёмная");
                                        });
                                    });
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Панели"));
                                        ui.checkbox(&mut self.sidebar, "Показывать историю чатов");
                                        ui.checkbox(&mut self.inspector, "Показывать панель сведений");
                                    });
                                }
                                Page::Connections => {
                                    if action(ui, "Codex CLI", "Агент разработки для работы с локальными проектами.", "Настроить модели") {
                                        self.model_picker = true;
                                        if self.models.is_empty() && self.model_error.is_none() {
                                            self.refresh_models();
                                        }
                                        leave = true;
                                    }
                                    if action(ui, "ChatGPT · Подписка", "Отдельное подключение к аккаунту ChatGPT. Используются доступные лимиты подписки.", "Подключение") {
                                        self.plan.open_for(None, self.active.is_some());
                                        leave = true;
                                    }
                                    if action(ui, "Codex Streaming · Beta", "Экспериментальный потоковый режим с отдельным профилем.", "Настроить") {
                                        self.stream.open(self.active.is_some());
                                        leave = true;
                                    }
                                    if ui.link("Открыть ChatGPT в браузере").clicked() {
                                        ctx.open_url(egui::OpenUrl::new_tab("https://chatgpt.com/"));
                                    }
                                }
                                Page::Mcp => {
                                    let chat = self.current.as_ref().filter(|c| !c.archive && c.stream_account.is_some()).map(|c| c.id);
                                    if self.mcp.show(ui, &self.store, self.active.is_some(), chat) { leave = true; }
                                },
                                Page::Desktop => self.desktop.show(ui, self.active.is_some() || self.mcp.busy()),
                                Page::Workspace => {
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Папка для новых чатов"));
                                        description(ui, "Существующие чаты сохраняют свои рабочие папки.");
                                        ui.add(TextEdit::singleline(&mut self.workspace).desired_width(f32::INFINITY).background_color(ui.visuals().window_fill).margin(egui::Margin::symmetric(10, 6)));
                                        if ui.button("Выбрать папку…").clicked() {
                                            self.choose_project(false);
                                        }
                                    });
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Разрешения текущего чата"));
                                        let editable = self.active.is_none() && self.current.as_ref().is_some_and(|c| !c.archive && c.plan_account.is_none() && c.stream_account.is_none());
                                        ui.add_enabled(editable, egui::Checkbox::new(&mut self.allow_write, "Разрешить Codex запись в рабочую папку"));
                                        description(ui, "По умолчанию только чтение. Разрешение сбрасывается при смене чата.");
                                    });
                                }
                                Page::Data => {
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Локальная история"));
                                        description(ui, "Диалоги хранятся на этом устройстве.");
                                        ui.label(RichText::new("%LOCALAPPDATA%/RustCoS/history.sqlite").size(12.0));
                                    });
                                    group(ui, |ui| {
                                        ui.label(ui::section_title("Импорт из ChatGPT"));
                                        description(ui, "Импорт текста текущих веток из официального экспорта. Вложения пока не поддерживаются.");
                                        ui.label("Метка аккаунта");
                                        ui.add(TextEdit::singleline(&mut self.import_account).desired_width(f32::INFINITY).background_color(ui.visuals().window_fill).margin(egui::Margin::symmetric(10, 6)).hint_text("Например, личный"));
                                        ui.label("Файл conversations.json");
                                        ui.add(TextEdit::singleline(&mut self.import_path).desired_width(f32::INFINITY).background_color(ui.visuals().window_fill).margin(egui::Margin::symmetric(10, 6)).hint_text("Путь к файлу"));
                                        if ui.button("Выбрать файл…").clicked() {
                                            self.project_picker = Some(ProjectPicker::new(self.workspace.clone(), PickerPurpose::Import));
                                        }
                                        if ui.add_enabled(self.active.is_none() && !self.import_path.trim().is_empty() && !self.import_account.trim().is_empty(), ui::primary_button(ui, "Импортировать")).clicked() {
                                            let result = std::fs::read_to_string(self.import_path.trim()).map_err(|e| e.to_string()).and_then(|json| self.store.import_archive(&json, &self.import_account));
                                            self.settings_notice = Some(match result {
                                                Ok(n) => {
                                                    self.reload();
                                                    self.status = format!("Импортировано чатов: {n}");
                                                    Ok(self.status.clone())
                                                }
                                                Err(e) => Err(e),
                                            });
                                        }
                                    });
                                    if let Some(notice) = &self.settings_notice {
                                        match notice {
                                            Ok(message) => { ui.label(message); }
                                            Err(message) => { ui.colored_label(ui.visuals().error_fg_color, message); }
                                        }
                                    }
                                }
                            }
                        });
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Готово").clicked() {
                            leave = true;
                        }
                    });
                });
            });
        });
        self.settings = !dismissed && !leave;
        if !self.settings || self.settings_page != Page::Desktop {
            self.desktop.clear();
        }
    }
}
