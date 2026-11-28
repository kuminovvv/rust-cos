use super::App;
use eframe::egui::{
    self, Align, Align2, Button, Color32, Context, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Layout, Rect, RichText, ScrollArea, Stroke, TextEdit, TextStyle, Ui, Vec2,
};
use std::{collections::BTreeMap, path::Path, sync::atomic::Ordering};

#[derive(Clone, Copy)]
struct Palette {
    canvas: Color32,
    sidebar: Color32,
    surface: Color32,
    composer: Color32,
    hover: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    icon: Color32,
    accent: Color32,
    bubble: Color32,
}
fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                canvas: rgb(24, 24, 24),
                sidebar: rgb(28, 28, 28),
                surface: rgb(44, 44, 44),
                composer: rgb(52, 52, 52),
                hover: rgb(46, 46, 46),
                border: rgb(38, 38, 38),
                text: rgb(235, 235, 235),
                muted: rgb(151, 151, 151),
                icon: rgb(204, 204, 204),
                accent: rgb(48, 114, 211),
                bubble: rgb(23, 62, 118),
            }
        } else {
            Self {
                canvas: rgb(255, 255, 255),
                sidebar: rgb(247, 247, 247),
                surface: rgb(242, 242, 242),
                composer: rgb(247, 247, 247),
                hover: rgb(232, 232, 232),
                border: rgb(225, 225, 225),
                text: rgb(31, 31, 31),
                muted: rgb(105, 105, 105),
                icon: rgb(76, 76, 76),
                accent: rgb(37, 99, 205),
                bubble: rgb(223, 235, 253),
            }
        }
    }
}

pub(super) fn workspace_background(dark: bool) -> [f32; 4] {
    Palette::new(dark).sidebar.to_normalized_gamma_f32()
}

pub fn configure_fonts(ctx: &Context) {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return;
    };
    let fonts_dir = std::path::PathBuf::from(windows).join("Fonts");
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(fonts_dir.join("segoeui.ttf")) {
        fonts
            .font_data
            .insert("segoe".into(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".into());
    }
    if let Ok(bytes) = std::fs::read(fonts_dir.join("seguisym.ttf")) {
        fonts
            .font_data
            .insert("symbols".into(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("symbols".into());
    }
    ctx.set_fonts(fonts);
}

pub fn configure_style(ctx: &Context, dark: bool) {
    let p = Palette::new(dark);
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    let mut s = (*ctx.style_of(theme)).clone();
    s.visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    s.visuals.panel_fill = p.canvas;
    s.visuals.window_fill = p.surface;
    s.visuals.window_stroke = Stroke::new(1.0_f32, p.border);
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    s.visuals.window_corner_radius = egui::CornerRadius::same(14);
    s.visuals.extreme_bg_color = p.sidebar;
    s.visuals.faint_bg_color = p.surface;
    s.visuals.override_text_color = Some(p.text);
    s.visuals.selection.bg_fill = p.bubble;
    s.visuals.selection.stroke = Stroke::new(1.0_f32, p.text);
    for v in [
        &mut s.visuals.widgets.inactive,
        &mut s.visuals.widgets.hovered,
        &mut s.visuals.widgets.active,
        &mut s.visuals.widgets.open,
    ] {
        v.bg_stroke = Stroke::NONE;
        v.corner_radius = egui::CornerRadius::same(7);
        v.expansion = 0.0;
        v.fg_stroke = Stroke::new(1.0_f32, p.text);
    }
    s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    s.visuals.widgets.inactive.bg_fill = p.surface;
    s.visuals.widgets.hovered.weak_bg_fill = p.hover;
    s.visuals.widgets.hovered.bg_fill = p.hover;
    s.visuals.widgets.active.weak_bg_fill = p.hover;
    s.visuals.widgets.active.bg_fill = p.hover;
    s.spacing.item_spacing = Vec2::new(6.0, 4.0);
    s.spacing.button_padding = Vec2::new(9.0, 5.0);
    s.spacing.interact_size = Vec2::new(32.0, 28.0);
    s.spacing.scroll.bar_width = 5.0;
    s.spacing.scroll.floating = true;
    s.text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    s.text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    s.text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    s.text_styles
        .insert(TextStyle::Heading, FontId::proportional(21.0));
    ctx.set_style_of(theme, s);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }));
    ctx.request_repaint();
}

