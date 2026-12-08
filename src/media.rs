//! Lo que se abre para mirar y no para editar: las imágenes (PNG, JPEG, GIF
//! con su animación, WebP, BMP, ICO) y los PDF, cuyas páginas dibuja poppler
//! (`pdftoppm`) según se van viendo. Todo se decodifica en otro hilo.

use crate::i18n::tr;
use crate::theme::mix;
use crate::widgets::{ui_font, Look};
use egui::{pos2, vec2, Align2, Color32, ColorImage, Key, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};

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
        resp.clicked() || resp.drag_started()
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

// ---- PDF --------------------------------------------------------------------

pub struct PdfView {
    path: PathBuf,
    pub pages: usize,
    ratio: f32, // alto / ancho de la página
    textures: HashMap<usize, (TextureHandle, u32)>, // con el ancho en píxeles al que se dibujó
    pending: HashSet<usize>,
    tx: Sender<(usize, u32, Result<ColorImage, String>)>,
    rx: Receiver<(usize, u32, Result<ColorImage, String>)>,
    pub scroll: f32,
    pub zoom: f32,
    pub error: Option<String>,
    current: usize,
    scroll_frac: Option<f32>,
}

impl PdfView {
    pub fn open(path: &Path) -> Self {
        let (tx, rx) = channel();
        let mut v = Self {
            path: path.to_path_buf(),
            pages: 0,
            ratio: 1.414,
            textures: HashMap::new(),
            pending: HashSet::new(),
            tx,
            rx,
            scroll: 0.0,
            zoom: 1.0,
            error: None,
            current: 1,
            scroll_frac: None,
        };
        match Command::new("pdfinfo").arg(path).output() {
            Ok(out) if out.status.success() => {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some(n) = line.strip_prefix("Pages:") {
                        v.pages = n.trim().parse().unwrap_or(0);
                    } else if let Some(sz) = line.strip_prefix("Page size:") {
                        let nums: Vec<f32> = sz.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                        if nums.len() >= 2 && nums[0] > 0.0 {
                            v.ratio = nums[1] / nums[0];
                        }
                    }
                }
                if v.pages == 0 {
                    v.error = Some("el PDF no tiene páginas".into());
                }
            }
            Ok(out) => v.error = Some(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("no se pudo leer").to_string()),
            Err(_) => v.error = Some("hace falta poppler (pdfinfo y pdftoppm) para ver los PDF".into()),
        }
        v
    }

    /// Cambia el tamaño sin perder la página por la que se va.
    pub fn set_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(0.25, 5.0);
        if self.zoom > 0.0 {
            self.scroll_frac = Some(zoom / self.zoom);
        }
        self.zoom = zoom;
    }

    pub fn info(&self) -> String {
        if self.pages == 0 {
            return String::new();
        }
        tr(&format!("Página {} de {} · {} %", self.current, self.pages, (self.zoom * 100.0).round())).into_owned()
    }

    fn request(&mut self, page: usize, width: u32, ctx: &egui::Context) {
        if self.pending.len() >= 3 || !self.pending.insert(page) {
            return;
        }
        let (tx, path, ctx) = (self.tx.clone(), self.path.clone(), ctx.clone());
        std::thread::spawn(move || {
            let n = page.to_string();
            let res = Command::new("pdftoppm")
                .args(["-f", &n, "-l", &n, "-scale-to-x", &width.to_string(), "-scale-to-y", "-1", "-png"])
                .arg(&path)
                .output()
                .map_err(|e| e.to_string())
                .and_then(|out| {
                    if out.status.success() {
                        image::load_from_memory(&out.stdout).map_err(|e| e.to_string())
                    } else {
                        Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("error").to_string())
                    }
                })
                .map(|img| {
                    let img = img.to_rgba8();
                    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
                });
            let _ = tx.send((page, width, res));
            ctx.request_repaint();
        });
    }

    /// Dibuja las páginas, una debajo de otra. `keys`: el teclado es suyo.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, keys: bool) -> bool {
        let t = &lk.t;
        let ctx = ui.ctx().clone();
        while let Ok((page, width, res)) = self.rx.try_recv() {
            self.pending.remove(&page);
            match res {
                Ok(img) => {
                    let tex = ctx.load_texture(format!("{}#{page}", self.path.display()), img, TextureOptions::LINEAR);
                    self.textures.insert(page, (tex, width));
                }
                Err(e) => self.error = Some(e),
            }
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.bg);
        let resp = ui.interact(rect, ui.scope_id().with(("pdf", &self.path)), Sense::click_and_drag());
        if self.pages == 0 {
            let msg = self.error.clone().unwrap_or_else(|| "PDF vacío".into());
            p.text(rect.center(), Align2::CENTER_CENTER, tr(&format!("No se pudo abrir el PDF: {msg}")), ui_font(lk.size), t.red);
            return resp.clicked();
        }
        let sb = 10.0;
        let gap = 14.0;
        let base_w = (rect.width() - sb - 40.0).clamp(120.0, 1000.0);
        let mut page_w = base_w * self.zoom;
        let mut page_h = page_w * self.ratio;
        let view_h = rect.height();
        if let Some(k) = self.scroll_frac.take() {
            self.scroll = (self.scroll + view_h * 0.5) * k - view_h * 0.5;
        }
        if interactive && ui.rect_contains_pointer(rect) {
            let (delta, zd) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            if (zd - 1.0).abs() > 0.001 {
                // Ctrl+rueda: el tamaño, sin perder el sitio.
                let frac = (self.scroll + view_h * 0.5) / (self.pages as f32 * (page_h + gap));
                self.zoom = (self.zoom * zd).clamp(0.25, 5.0);
                page_w = base_w * self.zoom;
                page_h = page_w * self.ratio;
                self.scroll = frac * self.pages as f32 * (page_h + gap) - view_h * 0.5;
            } else {
                self.scroll -= delta.y;
            }
            if resp.dragged() {
                self.scroll -= resp.drag_delta().y;
            }
        }
        if keys {
            let step = page_h + gap;
            ui.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                        if modifiers.ctrl || modifiers.alt {
                            continue;
                        }
                        match key {
                            Key::ArrowDown => self.scroll += 60.0,
                            Key::ArrowUp => self.scroll -= 60.0,
                            Key::PageDown | Key::Space | Key::ArrowRight => self.scroll += step.min(view_h * 0.9),
                            Key::PageUp | Key::ArrowLeft => self.scroll -= step.min(view_h * 0.9),
                            Key::Home => self.scroll = 0.0,
                            Key::End => self.scroll = f32::MAX,
                            _ => {}
                        }
                    }
                }
            });
        }
        let total = self.pages as f32 * (page_h + gap) + gap;
        let max_scroll = (total - view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        let x = if page_w + sb + 20.0 <= rect.width() { rect.left() + (rect.width() - sb - page_w) * 0.5 } else { rect.left() + 10.0 };
        let first = ((self.scroll - gap) / (page_h + gap)).floor().max(0.0) as usize;
        let last = (((self.scroll + view_h) / (page_h + gap)).floor() as usize).min(self.pages - 1);
        self.current = (((self.scroll + view_h * 0.4) / (page_h + gap)).floor() as usize).min(self.pages - 1) + 1;
        let want = ((page_w * ctx.pixels_per_point() / 64.0).ceil() * 64.0).clamp(128.0, 4096.0) as u32;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for i in first..=last {
            let page = i + 1;
            let r = Rect::from_min_size(pos2(x, rect.top() + gap + i as f32 * (page_h + gap) - self.scroll), vec2(page_w, page_h));
            p.rect_filled(r.translate(vec2(0.0, 2.0)).expand(1.0), 2.0, Color32::from_black_alpha(60));
            p.rect_filled(r, 0.0, Color32::WHITE);
            match self.textures.get(&page) {
                Some((tex, width)) => {
                    p.image(tex.id(), r, uv, Color32::WHITE);
                    if *width != want {
                        self.request(page, want, &ctx);
                    }
                }
                None => {
                    p.text(r.center(), Align2::CENTER_CENTER, tr(&format!("Página {page}…")), ui_font(lk.size), Color32::from_gray(120));
                    self.request(page, want, &ctx);
                }
            }
        }
        // Las de al lado, por adelantado; las lejanas se sueltan.
        for page in [last + 2, first.max(1)] {
            if page >= 1 && page <= self.pages && !self.textures.contains_key(&page) {
                self.request(page, want, &ctx);
            }
        }
        let cur = self.current;
        self.textures.retain(|pg, _| pg.abs_diff(cur) <= 8);
        // La barra de desplazamiento.
        if max_scroll > 0.0 {
            let track = Rect::from_min_max(pos2(rect.right() - sb, rect.top()), rect.max);
            let th = (view_h * view_h / total).max(28.0);
            let span = (view_h - th).max(1.0);
            let r = ui.interact(track, ui.scope_id().with(("pdf-sb", &self.path)), Sense::click_and_drag());
            if r.dragged() {
                self.scroll = (self.scroll + r.drag_delta().y * max_scroll / span).clamp(0.0, max_scroll);
            } else if r.clicked() {
                if let Some(pp) = r.interact_pointer_pos() {
                    self.scroll = ((pp.y - track.top() - th * 0.5) / span * max_scroll).clamp(0.0, max_scroll);
                }
            }
            let thumb = Rect::from_min_size(pos2(track.left() + 2.0, track.top() + span * self.scroll / max_scroll), vec2(sb - 4.0, th));
            ui.painter_at(track).rect_filled(thumb, 3.0, if r.hovered() || r.dragged() { t.muted } else { t.border });
        }
        resp.clicked() || resp.drag_started()
    }
}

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
