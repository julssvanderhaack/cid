//! Lo que se abre para mirar y no para editar: las imágenes (PNG, JPEG, GIF
//! con su animación, WebP, BMP, ICO), decodificadas en otro hilo. El lector
//! de PDF está en `pdfview.rs`.

use crate::i18n::tr;
use crate::theme::mix;
use crate::viewsel::ViewMenu;
use crate::widgets::{ui_font, Look};
use egui::{pos2, vec2, Align2, Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

pub fn is_image(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico")
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf"))
}

// ---- imágenes ---------------------------------------------------------------

const FRAME_BUDGET: usize = 320 * 1024 * 1024; // bytes de todos los fotogramas de un GIF

type Decoded = (Vec<(ColorImage, f32)>, [usize; 2]);

pub struct ImageView {
    rx: Option<Receiver<Result<Decoded, String>>>,
    frames: Vec<(TextureHandle, f32)>, // con lo que dura cada uno, en segundos
    pub size: [usize; 2],
    pub error: Option<String>,
    zoom: f32, // 0: ajustada a la vista
    fit: f32,  // la escala con la que cabe entera
    offset: Vec2,
    name: String,
    /// Se ha pulsado con el botón derecho: el menú que toca (copiar la imagen).
    pub context: Option<ViewMenu>,
}

fn decode(path: &Path, max_side: u32) -> Result<Decoded, String> {
    use image::AnimationDecoder;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let format = image::guess_format(&bytes).map_err(|e| e.to_string())?;
    let to_color = |img: image::RgbaImage| {
        let size = [img.width() as usize, img.height() as usize];
        ColorImage::from_rgba_unmultiplied(size, img.as_raw())
    };
    if format == image::ImageFormat::Gif {
        let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
        let mut frames = Vec::new();
        let mut used = 0usize;
        let mut size = [0, 0];
        for frame in dec.into_frames() {
            let Ok(frame) = frame else { break };
            let (n, d) = frame.delay().numer_denom_ms();
            let secs = (n as f32 / d.max(1) as f32 / 1000.0).max(0.02);
            let buf = frame.into_buffer();
            size = [buf.width() as usize, buf.height() as usize];
            used += buf.as_raw().len();
            let buf = if buf.width() > max_side || buf.height() > max_side {
                image::DynamicImage::ImageRgba8(buf).thumbnail(max_side, max_side).to_rgba8()
            } else {
                buf
            };
            frames.push((to_color(buf), secs));
            if used > FRAME_BUDGET {
                break;
            }
        }
        if !frames.is_empty() {
            return Ok((frames, size));
        }
    }
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let size = [img.width() as usize, img.height() as usize];
    let img = if img.width() > max_side || img.height() > max_side { img.thumbnail(max_side, max_side) } else { img };
    Ok((vec![(to_color(img.to_rgba8()), 0.0)], size))
}

impl ImageView {
    pub fn open(path: &Path, ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let (p, c) = (path.to_path_buf(), ctx.clone());
        let max_side = ctx.input(|i| i.max_texture_side).min(8192) as u32;
        std::thread::spawn(move || {
            let _ = tx.send(decode(&p, max_side));
            c.request_repaint();
        });
        Self {
            rx: Some(rx),
            frames: vec![],
            size: [0, 0],
            error: None,
            zoom: 0.0,
            fit: 1.0,
            offset: Vec2::ZERO,
            name: path.to_string_lossy().into_owned(),
            context: None,
        }
    }

    pub fn info(&self) -> String {
        if self.size[0] == 0 {
            return String::new();
        }
        let anim = if self.frames.len() > 1 { format!(" · {} fotogramas", self.frames.len()) } else { String::new() };
        tr(&format!("{} × {} px{anim}", self.size[0], self.size[1])).into_owned()
    }

    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, pinch: f32) -> bool {
        let t = &lk.t;
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok((frames, size)) => {
                        self.size = size;
                        self.frames = frames
                            .into_iter()
                            .enumerate()
                            .map(|(i, (img, d))| (ui.ctx().load_texture(format!("{}#{i}", self.name), img, TextureOptions::LINEAR), d))
                            .collect();
                    }
                    Err(e) => self.error = Some(e),
                }
                self.rx = None;
            }
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        let resp = ui.interact(rect, ui.scope_id().with(("image", &self.name)), Sense::click_and_drag());
        if let Some(e) = &self.error {
            p.text(rect.center(), Align2::CENTER_CENTER, tr(&format!("No se pudo leer la imagen: {e}")), ui_font(lk.size), t.red);
            return resp.clicked();
        }
        if self.frames.is_empty() {
            p.text(rect.center(), Align2::CENTER_CENTER, tr("Cargando…"), ui_font(lk.size), t.muted);
            return resp.clicked();
        }
        if interactive && resp.secondary_clicked() {
            let at = resp.interact_pointer_pos().unwrap_or(rect.center());
            self.context = Some(ViewMenu { at, image: Some(PathBuf::from(&self.name)), ..Default::default() });
        }
        let (w, h) = (self.size[0] as f32, self.size[1] as f32);
        let ppp = ui.ctx().pixels_per_point();
        let fit = ((rect.width() - 32.0) / w).min((rect.height() - 32.0) / h).min(1.0 / ppp).max(0.01);
        self.fit = fit;
        let mut scale = if self.zoom > 0.0 { self.zoom } else { fit };
        if interactive {
            // La rueda acerca o aleja hacia el ratón; arrastrar mueve; doble clic la ajusta.
            if let Some(mouse) = resp.hover_pos() {
                let (dy, zd) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
                let factor = if (pinch - 1.0).abs() > 0.0005 { pinch } else if (zd - 1.0).abs() > 0.001 { zd } else { (dy * 0.004).exp() };
                if (factor - 1.0).abs() > 0.0005 {
                    let new = (scale * factor).clamp(fit.min(0.05), 32.0);
                    let rel = mouse - rect.center() - self.offset;
                    self.offset -= rel * (new / scale - 1.0);
                    scale = new;
                    self.zoom = new;
                }
            }
            if resp.dragged() {
                self.offset += resp.drag_delta();
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if resp.double_clicked() {
                self.zoom = 0.0;
                self.offset = Vec2::ZERO;
                scale = fit;
            }
        }
        if self.zoom == 0.0 {
            self.offset = Vec2::ZERO;
        }
        let size = vec2(w * scale, h * scale);
        let img = Rect::from_center_size(rect.center() + self.offset, size);
        // El damero, para lo transparente.
        let (a, b) = (mix(t.surface, t.fg, 0.10), mix(t.surface, t.fg, 0.18));
        p.rect_filled(img, 0.0, a);
        let vis = img.intersect(rect);
        let cell = 12.0;
        if vis.is_positive() && vis.width() * vis.height() / (cell * cell) < 40_000.0 {
            let mut y = img.top() + ((vis.top() - img.top()) / cell).floor() * cell;
            while y < vis.bottom() {
                let mut x = img.left() + ((vis.left() - img.left()) / cell).floor() * cell;
                while x < vis.right() {
                    let (ix, iy) = (((x - img.left()) / cell).round() as i64, ((y - img.top()) / cell).round() as i64);
                    if (ix + iy) % 2 == 0 {
                        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(cell, cell)).intersect(img), 0.0, b);
                    }
                    x += cell;
                }
                y += cell;
            }
        }
        // El fotograma que toca.
        let total: f32 = self.frames.iter().map(|f| f.1).sum();
        let mut idx = 0;
        if self.frames.len() > 1 && total > 0.0 {
            let mut at = (ui.input(|i| i.time) % total as f64) as f32;
            for (i, f) in self.frames.iter().enumerate() {
                if at < f.1 {
                    idx = i;
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32((f.1 - at).max(0.01)));
                    break;
                }
                at -= f.1;
            }
        }
        p.image(self.frames[idx].0.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        resp.clicked() || resp.drag_started() || resp.secondary_clicked()
    }

    /// Ctrl++ / Ctrl+- / Ctrl+0.
    pub fn step_zoom(&mut self, d: i32) {
        if d == 0 || self.size[0] == 0 {
            self.zoom = 0.0;
            self.offset = Vec2::ZERO;
        } else {
            let base = if self.zoom > 0.0 { self.zoom } else { self.fit };
            self.zoom = (base * 1.15f32.powi(d)).clamp(0.02, 32.0);
        }
    }

    pub fn zoom_percent(&self) -> Option<u32> {
        (self.zoom > 0.0).then(|| (self.zoom * 100.0).round() as u32)
    }
}

// ---- PDF: el lector está en pdfview.rs ------------------------------------------

pub use crate::pdfview::PdfView;

// ---- una imagen dentro de una vista previa ------------------------------------

pub struct Picture {
    rx: Option<Receiver<Result<Decoded, String>>>,
    tex: Option<TextureHandle>,
    size: [usize; 2],
    name: String,
}

impl Picture {
    pub fn open(path: &Path, ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let (p, c) = (path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(decode(&p, 4096));
            c.request_repaint();
        });
        Self { rx: Some(rx), tex: None, size: [0, 0], name: path.to_string_lossy().into_owned() }
    }

    /// La textura y su tamaño, cuando ya se ha leído.
    pub fn get(&mut self, ctx: &egui::Context) -> Option<(egui::TextureId, [usize; 2])> {
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                if let Ok((mut frames, size)) = res {
                    if !frames.is_empty() {
                        let (img, _) = frames.swap_remove(0);
                        self.size = size;
                        self.tex = Some(ctx.load_texture(format!("pic:{}", self.name), img, TextureOptions::LINEAR));
                    }
                }
                self.rx = None;
            }
        }
        self.tex.as_ref().map(|t| (t.id(), self.size))
    }
}

