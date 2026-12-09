//! Lo que se abre para mirar y no para editar: las imágenes (PNG, JPEG, GIF
//! con su animación, WebP, BMP, ICO) y los PDF, cuyas páginas dibuja poppler
//! (`pdftoppm`) según se van viendo. Todo se decodifica en otro hilo.

use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::viewsel::ViewMenu;
use crate::widgets::{ui_font, Look};
use egui::{pos2, vec2, Align2, Color32, ColorImage, Key, PointerButton, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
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

// ---- PDF --------------------------------------------------------------------

/// Una palabra de una página, con su sitio en puntos de la página.
#[derive(Clone, Debug, PartialEq)]
struct Word {
    r: Rect,
    text: String,
}

/// El texto de una página (para elegirlo y copiarlo): su tamaño en puntos y
/// sus palabras, en el orden en que se leen.
#[derive(Clone, Debug, Default)]
struct PageText {
    w: f32,
    h: f32,
    words: Vec<Word>,
}

/// Un sitio del texto de un PDF: la página (desde 1) y la palabra.
type WPos = (usize, usize);

/// Dos palabras seguidas están en la misma línea.
fn same_line(a: &Word, b: &Word) -> bool {
    (a.r.center().y - b.r.center().y).abs() < a.r.height().min(b.r.height()).max(1.0) * 0.6
}

impl PageText {
    /// La palabra de ese punto de la página o, si no hay ninguna, la más
    /// cercana (antes la de la misma línea que la de otra).
    fn nearest(&self, p: Pos2) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for (i, w) in self.words.iter().enumerate() {
            let dx = (w.r.left() - p.x).max(p.x - w.r.right()).max(0.0);
            let dy = (w.r.top() - p.y).max(p.y - w.r.bottom()).max(0.0);
            let d = dx + dy * 4.0;
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, i));
            }
        }
        best.map(|b| b.1)
    }

    /// El texto de las palabras [lo, hi], con sus saltos de línea.
    fn text(&self, lo: usize, hi: usize) -> String {
        let mut out = String::new();
        for k in lo..self.words.len().min(hi.saturating_add(1)) {
            if k > lo {
                out.push(if same_line(&self.words[k - 1], &self.words[k]) { ' ' } else { '\n' });
            }
            out.push_str(&self.words[k].text);
        }
        out
    }
}

/// Lee lo que da `pdftotext -bbox`: cada página con sus palabras y dónde están.
fn parse_bbox(out: &str) -> Vec<PageText> {
    let num = |tag: &str, name: &str| -> f32 { tag.split(&format!("{name}=\"")).nth(1).and_then(|v| v.split('"').next()).and_then(|v| v.parse().ok()).unwrap_or(0.0) };
    let mut pages: Vec<PageText> = Vec::new();
    let mut rest = out;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        if tag.starts_with("page ") {
            pages.push(PageText { w: num(tag, "width"), h: num(tag, "height"), words: vec![] });
        } else if tag.starts_with("word ") {
            let end = rest.find("</word>").unwrap_or(rest.len());
            if let Some(pg) = pages.last_mut() {
                let r = Rect::from_min_max(pos2(num(tag, "xMin"), num(tag, "yMin")), pos2(num(tag, "xMax"), num(tag, "yMax")));
                pg.words.push(Word { r, text: crate::preview::decode_entities(&rest[..end]) });
            }
            rest = &rest[end..];
        }
    }
    pages
}

/// El texto de unas páginas, con poppler. `None`: no se puede (no está
/// `pdftotext`, o no es el de poppler).
fn page_texts(path: &Path, first: usize, last: usize) -> Option<Vec<PageText>> {
    let out = Command::new("pdftotext").args(["-bbox", "-f", &first.to_string(), "-l", &last.to_string()]).arg(path).arg("-").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let pages = parse_bbox(&String::from_utf8_lossy(&out.stdout));
    (!pages.is_empty()).then_some(pages)
}

/// Dónde están las páginas en la pantalla.
struct Geo {
    left: f32,
    top: f32, // el borde de arriba de la primera página
    page_w: f32,
    page_h: f32,
    gap: f32,
}