fn icon(ui: &mut Ui, name: &str, tip: &str) -> egui::Response {
    sized_icon(ui, name, tip, 18.0)
}
fn sized_icon(ui: &mut Ui, name: &str, tip: &str, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), egui::Sense::click());
    let p = Palette::new(ui.visuals().dark_mode);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 7.0, p.hover);
    }
    super::icons::paint(
        ui,
        name,
        Rect::from_center_size(rect.center(), Vec2::splat(size)),
        if response.hovered() { p.text } else { p.icon },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn row(ui: &mut Ui, label: &str, selected: bool, indent: f32, p: Palette) -> egui::Response {
    icon_row(ui, &[], label, selected, indent, p)
}
fn icon_row(
    ui: &mut Ui,
    icons: &[&str],
    label: &str,
    selected: bool,
    indent: f32,
    p: Palette,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 29.0), egui::Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(rect, 7.0, p.hover);
    }
    let mut left = rect.left() + 10.0 + indent;
    for name in icons {
        super::icons::paint(
            ui,
            name,
            Rect::from_center_size(
                egui::pos2(left + 8.0, rect.center().y),
                Vec2::splat(if name.starts_with("arrow-") {
                    14.0
                } else {
                    16.0
                }),
            ),
            p.icon,
        );
        left += 20.0;
    }
    let max_chars = ((rect.right() - left - 10.0) / 7.0).max(3.0) as usize;
    let shown = if label.chars().count() > max_chars {
        format!(
            "{}…",
            label
                .chars()
                .take(max_chars.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        label.to_owned()
    };
    ui.painter().with_clip_rect(rect.shrink(2.0)).text(
        egui::pos2(left, rect.center().y),
        Align2::LEFT_CENTER,
        shown,
        FontId::proportional(13.0),
        p.text,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn source_label(ui: &mut Ui, name: &str, label: &str, p: Palette) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add(super::icons::image(ui, name, 16.0, p.icon));
        ui.add(egui::Label::new(RichText::new(label).size(12.0)).truncate())
    })
    .inner
}
fn caption(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(RichText::new(text).size(12.0).color(p.muted).strong());
}
fn region<R>(ui: &mut Ui, rect: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            ui.set_width(rect.width());
            f(ui)
        },
    )
    .inner
}
fn project_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn window_button(ui: &mut Ui, rect: Rect, name: &str, label: &str, close: bool) -> bool {
    let p = Palette::new(ui.visuals().dark_mode);
    let response = ui.interact(
        rect,
        ui.id().with(("window_button", name)),
        egui::Sense::click(),
    );
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 0.0, if close { rgb(196, 43, 28) } else { p.hover });
    }
    let color = if close && (response.hovered() || response.has_focus()) {
        Color32::WHITE
    } else {
        p.icon
    };
    super::icons::paint(
        ui,
        name,
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response.on_hover_text(label).clicked()
}

fn window_resize(ctx: &Context) {
    use egui::{CursorIcon, ResizeDirection};
    if ctx.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    }) {
        return;
    }
    let r = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let edge = 5.0;
    let left = pos.x <= r.left() + edge;
    let right = pos.x >= r.right() - edge;
    let top = pos.y <= r.top() + edge;
    let bottom = pos.y >= r.bottom() - edge;
    let (direction, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary)) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
    }
}

