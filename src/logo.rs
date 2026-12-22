use egui::{Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions, pos2};

pub fn draw(p: &Painter, rect: Rect) {
    let ctx = p.ctx();
    let size = (rect.width() * ctx.pixels_per_point()).round().clamp(1.0, 512.0) as u32;
    let id = Id::unique(("cid-logo", size));
    let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let pixels = crate::icon::rgba(size);
        let image = ColorImage::from_rgba_unmultiplied([size as usize; 2], &pixels);
        let texture = ctx.load_texture("cid-logo", image, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(texture.id(), rect, uv, Color32::WHITE);
}