impl Geo {
    fn page_rect(&self, i: usize) -> Rect {
        Rect::from_min_size(pos2(self.left, self.top + i as f32 * (self.page_h + self.gap)), vec2(self.page_w, self.page_h))
    }
}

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
    /// El texto de las páginas cercanas, que se pide según se van viendo.
    texts: HashMap<usize, PageText>,
    text_pending: HashSet<usize>,
    ttx: Sender<(usize, Option<PageText>)>,
    trx: Receiver<(usize, Option<PageText>)>,
    /// No se puede sacar el texto (falta `pdftotext` de poppler).
    no_text: bool,
    /// Lo elegido con el ratón, por palabras: de dónde a dónde (las dos incluidas).
    sel: Option<(WPos, WPos)>,
    /// Dónde se pulsó: la selección empieza al arrastrar desde ahí.
    press: Option<(WPos, Pos2)>,
    selecting: bool,
    /// Elegir todo en cuanto se dibuje (lo pide el menú).
    pub want_all: bool,
    /// Se ha pulsado con el botón derecho: el menú que toca.
    pub context: Option<ViewMenu>,
}

impl PdfView {
    pub fn open(path: &Path) -> Self {
        let (tx, rx) = channel();
        let (ttx, trx) = channel();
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
            texts: HashMap::new(),
            text_pending: HashSet::new(),
            ttx,
            trx,
            no_text: false,
            sel: None,
            press: None,
            selecting: false,
            want_all: false,
            context: None,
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

    /// Pide el texto de una página (para poder elegirlo), si no se tiene ya.
    fn request_text(&mut self, page: usize, ctx: &egui::Context) {
        if self.no_text || self.texts.contains_key(&page) || self.text_pending.len() >= 2 || !self.text_pending.insert(page) {
            return;
        }
        let (tx, path, ctx) = (self.ttx.clone(), self.path.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((page, page_texts(&path, page, page).and_then(|mut v| v.pop())));
            ctx.request_repaint();
        });
    }

    /// La palabra más cercana a un punto de la pantalla, si la página de ahí tiene texto.
    fn word_at(&self, pos: Pos2, geo: &Geo) -> Option<WPos> {
        let i = (((pos.y - geo.top) / (geo.page_h + geo.gap)).floor().max(0.0) as usize).min(self.pages.saturating_sub(1));
        let pt = self.texts.get(&(i + 1))?;
        let r = geo.page_rect(i);
        let p = pos2((pos.x - r.left()) * pt.w / geo.page_w.max(1.0), (pos.y - r.top()) * pt.h / geo.page_h.max(1.0));
        pt.nearest(p).map(|k| (i + 1, k))
    }

    /// Lo elegido, de menor a mayor.
    fn selection(&self) -> Option<(WPos, WPos)> {
        self.sel.map(|(a, b)| (a.min(b), a.max(b)))
    }