impl App {
    fn toggle_theme(&mut self, ctx: &Context) {
        self.dark = !self.dark;
        // Apply at the next frame boundary; never mix two palettes in one frame.
        ctx.request_repaint();
    }
    pub(super) fn render_workspace(&mut self, ctx: &Context) {
        let p = Palette::new(self.dark);
        egui::TopBottomPanel::top("application_menu")
            .exact_height(32.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let buttons = 44.0;
                let control_left = bounds.right() - buttons * 3.0;
                let menu_rect = Rect::from_min_max(
                    egui::pos2(bounds.left() + 8.0, bounds.top()),
                    egui::pos2(control_left, bounds.bottom()),
                );
                let left_end = region(ui, menu_rect, |ui| {
                    egui::menu::bar(ui, |ui| {
                        if sized_icon(ui, "sidebar-left", "Показать или скрыть историю", 20.0)
                            .clicked()
                        {
                            self.sidebar = !self.sidebar
                        }
                        ui.menu_button("Файл", |ui| {
                            if ui.button("Новый чат Codex").clicked() {
                                self.new_chat();
                                ui.close_menu();
                            }
                            if ui.button("Новый чат ChatGPT · Подписка").clicked()
                            {
                                self.plan.open_for(None, self.active.is_some());
                                ui.close_menu();
                            }
                            if ui.button("Настройки / импорт").clicked() {
                                self.settings = true;
                                ui.close_menu();
                            }
                            if ui.button("Выход").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                        ui.menu_button("Вид", |ui| {
                            if ui.button("История").clicked() {
                                self.sidebar = !self.sidebar;
                                ui.close_menu();
                            }
                            if ui.button("Панель сведений").clicked() {
                                self.inspector = !self.inspector;
                                ui.close_menu();
                            }
                            if ui
                                .button(if self.dark {
                                    "Светлая тема"
                                } else {
                                    "Тёмная тема"
                                })
                                .clicked()
                            {
                                self.toggle_theme(ctx);
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Справка", |ui| {
                            if ui.button("О проекте на GitHub").clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(
                                    "https://github.com/kuminovvv/rust-cos",
                                ));
                                ui.close_menu();
                            }
                        });
                        ui.cursor().left()
                    })
                    .inner
                });
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let drag_rect = Rect::from_min_max(
                    egui::pos2(left_end.min(control_left), bounds.top() + 5.0),
                    egui::pos2(control_left, bounds.bottom()),
                );
                let drag = ui.interact(
                    drag_rect,
                    ui.id().with("title_drag"),
                    egui::Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                for (index, (name, label, command)) in [
                    (
                        "minus-sign",
                        "Свернуть",
                        egui::ViewportCommand::Minimized(true),
                    ),
                    (
                        if maximized { "copy-01" } else { "square" },
                        if maximized {
                            "Восстановить"
                        } else {
                            "Развернуть"
                        },
                        egui::ViewportCommand::Maximized(!maximized),
                    ),
                    ("cancel-01", "Закрыть", egui::ViewportCommand::Close),
                ]
                .into_iter()
                .enumerate()
                {
                    let rect = Rect::from_min_size(
                        egui::pos2(control_left + index as f32 * buttons, bounds.top()),
                        Vec2::new(buttons, 32.0),
                    );
                    if window_button(ui, rect, name, label, index == 2) {
                        ctx.send_viewport_cmd(command);
                    }
                }
            });

        egui::SidePanel::left("navigation_rail")
            .exact_width(48.0)
            .resizable(false)
            .show_separator_line(self.sidebar)
            .frame(
                Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::same(7)),
            )
            .show(ctx, |ui| {
                ui.set_min_height(ui.available_height());
                ui.vertical_centered(|ui| {
                    if icon(ui, "home-01", "Чаты").clicked() {
                        self.sidebar = true;
                    }
                    if icon(ui, "add-01", "Новый чат").clicked() {
                        self.new_chat();
                    }
                    if icon(ui, "search-01", "Поиск чатов").clicked() {
                        self.sidebar = true;
                        self.focus_search = true;
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    if icon(ui, "sidebar-right", "Панель сведений").clicked() {
                        self.inspector = !self.inspector;
                    }
                });
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    if icon(ui, "settings-01", "Настройки").clicked() {
                        self.settings = true;
                    }
                    if icon(
                        ui,
                        if self.dark { "sun-01" } else { "moon-01" },
                        "Переключить тему",
                    )
                    .clicked()
                    {
                        self.toggle_theme(ctx);
                    }
                });
            });
        if self.sidebar {
            egui::SidePanel::left("conversation_sidebar")
                .resizable(true)
                .show_separator_line(false)
                .default_width(234.0)
                .width_range(190.0..=320.0)
                .frame(
                    Frame::new()
                        .fill(p.sidebar)
                        .inner_margin(egui::Margin::symmetric(8, 9)),
                )
                .show(ctx, |ui| {
                    ui.set_min_height(ui.available_height());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Rust CoS").size(17.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon(ui, "search-01", "Поиск").clicked() {
                                self.focus_search = true;
                            }
                            if icon(ui, "arrow-left-01", "Свернуть историю").clicked()
                            {
                                self.sidebar = false;
                            }
                        });
                    });
                    ui.add_space(5.0);
                    if icon_row(ui, &["edit-02"], "Новый чат", false, 0.0, p).clicked() {
                        self.new_chat();
                    }
                    ui.add_space(6.0);
                    let search = ui.add(
                        TextEdit::singleline(&mut self.search)
                            .hint_text("Поиск по чатам")
                            .desired_width(f32::INFINITY),
                    );
                    if self.focus_search {
                        search.request_focus();
                        self.focus_search = false;
                    }
                    if search.changed() {
                        self.reload();
                    }
                    ui.add_space(12.0);
                    let mut groups: BTreeMap<&str, Vec<&rust_cos_core::Chat>> = BTreeMap::new();
                    if self.search.trim().is_empty() {
                        for path in &self.projects {
                            groups.entry(path).or_default();
                        }
                    }
                    for chat in self
                        .chats
                        .iter()
                        .filter(|c| !c.archive && !c.workspace.is_empty())
                    {
                        groups.entry(&chat.workspace).or_default().push(chat);
                    }
                    let mut choose = None;
                    let mut new_workspace = None;
                    let mut add_project = false;
                    let mut rename_chat = None;
                    let mut export_chat = None;
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .min_scrolled_height(0.0)
                        .max_height((ui.available_height() - 28.0).max(0.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                caption(ui, "Проекты", p);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon(ui, "add-01", "Добавить проект").clicked()
                                    {
                                        add_project = true;
                                    }
                                });
                            });
                            if groups.is_empty() {
                                ui.label(
                                    RichText::new("Нет рабочих проектов")
                                        .color(p.muted)
                                        .size(12.0),
                                );
                            }
                            for (path, chats) in groups {
                                let name = project_name(path);
                                let expanded = ui
                                    .ctx()
                                    .data(|d| {
                                        d.get_temp::<bool>(egui::Id::new(("project_open", path)))
                                    })
                                    .unwrap_or(true);
                                let id = egui::Id::new(("project_open", path));
                                let response = icon_row(
                                    ui,
                                    &[
                                        if expanded {
                                            "arrow-down-01"
                                        } else {
                                            "arrow-right-01"
                                        },
                                        "folder-01",
                                    ],
                                    &name,
                                    false,
                                    0.0,
                                    p,
                                );
                                if response.clicked() {
                                    ui.ctx().data_mut(|d| d.insert_temp(id, !expanded));
                                }
                                response.context_menu(|ui| {
                                    if ui.button("Новый чат в проекте").clicked() {
                                        new_workspace = Some(path.to_owned());
                                        ui.close_menu();
                                    }
                                });
                                if expanded {
                                    for chat in chats {
                                        let response = row(
                                            ui,
                                            &chat.title,
                                            self.selected == Some(chat.id),
                                            14.0,
                                            p,
                                        );
                                        if response.clicked() {
                                            choose = Some(chat.id);
                                        }
                                        response.context_menu(|ui| {
                                            if ui.button("Переименовать").clicked() {
                                                rename_chat = Some((chat.id, chat.title.clone()));
                                                ui.close_menu();
                                            }
                                            if ui.button("Экспорт Markdown…").clicked() {
                                                export_chat = Some(chat.id);
                                                ui.close_menu();
                                            }
                                        });
                                    }
                                }
                                ui.add_space(5.0);
                            }
                            ui.add_space(12.0);
                            caption(ui, "Недавние", p);
                            for chat in &self.chats {
                                let response = row(
                                    ui,
                                    &chat.title,
                                    self.selected == Some(chat.id)
                                        && (chat.archive || chat.workspace.is_empty()),
                                    0.0,
                                    p,
                                );
                                if response.clicked() {
                                    choose = Some(chat.id);
                                }
                                response.context_menu(|ui| {
                                    if ui.button("Переименовать").clicked() {
                                        rename_chat = Some((chat.id, chat.title.clone()));
                                        ui.close_menu();
                                    }
                                    if ui.button("Экспорт Markdown…").clicked() {
                                        export_chat = Some(chat.id);
                                        ui.close_menu();
                                    }
                                });
                            }
                            if self.chats.is_empty() {
                                ui.label(
                                    RichText::new(if self.search.is_empty() {
                                        "История пока пуста"
                                    } else {
                                        "Ничего не найдено"
                                    })
                                    .color(p.muted)
                                    .size(12.0),
                                );
                            }
                        });
                    if let Some(id) = choose {
                        self.select(id);
                    }
                    if let Some(path) = new_workspace {
                        self.workspace = path;
                        self.new_chat();
                    }
                    if add_project {
                        self.choose_project(true);
                    }
                    if let Some(value) = rename_chat {
                        self.rename = Some(value);
                    }
                    if let Some(id) = export_chat {
                        self.export_chat(id);
                    }
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        ui.label(
                            RichText::new("Локальное рабочее пространство")
                                .size(11.0)
                                .color(p.muted),
                        );
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(p.canvas)
                    .corner_radius(12)
                    .outer_margin(egui::Margin {
                        left: 0,
                        right: 4,
                        top: 0,
                        bottom: 4,
                    })
                    .inner_margin(egui::Margin::same(2)),
            )
            .show(ctx, |ui| {
                let available = ui.max_rect();
                ui.set_clip_rect(ui.clip_rect().intersect(available));
                let title = self
                    .current
                    .as_ref()
                    .map(|c| c.title.as_str())
                    .unwrap_or("Новый чат");
                let title = title.to_owned();
                let top = Rect::from_min_max(
                    available.min,
                    egui::pos2(available.right(), available.top() + 46.0),
                );
                region(ui, top.shrink2(Vec2::new(12.0, 6.0)), |ui| {
                    ui.horizontal(|ui| {
                        if !self.sidebar && icon(ui, "menu-01", "Показать историю").clicked()
                        {
                            self.sidebar = true;
                        }
                        ui.add(super::icons::image(ui, "folder-01", 16.0, p.muted));
                        ui.add(
                            egui::Label::new(RichText::new(&title).size(13.0).strong()).truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon(ui, "sidebar-right", "Сведения о чате").clicked() {
                                self.inspector = !self.inspector;
                            }
                            ui.menu_image_button(
                                super::icons::image(ui, "more-horizontal", 18.0, p.muted),
                                |ui| {
                                    if let Some(chat) = &self.current {
                                        if ui.button("Переименовать").clicked() {
                                            self.rename = Some((chat.id, chat.title.clone()));
                                            ui.close_menu();
                                        }
                                        if ui.button("Экспорт Markdown…").clicked() {
                                            let id = chat.id;
                                            self.export_chat(id);
                                            ui.close_menu();
                                        }
                                    }
                                    if ui.button("Настройки").clicked() {
                                        self.settings = true;
                                        ui.close_menu();
                                    }
                                    if self.selected.is_some()
                                        && self.active.is_none()
                                        && ui.button("Удалить локальный чат").clicked()
                                    {
                                        self.confirm_delete = true;
                                        ui.close_menu();
                                    }
                                },
                            );
                        });
                    });
                });
                let content =
                    Rect::from_min_max(egui::pos2(available.left(), top.bottom()), available.max);
                let show_inspector = self.inspector && content.width() >= 930.0;
                let inspector_width = 234.0;
                let chat_area = if show_inspector && content.width() < 1180.0 {
                    Rect::from_min_max(
                        content.min,
                        egui::pos2(content.right() - inspector_width - 12.0, content.bottom()),
                    )
                } else {
                    content
                };
                let width = (chat_area.width() - 40.0).clamp(300.0, 704.0);
                let left = chat_area.center().x - width / 2.0;
                let archive = self.current.as_ref().is_some_and(|c| c.archive);
                let plan_chat = self
                    .current
                    .as_ref()
                    .is_some_and(|c| c.plan_account.is_some());
                let composer_h = if archive {
                    44.0
                } else if self.pending_attachments.is_empty() {
                    104.0
                } else {
                    138.0
                };
                let status_h = if self.error.is_some() { 44.0 } else { 24.0 };
                let composer_bottom = content.bottom() - status_h - 10.0;
                let composer = Rect::from_min_size(
                    egui::pos2(left, composer_bottom - composer_h),
                    Vec2::new(width, composer_h),
                );
                let history = Rect::from_min_max(
                    egui::pos2(left, content.top() + 14.0),
                    egui::pos2(left + width, composer.top() - 16.0),
                );
                region(ui, history, |ui| {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(width);
                            if self.messages.is_empty() {
                                ui.add_space((history.height() * 0.34).max(10.0));
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("Чем могу помочь?").size(28.0).strong());
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new("Локальное пространство для работы с ИИ")
                                            .size(13.0)
                                            .color(p.muted),
                                    );
                                });
                            }
                            for msg in &self.messages {
                                if msg.role == "user" {
                                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                        Frame::new()
                                            .fill(p.bubble)
                                            .corner_radius(20)
                                            .inner_margin(egui::Margin::symmetric(15, 12))
                                            .show(ui, |ui| {
                                                ui.set_max_width(width * 0.70);
                                                ui.with_layout(
                                                    Layout::top_down(Align::Min),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&msg.content)
                                                                    .size(14.0),
                                                            )
                                                            .wrap()
                                                            .selectable(true),
                                                        );
                                                        for attachment in &msg.attachments {
                                                            ui.horizontal(|ui| {
                                                                ui.add(super::icons::image(
                                                                    ui, "file-02", 16.0, p.muted,
                                                                ));
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{} · {} КБ",
                                                                        attachment.name,
                                                                        attachment
                                                                            .bytes
                                                                            .div_ceil(1024)
                                                                    ))
                                                                    .size(12.0)
                                                                    .color(p.muted),
                                                                );
                                                            });
                                                        }
                                                    },
                                                );
                                            });
                                    });
                                    ui.add_space(23.0);
                                } else {
                                    if msg.role == "note" {
                                        ui.label(
                                            RichText::new("Система").size(12.0).color(p.muted),
                                        );
                                    }
                                    if msg.role == "assistant" {
                                        egui_commonmark::CommonMarkViewer::new().show(
                                            ui,
                                            &mut self.markdown,
                                            &msg.content,
                                        );
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&msg.content).size(14.0),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    }
                                    if icon(ui, "copy-01", "Копировать сообщение").clicked()
                                    {
                                        ctx.copy_text(msg.content.clone());
                                    }
                                    ui.add_space(19.0);
                                }
                            }
                            if self
                                .active
                                .as_ref()
                                .is_some_and(|(id, _)| Some(*id) == self.selected)
                            {
                                if !self.streaming.is_empty() {
                                    ui.add(
                                        egui::Label::new(&self.streaming).wrap().selectable(true),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(if plan_chat {
                                            "ChatGPT отвечает"
                                        } else {
                                            "Агент работает"
                                        })
                                        .color(p.muted)
                                        .size(13.0),
                                    );
                                });
                            }
                        });
                });
                region(ui, composer, |ui| {
                    if archive {
                        ui.label(RichText::new("Архив ChatGPT · Только чтение").color(p.muted));
                        return;
                    }
                    Frame::new()
                        .fill(p.composer)
                        .corner_radius(22)
                        .inner_margin(egui::Margin::symmetric(13, 9))
                        .show(ui, |ui| {
                            ui.set_width(width - 26.0);
                            if !self.pending_attachments.is_empty() {
                                let mut remove = None;
                                ScrollArea::horizontal().max_height(32.0).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for (i, attachment) in
                                            self.pending_attachments.iter().enumerate()
                                        {
                                            let info = attachment.info();
                                            let short =
                                                info.name.chars().take(24).collect::<String>();
                                            Frame::new()
                                                .fill(p.surface)
                                                .corner_radius(8)
                                                .inner_margin(4)
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{short} · {} КБ",
                                                                info.bytes.div_ceil(1024)
                                                            ))
                                                            .size(12.0),
                                                        )
                                                        .on_hover_text(&info.name);
                                                        if icon(ui, "cancel-01", "Удалить вложение")
                                                            .clicked()
                                                        {
                                                            remove = Some(i);
                                                        }
                                                    });
                                                });
                                        }
                                    });
                                });
                                if let Some(index) = remove {
                                    self.pending_attachments.remove(index);
                                }
                            }
                            let editor = ui.add_sized(
                                [width - 26.0, 48.0],
                                TextEdit::multiline(&mut self.prompt)
                                    .hint_text("Работайте с Rust CoS")
                                    .frame(false)
                                    .desired_rows(2),
                            );
                            let submit = editor.has_focus()
                                && ui
                                    .input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
                            ui.horizontal(|ui| {
                                ui.menu_image_button(
                                    super::icons::image(ui, "add-01", 18.0, p.muted),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                !plan_chat && self.pending_attachments.len()
                                                    < rust_cos_core::attachments::MAX_ATTACHMENTS,
                                                Button::new("Добавить файл или изображение"),
                                            )
                                            .clicked()
                                        {
                                            self.choose_attachment();
                                            ui.close_menu();
                                        }
                                        if ui.button("Новый чат ChatGPT · Подписка").clicked()
                                        {
                                            self.plan.open_for(None, self.active.is_some());
                                            ui.close_menu();
                                        }
                                        if ui.button("Рабочая папка и настройки").clicked()
                                        {
                                            self.settings = true;
                                            ui.close_menu();
                                        }
                                    },
                                );
                                if plan_chat {
                                    ui.label(
                                        RichText::new("Подписка ChatGPT").color(p.muted).size(12.0),
                                    );
                                } else {
                                    ui.menu_button(
                                        RichText::new(if self.allow_write {
                                            "Запись в папку"
                                        } else {
                                            "Только чтение"
                                        })
                                        .color(if self.allow_write {
                                            rgb(229, 139, 83)
                                        } else {
                                            p.muted
                                        })
                                        .size(12.0),
                                        |ui| {
                                            if ui.button("Только чтение").clicked() {
                                                self.allow_write = false;
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button("Разрешить запись в рабочую папку")
                                                .clicked()
                                            {
                                                self.allow_write = true;
                                                ui.close_menu();
                                            }
                                        },
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some((_, run)) = &self.active {
                                        if ui
                                            .add_sized(
                                                [31.0, 31.0],
                                                Button::image(super::icons::image(
                                                    ui,
                                                    "stop",
                                                    18.0,
                                                    Color32::WHITE,
                                                ))
                                                .image_tint_follows_text_color(false)
                                                .fill(p.accent)
                                                .corner_radius(16),
                                            )
                                            .on_hover_text("Остановить")
                                            .clicked()
                                        {
                                            run.cancel.store(true, Ordering::Relaxed);
                                        }
                                    } else {
                                        let ready = !self.prompt.trim().is_empty()
                                            || !self.pending_attachments.is_empty();
                                        if ui
                                            .add_enabled(
                                                ready,
                                                Button::image(super::icons::image(
                                                    ui,
                                                    "arrow-up-02",
                                                    18.0,
                                                    Color32::WHITE,
                                                ))
                                                .image_tint_follows_text_color(false)
                                                .min_size(Vec2::splat(31.0))
                                                .fill(p.accent)
                                                .corner_radius(16),
                                            )
                                            .on_hover_text("Отправить · Ctrl+Enter")
                                            .clicked()
                                            || submit
                                        {
                                            self.send();
                                        }
                                    }
                                    if ui
                                        .add_enabled(
                                            self.active.is_none(),
                                            Button::new(
                                                RichText::new(self.model_label())
                                                    .size(12.0)
                                                    .color(p.text),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Модель и уровень рассуждений")
                                        .clicked()
                                    {
                                        self.open_models();
                                    }
                                });
                            });
                        });
                });
                let status = Rect::from_min_max(
                    egui::pos2(left, composer.bottom() + 4.0),
                    egui::pos2(left + width, content.bottom()),
                );
                region(ui, status, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&self.status).color(p.muted).size(11.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("История на устройстве")
                                    .color(p.muted)
                                    .size(11.0),
                            );
                        });
                    });
                    if let Some(e) = &self.error {
                        ui.label(RichText::new(e).color(rgb(226, 115, 115)).size(12.0));
                    }
                });
                if show_inspector {
                    let dock = Rect::from_min_size(
                        egui::pos2(
                            content.right() - inspector_width - 12.0,
                            content.top() + 10.0,
                        ),
                        Vec2::new(inspector_width, 280.0),
                    );
                    region(ui, dock, |ui| {
                        Frame::new()
                            .fill(p.surface)
                            .corner_radius(16)
                            .inner_margin(14)
                            .show(ui, |ui| {
                                ui.set_width(inspector_width - 28.0);
                                caption(ui, "Результаты", p);
                                if let Some(message) =
                                    self.messages.iter().rev().find(|m| m.role == "assistant")
                                {
                                    if icon_row(ui, &["copy-01"], "Копировать ответ", false, 0.0, p)
                                        .clicked()
                                    {
                                        ctx.copy_text(message.content.clone());
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("Пока нет ответа").color(p.muted).size(12.0),
                                    );
                                }
                                ui.add_space(12.0);
                                caption(ui, "Источники", p);
                                source_label(
                                    ui,
                                    if archive { "file-02" } else { "computer" },
                                    if archive {
                                        "Локальный архив ChatGPT"
                                    } else if plan_chat {
                                        "ChatGPT · Подписка"
                                    } else {
                                        "Codex CLI"
                                    },
                                    p,
                                );
                                source_label(ui, "database-01", "Локальная история SQLite", p);
                                if let Some(chat) = &self.current {
                                    if !chat.workspace.is_empty() {
                                        source_label(
                                            ui,
                                            "folder-01",
                                            &project_name(&chat.workspace),
                                            p,
                                        )
                                        .on_hover_text(&chat.workspace);
                                    }
                                }
                                ui.add_space(8.0);
                                if row(ui, "Настройки подключения", false, 0.0, p).clicked()
                                {
                                    self.settings = true;
                                }
                            });
                    });
                }
            });
        window_resize(ctx);
    }
}
