//! Locally bundled MIT-licensed Hugeicons SVGs; rasterized at the actual display pixel size.
use eframe::egui::{self, Color32, Context, Rect, TextureHandle, Ui, Vec2};

fn source(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "home-01" => include_bytes!("../assets/icons/home-01-stroke-rounded.svg"),
        "add-01" => include_bytes!("../assets/icons/add-01-stroke-rounded.svg"),
        "search-01" => include_bytes!("../assets/icons/search-01-stroke-rounded.svg"),
        "sidebar-left" => include_bytes!("../assets/icons/sidebar-left-stroke-rounded.svg"),
        "arrow-left-01" => include_bytes!("../assets/icons/arrow-left-01-angular.svg"),
        "menu-01" => include_bytes!("../assets/icons/menu-01-stroke-rounded.svg"),
        "copy-01" => include_bytes!("../assets/icons/copy-01-stroke-rounded.svg"),
        "settings-01" => include_bytes!("../assets/icons/settings-01-stroke-rounded.svg"),
        "sun-01" => include_bytes!("../assets/icons/sun-01-stroke-rounded.svg"),
        "moon-01" => include_bytes!("../assets/icons/moon-01-stroke-rounded.svg"),
        "edit-02" => include_bytes!("../assets/icons/edit-02-stroke-rounded.svg"),
        "folder-01" => include_bytes!("../assets/icons/folder-01-stroke-rounded.svg"),
        "arrow-down-01" => include_bytes!("../assets/icons/arrow-down-01-angular.svg"),
        "arrow-right-01" => include_bytes!("../assets/icons/arrow-right-01-angular.svg"),
        "arrow-up-01" => include_bytes!("../assets/icons/arrow-up-01-angular.svg"),
        "arrow-up-02" => include_bytes!("../assets/icons/arrow-up-02-angular.svg"),
        "stop" => include_bytes!("../assets/icons/stop-stroke-rounded.svg"),
        "more-horizontal" => include_bytes!("../assets/icons/more-horizontal-stroke-rounded.svg"),
        "database-01" => include_bytes!("../assets/icons/database-01-stroke-rounded.svg"),
        "computer" => include_bytes!("../assets/icons/computer-stroke-rounded.svg"),
        "file-02" => include_bytes!("../assets/icons/file-02-stroke-rounded.svg"),
        "minus-sign" => include_bytes!("../assets/icons/minus-sign-stroke-rounded.svg"),
        "square" => include_bytes!("../assets/icons/square-stroke-rounded.svg"),
        "cancel-01" => include_bytes!("../assets/icons/cancel-01-stroke-rounded.svg"),
        _ => return None,
    })
}
fn rasterize(svg: &[u8], pixels: u32) -> Option<egui::ColorImage> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let transform = resvg::tiny_skia::Transform::from_scale(
        pixels as f32 / tree.size().width(),
        pixels as f32 / tree.size().height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let rgba = pixmap
        .data()
        .chunks_exact(4)
        .flat_map(|p| [255, 255, 255, p[3]])
        .collect::<Vec<_>>();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [pixels as usize; 2],
        &rgba,
    ))
}
fn pixel_size(points: f32, ppp: f32) -> u32 {
    (points * ppp).round().clamp(1.0, 256.0) as u32
}
fn texture(ctx: &Context, name: &str, pixels: u32) -> Option<TextureHandle> {
    let id = egui::Id::new(("hugeicons_svg", name, pixels));
    if let Some(handle) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let image = rasterize(source(name)?, pixels)?;
    let handle = ctx.load_texture(
        format!("hugeicons/{name}/{pixels}px"),
        image,
        egui::TextureOptions::NEAREST,
    );
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    Some(handle)
}
pub fn paint(ui: &Ui, name: &str, rect: Rect, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let pixels = pixel_size(rect.width(), ppp);
    let min = egui::pos2(
        (rect.min.x * ppp).round() / ppp,
        (rect.min.y * ppp).round() / ppp,
    );
    let aligned = Rect::from_min_size(min, Vec2::splat(pixels as f32 / ppp));
    if let Some(handle) = texture(ui.ctx(), name, pixels) {
        ui.painter().image(
            handle.id(),
            aligned,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            color,
        );
    }
}
pub fn image(ui: &Ui, name: &str, size: f32, color: Color32) -> egui::Image<'static> {
    let ppp = ui.ctx().pixels_per_point();
    let pixels = pixel_size(size, ppp);
    let handle = texture(ui.ctx(), name, pixels).expect("bundled Hugeicons SVG must render");
    egui::Image::new((handle.id(), Vec2::splat(pixels as f32 / ppp))).tint(color)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_bundled_icons_render() {
        for name in [
            "home-01",
            "add-01",
            "search-01",
            "sidebar-left",
            "arrow-left-01",
            "menu-01",
            "copy-01",
            "settings-01",
            "sun-01",
            "moon-01",
            "edit-02",
            "folder-01",
            "arrow-down-01",
            "arrow-right-01",
            "arrow-up-01",
            "arrow-up-02",
            "stop",
            "more-horizontal",
            "database-01",
            "computer",
            "file-02",
            "minus-sign",
            "square",
            "cancel-01",
        ] {
            for size in [14, 16, 18, 20, 22, 25, 28, 33, 44] {
                let img = rasterize(source(name).unwrap(), size).unwrap();
                assert_eq!(img.size, [size as usize; 2]);
                assert!(
                    img.pixels.iter().any(|c| c.a() > 100),
                    "empty icon {name} at {size}px"
                );
            }
        }
    }
    #[test]
    fn dpi_sizes_follow_physical_pixels() {
        assert_eq!(pixel_size(20.0, 1.0), 20);
        assert_eq!(pixel_size(20.0, 1.25), 25);
        assert_eq!(pixel_size(22.0, 1.5), 33);
        assert_eq!(pixel_size(22.0, 2.0), 44);
    }
}