    /// El texto de lo elegido. Las páginas que no se tienen a mano se leen ahora.
    fn selected_text(&mut self) -> Option<String> {
        let (a, b) = self.selection()?;
        let missing: Vec<usize> = (a.0..=b.0).filter(|pg| !self.texts.contains_key(pg)).collect();
        if let (Some(&lo), Some(&hi)) = (missing.first(), missing.last()) {
            for (k, pt) in page_texts(&self.path, lo, hi)?.into_iter().enumerate() {
                self.texts.entry(lo + k).or_insert(pt);
            }
        }
        let mut parts = Vec::new();
        for pg in a.0..=b.0 {
            let Some(pt) = self.texts.get(&pg) else { continue };
            let lo = if pg == a.0 { a.1 } else { 0 };
            let hi = if pg == b.0 { b.1 } else { usize::MAX };
            let text = pt.text(lo, hi);
            if !text.is_empty() {
                parts.push(text);
            }
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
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
        while let Ok((page, res)) = self.trx.try_recv() {
            self.text_pending.remove(&page);
            match res {
                Some(pt) => {
                    self.texts.insert(page, pt);
                }
                None => self.no_text = true,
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
            // Arrastrar mueve la página, salvo que se esté eligiendo texto
            // (con el botón del medio, siempre).
            if resp.dragged_by(PointerButton::Middle) || (resp.dragged_by(PointerButton::Primary) && !self.selecting) {
                self.scroll -= resp.drag_delta().y;
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        // Elegir texto con el ratón: arrastrar, doble clic (la palabra),
        // triple (la línea) y Mayús+clic (hasta ahí).
        let x = if page_w + sb + 20.0 <= rect.width() { rect.left() + (rect.width() - sb - page_w) * 0.5 } else { rect.left() + 10.0 };
        let geo = Geo { left: x, top: rect.top() + gap - self.scroll, page_w, page_h, gap };
        let (pressed, down, shift, mouse) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift, i.pointer.latest_pos()));
        let mut started = false;
        if let Some(m) = mouse.filter(|_| interactive) {
            if pressed && resp.contains_pointer() && m.x < rect.right() - sb {
                started = true;
                match self.word_at(m, &geo) {
                    Some(at) => {
                        self.selecting = true;
                        match self.sel.as_mut().filter(|_| shift) {
                            Some(sel) => sel.1 = at,
                            None => {
                                self.sel = None;
                                self.press = Some((at, m));
                            }
                        }
                    }
                    None => {
                        self.selecting = false;
                        self.sel = None;
                        self.press = None;
                    }
                }
            } else if self.selecting && down {
                if let Some((anchor, from)) = self.press {
                    if self.sel.is_none() && (m - from).length() > 3.0 {
                        self.sel = Some((anchor, anchor));
                    }
                }
                if let (Some(at), Some(sel)) = (self.word_at(m, &geo), self.sel.as_mut()) {
                    sel.1 = at;
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                // Arrastrar fuera de la vista la desplaza.
                if m.y < rect.top() {
                    self.scroll -= ((rect.top() - m.y) * 0.3).clamp(4.0, 40.0);
                } else if m.y > rect.bottom() {
                    self.scroll += ((m.y - rect.bottom()) * 0.3).clamp(4.0, 40.0);
                }
                ui.ctx().request_repaint();
            } else if !down && resp.hovered() && m.x < rect.right() - sb && self.word_at(m, &geo).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if resp.double_clicked() || resp.triple_clicked() {
                if let Some((pg, k)) = self.word_at(m, &geo) {
                    let (mut a, mut b) = (k, k);
                    if let Some(pt) = self.texts.get(&pg).filter(|_| resp.triple_clicked()) {
                        while a > 0 && same_line(&pt.words[a - 1], &pt.words[a]) {
                            a -= 1;
                        }
                        while b + 1 < pt.words.len() && same_line(&pt.words[b], &pt.words[b + 1]) {
                            b += 1;
                        }
                    }
                    self.sel = Some(((pg, a), (pg, b)));
                }
            }
        }
        if !down {
            self.selecting = false;
        }
        let mut want_copy = false;
        if keys {
            let step = page_h + gap;
            ui.input(|i| {
                for ev in &i.events {
                    // Ctrl+C y Ctrl+A: copiar lo elegido y elegirlo todo.
                    if matches!(ev, egui::Event::Copy | egui::Event::Cut) {
                        want_copy = true;
                    }
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                        if *key == Key::A && modifiers.command && !modifiers.shift && !modifiers.alt {
                            self.want_all = true;
                        }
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
        if std::mem::take(&mut self.want_all) {
            self.sel = Some(((1, 0), (self.pages, usize::MAX)));
        }
        if want_copy {
            if let Some(text) = self.selected_text() {
                ctx.copy_text(text);
            }
        }
        if interactive && resp.secondary_clicked() {
            started = true;
            let at = resp.interact_pointer_pos().or(mouse).unwrap_or(rect.center());
            self.context = Some(ViewMenu { at, copy: self.selected_text(), ..Default::default() });
        }
        let total = self.pages as f32 * (page_h + gap) + gap;
        let max_scroll = (total - view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        let sel = self.selection();
        let sel_col = alpha(t.accent, 0.35);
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
            // Lo elegido de esta página, palabra a palabra (y los huecos entre ellas).
            self.request_text(page, &ctx);
            if let (Some((a, b)), Some(pt)) = (sel.filter(|(a, b)| page >= a.0 && page <= b.0), self.texts.get(&page)) {
                let (sx, sy) = (page_w / pt.w.max(1.0), page_h / pt.h.max(1.0));
                let lo = if page == a.0 { a.1 } else { 0 };
                let hi = if page == b.0 { b.1 } else { usize::MAX };
                for k in lo..pt.words.len().min(hi.saturating_add(1)) {
                    let w = &pt.words[k];
                    let mut right = w.r.right();
                    if let Some(next) = pt.words.get(k + 1).filter(|n| k < hi && same_line(w, n) && n.r.left() > right) {
                        right = next.r.left();
                    }
                    let wr = Rect::from_min_max(pos2(r.left() + w.r.left() * sx, r.top() + w.r.top() * sy), pos2(r.left() + right * sx, r.top() + w.r.bottom() * sy));
                    p.rect_filled(wr.expand2(vec2(0.0, 1.0)), 0.0, sel_col);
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
        self.texts.retain(|pg, _| pg.abs_diff(cur) <= 8);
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
        resp.clicked() || resp.drag_started() || started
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_select_with_the_mouse() {
        use egui::{Event, Modifiers};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        // Una página con su texto ya leído (sin poppler): dos palabras en una línea y otra debajo.
        let mut v = PdfView::open(Path::new("no-existe.pdf"));
        v.pages = 1;
        let word = |x0: f32, y0: f32, x1: f32, y1: f32, text: &str| Word { r: Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), text: text.into() };
        v.texts.insert(1, PageText { w: 595.0, h: 842.0, words: vec![word(56.8, 57.2, 90.1, 70.4, "Hola"), word(94.0, 57.2, 150.0, 70.4, "T&C"), word(56.8, 75.0, 99.0, 88.2, "adiós")] });
        let mut t = 0.0;
        let mut step = |v: &mut PdfView, dt: f64, events: Vec<Event>| {
            t += dt;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
            out.platform_output.commands.into_iter().find_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s),
                _ => None,
            })
        };
        let button = |pos: Pos2, button: PointerButton, pressed: bool| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let ctrl_a = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers { ctrl: true, command: true, ..Default::default() } };
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]), None);
        // Ctrl+A y Ctrl+C: todo el texto, con sus líneas.
        step(&mut v, 0.2, vec![ctrl_a]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("Hola T&C
adiós"));
        // Un clic lo suelta; arrastrar de una palabra a la de al lado elige las dos.
        // (La página, de 750 de ancho, empieza en (20, 14): 1,26 por punto.)
        let (hola, tc, adios) = (pos2(100.0, 95.0), pos2(180.0, 95.0), pos2(100.0, 116.0));
        step(&mut v, 0.2, vec![Event::PointerMoved(hola)]);
        step(&mut v, 0.2, vec![button(hola, PointerButton::Primary, true)]);
        step(&mut v, 0.2, vec![button(hola, PointerButton::Primary, false)]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]), None);
        step(&mut v, 1.0, vec![button(hola, PointerButton::Primary, true)]);
        step(&mut v, 0.2, vec![Event::PointerMoved(tc)]);
        step(&mut v, 0.2, vec![button(tc, PointerButton::Primary, false)]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("Hola T&C"));
        assert_eq!(v.scroll, 0.0, "elegir texto no mueve la página");
        // El botón derecho: el menú, con lo elegido para copiar.
        step(&mut v, 0.2, vec![button(tc, PointerButton::Secondary, true)]);
        step(&mut v, 0.2, vec![button(tc, PointerButton::Secondary, false)]);
        assert_eq!(v.context.take().and_then(|m| m.copy).as_deref(), Some("Hola T&C"));
        // Doble clic: la palabra.
        step(&mut v, 1.0, vec![Event::PointerMoved(adios)]);
        for pressed in [true, false, true, false] {
            step(&mut v, 0.05, vec![button(adios, PointerButton::Primary, pressed)]);
        }
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("adiós"));
    }

    #[test]
    fn pdf_words() {
        // Lo que da `pdftotext -bbox`.
        let out = "<html><body><doc>\n  <page width=\"595.000000\" height=\"842.000000\">\n    <word xMin=\"56.8\" yMin=\"57.2\" xMax=\"90.1\" yMax=\"70.4\">Hola</word>\n    <word xMin=\"94.0\" yMin=\"57.2\" xMax=\"150.0\" yMax=\"70.4\">T&amp;C</word>\n    <word xMin=\"56.8\" yMin=\"75.0\" xMax=\"99.0\" yMax=\"88.2\">adiós</word>\n  </page>\n  <page width=\"595\" height=\"842\">\n  </page>\n</doc></body></html>";
        let pages = parse_bbox(out);
        assert_eq!(pages.len(), 2);
        let pt = &pages[0];
        assert_eq!((pt.w, pt.h, pt.words.len()), (595.0, 842.0, 3));
        assert_eq!(pt.words[1].text, "T&C");
        assert_eq!(pt.text(0, usize::MAX), "Hola T&C\nadiós");
        assert_eq!(pt.text(1, 1), "T&C");
        // Sobre una palabra, esa; en el margen, la de su línea.
        assert_eq!(pt.nearest(pos2(100.0, 60.0)), Some(1));
        assert_eq!(pt.nearest(pos2(20.0, 80.0)), Some(2));
        assert!(pages[1].words.is_empty() && pages[1].nearest(pos2(0.0, 0.0)).is_none());
    }
}
