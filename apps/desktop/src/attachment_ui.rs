use eframe::egui;
use rust_cos_core::attachments::Attachment;
use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

pub struct Preview {
    attachment: Attachment,
    content: Content,
    path: String,
    status: Option<Result<(), String>>,
    saving: bool,
}

enum Content {
    Text,
    Image(egui::TextureHandle),
    Error(String),
}

pub(super) fn decode_image(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|_| "Изображение повреждено или слишком велико для предпросмотра".to_owned())?;
    let thumb = if decoded.width() > 1200 || decoded.height() > 1200 {
        decoded.thumbnail(1200, 1200).into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [thumb.width() as usize, thumb.height() as usize],
        thumb.as_raw(),
    ))
}

impl Preview {
    pub fn new(ctx: &egui::Context, attachment: Attachment, workspace: &str) -> Self {
        let content = if attachment.is_image() {
            match decode_image(attachment.bytes()) {
                Ok(image) => Content::Image(ctx.load_texture(
                    "attachment-preview",
                    image,
                    egui::TextureOptions::LINEAR,
                )),
                Err(e) => Content::Error(e),
            }
        } else {
            Content::Text
        };
        let folder = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|p| p.join("Downloads"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| PathBuf::from(workspace));
        let path = folder
            .join(attachment.suggested_name())
            .display()
            .to_string();
        Self {
            attachment,
            content,
            path,
            status: None,
            saving: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let info = self.attachment.info();
        let mut close = false;
        let dismissed = super::ui::dialog(ctx, "Вложение", 520.0, |ui| {
            ui.label(super::ui::section_title(&info.name));
            ui.label(
                egui::RichText::new(format!(
                    "Локальная копия · {} КБ",
                    info.bytes.div_ceil(1024)
                ))
                .weak(),
            );
            ui.add_space(8.0);
            match &self.content {
                Content::Text => {
                    let text = std::str::from_utf8(self.attachment.bytes()).unwrap_or("");
                    egui::ScrollArea::vertical()
                        .id_salt("attachment-text")
                        .max_height(240.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).monospace())
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                    if ui.button("Копировать текст").clicked() {
                        ctx.copy_text(text.to_owned());
                    }
                }
                Content::Image(texture) => {
                    let original = texture.size_vec2();
                    let scale = (ui.available_width() / original.x)
                        .min(300.0 / original.y)
                        .min(1.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new((texture.id(), original * scale)));
                    });
                }
                Content::Error(e) => {
                    ui.label(e);
                }
            }
            ui.add_space(12.0);
            ui.separator();
            if !self.saving {
                ui.horizontal(|ui| {
                    if ui
                        .add(super::ui::primary_button(ui, "Сохранить копию…"))
                        .clicked()
                    {
                        self.saving = true;
                    }
                    if ui.button("Закрыть").clicked() {
                        close = true;
                    }
                });
            } else {
                ui.label("Полный путь к новому файлу. Существующие файлы не перезаписываются.");
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        self.saving = false;
                        self.status = None;
                    }
                    if ui
                        .add(super::ui::primary_button(ui, "Сохранить файл"))
                        .clicked()
                    {
                        self.status = Some(self.attachment.save_copy(Path::new(self.path.trim())));
                    }
                });
            }
            match &self.status {
                Some(Ok(())) => {
                    ui.label("Копия сохранена");
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                None => {}
            }
        });
        close || dismissed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_image_and_invalid_input() {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]));
        let mut bytes = Cursor::new(Vec::new());
        img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let decoded = decode_image(bytes.get_ref()).unwrap();
        assert_eq!(decoded.size, [2, 2]);
        assert_eq!(decoded.pixels[0], egui::Color32::BLUE);
        assert!(decode_image(b"invalid").is_err());
    }
}
