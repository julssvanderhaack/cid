//! Reconocer el texto de un escaneo (es un submódulo de `pdfview.rs`): con
//! tesseract, limpiando antes la imagen si se pide (ponerla derecha,
//! enderezarla, quitarle el ruido, pasarla a blanco y negro: `ocrprep.rs`),
//! y, si se quiere, revisándolo antes de aceptarlo: cada palabra con un
//! color según lo seguro que está tesseract, las dudosas a una tecla, las
//! correcciones, un diccionario propio y volver a leer una zona o la
//! página. Al aceptar, el texto va al PDF como capa invisible (se puede
//! buscar, elegir y copiar).

use super::*;
use crate::ocrprep::Prep;
use edit::Progress;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Una palabra leída: dónde (en puntos de la página tal como se ve), qué y
/// lo seguro que está tesseract (de 0 a 100).
#[derive(Clone, Debug, PartialEq)]
pub struct OcrWord {
    pub r: [f64; 4],
    pub text: String,
    pub conf: f32,
    /// La ha corregido (o dado por buena) quien revisa.
    pub fixed: bool,
}

/// Qué reconocer y cómo.
#[derive(Clone, Debug)]
pub struct OcrOpts {
    /// Las páginas (vacío: las que no tienen texto).
    pub pages: Vec<usize>,
    pub prep: Prep,
    /// Revisarlo antes de ponerlo en el PDF.
    pub review: bool,
}

type Pages = Vec<(usize, Vec<OcrWord>)>;

/// La revisión en curso.
pub struct Review {
    pub pages: Pages,
    /// La palabra elegida (posición en `pages` y en sus palabras).
    sel: Option<(usize, usize)>,
    edit: String,
    edit_new: bool,
    /// Marcando una zona para volver a leerla.
    zone: bool,
    drag: Option<(usize, Pos2, Pos2)>,
    rx: Option<Receiver<Result<(usize, Option<[f64; 4]>, Vec<OcrWord>), String>>>,
    dict: HashSet<String>,
    prep: Prep,
}

/// Lo que se está reconociendo en otro hilo, para revisarlo luego.
pub struct OcrJob {
    rx: Receiver<Result<Pages, String>>,
    progress: Arc<Progress>,
    prep: Prep,
}

/// Lo bastante seguro para no preguntar.
const SURE: f32 = 80.0;

fn dict_path() -> Option<PathBuf> {
    crate::sys::config_base().map(|b| b.join("cid").join("ocr-diccionario.txt"))
}

/// Las palabras del diccionario propio (en minúsculas y sin tildes).
pub fn load_dict() -> HashSet<String> {
    dict_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(|l| fold(l.trim())).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

fn add_to_dict(word: &str) {
    let Some(p) = dict_path() else { return };
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")));
    let mut t = std::fs::read_to_string(&p).unwrap_or_default();
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    t.push_str(word.trim());
    t.push('\n');
    let _ = crate::fsutil::write_atomic(&p, t.as_bytes());
}

/// Lo que se limpia de una palabra para mirarla en el diccionario.
fn key(w: &str) -> String {
    fold(w.trim_matches(|c: char| !c.is_alphanumeric()))
}

impl Review {
    fn doubtful(&self, w: &OcrWord) -> bool {
        !w.fixed && w.conf < SURE && !self.dict.contains(&key(&w.text)) && w.text.chars().any(char::is_alphanumeric)
    }

    /// La siguiente palabra dudosa desde la elegida (o desde el principio).
    fn next_doubtful(&self, back: bool) -> Option<(usize, usize)> {
        let all: Vec<(usize, usize)> = self.pages.iter().enumerate().flat_map(|(pi, (_, ws))| (0..ws.len()).map(move |wi| (pi, wi))).collect();
        if all.is_empty() {
            return None;
        }
        let at = self.sel.and_then(|s| all.iter().position(|x| *x == s));
        let n = all.len();
        (1..=n).map(|k| if back { (at.unwrap_or(0) + n * 2 - k) % n } else { (at.map(|a| a + k).unwrap_or(k - 1)) % n }).map(|i| all[i]).find(|(pi, wi)| self.doubtful(&self.pages[*pi].1[*wi]))
    }

    fn counts(&self) -> (usize, usize) {
        let words = self.pages.iter().map(|p| p.1.len()).sum();
        let doubt = self.pages.iter().flat_map(|p| p.1.iter()).filter(|w| self.doubtful(w)).count();
        (words, doubt)
    }
}

/// Los idiomas de tesseract que hay (los que se usan: español e inglés si están).
pub fn ocr_langs() -> Option<String> {
    let out = std::process::Command::new("tesseract").arg("--list-langs").output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let have: Vec<&str> = s.lines().map(str::trim).collect();
    let mut pick: Vec<&str> = ["spa", "eng", "cat", "glg", "eus", "fra", "por", "deu", "ita"].into_iter().filter(|l| have.contains(l)).take(3).collect();
    if pick.is_empty() {
        pick = have.iter().copied().filter(|l| l.len() == 3 && *l != "osd").take(1).collect();
    }
    (!pick.is_empty()).then(|| pick.join("+"))
}

/// Pasa una imagen por tesseract: cada palabra con su caja (en píxeles) y su confianza.
fn tesseract(img: &image::GrayImage, langs: &str, work: &Path, tag: &str) -> Result<Vec<([f64; 4], String, f32)>, String> {
    let _ = std::fs::create_dir_all(work);
    let png = work.join(format!("ocr-{tag}.png"));
    img.save(&png).map_err(|e| e.to_string())?;
    let out = std::process::Command::new("tesseract").arg(&png).arg("stdout").args(["-l", langs, "tsv"]).output().map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&png);
    let out = out?;
    let mut list = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() < 12 || c[0] != "5" {
            continue;
        }
        let text = c[11].trim();
        let conf: f32 = c[10].parse().unwrap_or(-1.0);
        // Lo que no tiene ni una letra ni un número y casi seguro es una mota, fuera.
        if text.is_empty() || conf < 0.0 || (conf < 50.0 && !text.chars().any(char::is_alphanumeric)) {
            continue;
        }
        let n = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
        list.push(([n(6), n(7), n(6) + n(8), n(7) + n(9)], text.to_string(), conf));
    }
    Ok(list)
}

/// El ancho de una página tal como se ve (en puntos).
fn page_width(src: &Path, page: usize) -> f32 {
    crate::pdf::page_transforms(src).ok().and_then(|g| g.get(page - 1).map(|x| x.0)).unwrap_or(595.0)
}

/// Lee una página entera (limpiándola antes si se pide).
pub fn ocr_page(src: &Path, page: usize, prep: Prep, langs: &str, work: &Path) -> Result<Vec<OcrWord>, String> {
    let pw = page_width(src, page);
    let px = ((pw / 72.0) * 300.0).clamp(600.0, 4000.0) as u32;
    let img = crate::pdf::render_page(src, page, px)?;
    let [w, h] = img.resolution().map(|x| x as u32);
    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    let gray = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba).ok_or("imagen rota")?).to_luma8();
    let k = pw as f64 / w as f64;
    let read = |prep: Prep| -> Result<_, String> {
        let ready = crate::ocrprep::prepare(&gray, prep, &|g| if prep.rotate { crate::ocrprep::tesseract_osd(g) } else { None });
        Ok((tesseract(&ready.img, langs, work, &page.to_string())?, ready.back))
    };
    let (mut words, mut back) = read(prep)?;
    // Nada: suele ser un escaneo con mucho ruido; otra vez, quitándoselo.
    if words.is_empty() && !prep.denoise {
        (words, back) = read(Prep { denoise: true, ..prep })?;
    }
    Ok(words
        .into_iter()
        .map(|(b, text, conf)| {
            let o = crate::ocrprep::map_box(&back, b);
            OcrWord { r: [o[0] * k, o[1] * k, o[2] * k, o[3] * k], text, conf, fixed: false }
        })
        .collect())
}

/// Vuelve a leer una zona de una página (en puntos), con más detalle.
pub fn ocr_zone(src: &Path, page: usize, zone: [f64; 4], prep: Prep, langs: &str, work: &Path) -> Result<Vec<OcrWord>, String> {
    let (pw, ph) = crate::pdf::page_transforms(src).ok().and_then(|g| g.get(page - 1).map(|x| (x.0 as f64, x.1 as f64))).unwrap_or((595.0, 842.0));
    // Como la página entera (aumentar más un escaneo solo aumenta sus motas).
    let full_w = ((pw / 72.0) * 300.0).clamp(600.0, 4000.0);
    let uv = [(zone[0] / pw) as f32, (zone[1] / ph) as f32, (zone[2] / pw) as f32, (zone[3] / ph) as f32];
    let img = crate::pdf::render_view(src, page, full_w as u32, 0, Some(uv))?;
    let [w, h] = img.resolution().map(|x| x as u32);
    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    let cut = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba).ok_or("imagen rota")?).to_luma8();
    // Con un margen blanco alrededor: tesseract lee mal lo que toca el borde.
    const PAD: u32 = 24;
    let mut gray = image::GrayImage::from_pixel(w + PAD * 2, h + PAD * 2, image::Luma([255]));
    image::imageops::replace(&mut gray, &cut, PAD as i64, PAD as i64);
    // Un trozo no se pone derecho (tesseract necesita la página para saberlo), pero sí se endereza.
    // Y siempre se le quitan las motas: si se vuelve a leer, es que se leyó mal.
    let ready = crate::ocrprep::prepare(&gray, Prep { rotate: false, denoise: true, ..prep }, &|_| None);
    let k = pw / full_w;
    let (ox, oy) = ((uv[0] as f64 * full_w).floor() - PAD as f64, (uv[1] as f64 * full_w * ph / pw).floor() - PAD as f64);
    let words = tesseract(&ready.img, langs, work, &format!("{page}-zona"))?;
    Ok(words
        .into_iter()
        .map(|(b, text, conf)| {
            let b = crate::ocrprep::map_box(&ready.back, b);
            OcrWord { r: [(b[0] + ox) * k, (b[1] + oy) * k, (b[2] + ox) * k, (b[3] + oy) * k], text, conf, fixed: false }
        })
        .collect())
}

/// Las páginas que reconocer: las dichas o, si no, las que no tienen texto.
fn which_pages(src: &Path, asked: &[usize], n: usize) -> Vec<usize> {
    if !asked.is_empty() {
        return asked.iter().copied().filter(|p| *p >= 1 && *p <= n).collect();
    }
    (1..=n).filter(|p| crate::pdf::page_words(src, *p).is_none_or(|(_, _, w)| w.is_empty())).collect()
}

fn layer(words: &[OcrWord], all: bool) -> Vec<([f64; 4], String)> {
    words.iter().filter(|w| all || w.conf >= 20.0).map(|w| (w.r, w.text.clone())).collect()
}

impl PdfView {
    /// Reconoce el texto: directamente al PDF o, si se pide, para revisarlo antes.
    pub fn ocr(&mut self, opts: OcrOpts) -> Result<(), String> {
        let langs = ocr_langs().ok_or_else(|| tr("Para reconocer texto hace falta tesseract (en Arch: sudo pacman -S tesseract tesseract-data-spa)").into_owned())?;
        // Las cajas son las de la página derecha.
        if self.view_rot != 0 {
            self.turn_view(4 - self.view_rot as i32);
        }
        let work = self.work.clone();
        let OcrOpts { pages, prep, review } = opts;
        if !review {
            self.queue_op("Reconociendo el texto…", move |src, doc, pr| {
                let todo = which_pages(src, &pages, crate::pdfops::pages(doc).len());
                if todo.is_empty() {
                    return Err(tr("Todas las páginas tienen ya texto (para reconocerlas igual, elige «todas las páginas»)").into_owned());
                }
                pr.total.store(todo.len(), Ordering::Relaxed);
                let mut total = 0;
                for (k, &page) in todo.iter().enumerate() {
                    pr.done.store(k, Ordering::Relaxed);
                    let words = ocr_page(src, page, prep, &langs, &work)?;
                    total += words.len();
                    crate::pdfops::add_text_layer(doc, page, &layer(&words, false))?;
                }
                pr.done.store(todo.len(), Ordering::Relaxed);
                Ok(if todo.len() == 1 { tr(&format!("Texto reconocido: {total} palabras")).into_owned() } else { tr(&format!("Texto reconocido: {total} palabras en {} páginas", todo.len())).into_owned() })
            });
            return Ok(());
        }
        // Para revisar: se lee en otro hilo (lo de ahora, con lo puesto sin guardar dentro).
        self.bake()?;
        let src = self.path.clone();
        let n = self.pages;
        let (tx, rx) = channel();
        let progress = Arc::new(Progress::default());
        let pr = progress.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Pages, String> {
                let todo = which_pages(&src, &pages, n);
                if todo.is_empty() {
                    return Err(tr("Todas las páginas tienen ya texto (para reconocerlas igual, elige «todas las páginas»)").into_owned());
                }
                pr.total.store(todo.len(), Ordering::Relaxed);
                let mut out = Vec::new();
                for (k, &page) in todo.iter().enumerate() {
                    pr.done.store(k, Ordering::Relaxed);
                    out.push((page, ocr_page(&src, page, prep, &langs, &work)?));
                }
                Ok(out)
            }))
            .unwrap_or_else(|_| Err(tr("No se pudo reconocer el texto").into_owned()));
            let _ = tx.send(r);
        });
        self.ocr_job = Some(OcrJob { rx, progress, prep });
        Ok(())
    }

    /// Lo que va pasando: el reconocimiento que acaba y las zonas releídas.
    pub(super) fn tick_ocr(&mut self, ctx: &egui::Context) {
        if let Some(j) = &self.ocr_job {
            match j.rx.try_recv() {
                Ok(Ok(pages)) => {
                    let prep = j.prep;
                    self.ocr_job = None;
                    let mut r = Review { pages, sel: None, edit: String::new(), edit_new: false, zone: false, drag: None, rx: None, dict: load_dict(), prep };
                    r.sel = r.next_doubtful(false);
                    if let Some((pi, _)) = r.sel {
                        self.go = Some((r.pages[pi].0, None));
                    } else if let Some((p, _)) = r.pages.first() {
                        self.go = Some((*p, None));
                    }
                    if let Some((pi, wi)) = r.sel {
                        r.edit = r.pages[pi].1[wi].text.clone();
                        r.edit_new = true;
                    }
                    self.mode = Mode::Select;
                    self.review = Some(r);
                }
                Ok(Err(e)) => {
                    self.ocr_job = None;
                    self.notice = Some((e, true));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
                Err(_) => self.ocr_job = None,
            }
        }
        if let Some(r) = self.review.as_mut() {
            if let Some(Ok(res)) = r.rx.as_ref().map(|rx| rx.try_recv()) {
                r.rx = None;
                match res {
                    Ok((page, zone, words)) => {
                        if let Some((_, list)) = r.pages.iter_mut().find(|(p, _)| *p == page) {
                            match zone {
                                // Lo de esa zona se cambia por lo nuevo.
                                Some(z) => {
                                    list.retain(|w| {
                                        let (cx, cy) = ((w.r[0] + w.r[2]) * 0.5, (w.r[1] + w.r[3]) * 0.5);
                                        !(cx >= z[0] && cx <= z[2] && cy >= z[1] && cy <= z[3])
                                    });
                                    list.extend(words);
                                    list.sort_by(|a, b| (a.r[1] / 4.0).floor().total_cmp(&(b.r[1] / 4.0).floor()).then(a.r[0].total_cmp(&b.r[0])));
                                }
                                None => *list = words,
                            }
                        }
                        r.sel = None;
                    }
                    Err(e) => self.notice = Some((e, true)),
                }
            } else if r.rx.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
    }

    /// Lo que se dice abajo mientras se reconoce para revisar.
    pub fn ocr_busy(&self) -> Option<String> {
        let j = self.ocr_job.as_ref()?;
        let (d, t) = (j.progress.done.load(Ordering::Relaxed), j.progress.total.load(Ordering::Relaxed));
        Some(if t > 1 { format!("{} {d}/{t}", tr("Reconociendo el texto…")) } else { tr("Reconociendo el texto…").into_owned() })
    }

    /// Acepta lo revisado: va al PDF como capa de texto (un cambio que se puede deshacer).
    pub fn accept_review(&mut self) {
        let Some(r) = self.review.take() else { return };
        let pages = r.pages;
        let total: usize = pages.iter().map(|p| p.1.len()).sum();
        self.queue_op("Poniendo el texto reconocido…", move |_, doc, _| {
            for (page, words) in &pages {
                crate::pdfops::add_text_layer(doc, *page, &layer(words, true))?;
            }
            Ok(tr(&format!("Texto reconocido: {total} palabras")).into_owned())
        });
    }

    /// Elige una palabra para corregirla (y la enseña).
    fn review_pick(&mut self, at: Option<(usize, usize)>) {
        let Some(r) = self.review.as_mut() else { return };
        r.sel = at;
        if let Some((pi, wi)) = at {
            let (page, w) = (r.pages[pi].0, &r.pages[pi].1[wi]);
            r.edit = w.text.clone();
            r.edit_new = true;
            self.go = Some((page, Some(w.r[1] as f32)));
            self.reveal_only = true;
        }
    }

    /// La palabra elegida pasa a decir `text` (y queda por buena).
    fn review_fix(&mut self) {
        let Some(r) = self.review.as_mut() else { return };
        let Some((pi, wi)) = r.sel else { return };
        let text = r.edit.trim().to_string();
        let w = &mut r.pages[pi].1[wi];
        if text.is_empty() {
            r.pages[pi].1.remove(wi);
            r.sel = None;
        } else {
            w.text = text;
            w.fixed = true;
        }
        let next = r.next_doubtful(false);
        self.review_pick(next);
    }

    /// Sobre las páginas: las palabras leídas, de colores; la que se corrige,
    /// con su caja; y abajo, la barra de revisar.
    pub(super) fn ocr_overlay(&mut self, ui: &mut Ui, geo: &Geo, first: usize, last: usize, rect: Rect, lk: &Look) {
        if let Some(msg) = self.ocr_busy() {
            let h = lk.size * 2.4;
            let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - h * 2.2), vec2(text_w(ui.painter(), &msg, ui_font(lk.size)) + 30.0, h));
            ui.painter().rect_filled(r, lk.radius + 2.0, lk.t.raised);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, msg, ui_font(lk.size), lk.t.fg);
        }
        if self.review.is_none() {
            return;
        }
        let t = lk.t.clone();
        let ctx = ui.ctx().clone();
        let p = ui.painter_at(rect);
        // Encima de todo: lo que no sea una palabra no elige texto ni nada.
        let back = ui.interact(rect, Id::unique(("pdf-ocr-back", &self.file)), Sense::click_and_drag());
        let mut pick = None;
        let mut sel_screen = None;
        let zone_mode = self.review.as_ref().is_some_and(|r| r.zone);
        for i in first..=last {
            let page = i + 1;
            let pr = geo.page_rect(i);
            let (w, h) = self.page_size(page);
            let (sx, sy) = (pr.width() / w.max(1.0), pr.height() / h.max(1.0));
            let Some(r) = self.review.as_ref() else { break };
            let Some(pi) = r.pages.iter().position(|(pg, _)| *pg == page) else { continue };
            for (wi, word) in r.pages[pi].1.iter().enumerate() {
                let sr = Rect::from_min_max(pos2(pr.left() + word.r[0] as f32 * sx, pr.top() + word.r[1] as f32 * sy), pos2(pr.left() + word.r[2] as f32 * sx, pr.top() + word.r[3] as f32 * sy));
                if !ui.is_rect_visible(sr) {
                    continue;
                }
                let sure = !r.doubtful(word);
                let col = if word.fixed || r.dict.contains(&key(&word.text)) {
                    t.green
                } else if word.conf >= SURE {
                    mix(t.green, t.warn, 0.35)
                } else if word.conf >= 55.0 {
                    t.warn
                } else {
                    t.red
                };
                p.rect_filled(sr.expand(1.0), 2.0, alpha(col, if sure { 0.16 } else { 0.32 }));
                if r.sel == Some((pi, wi)) {
                    p.rect_stroke(sr.expand(2.0), 2.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
                    sel_screen = Some(sr);
                }
                if !zone_mode {
                    let resp = ui.interact(sr, Id::unique(("pdf-ocr-w", &self.file, page, wi)), Sense::click());
                    if resp.clicked() {
                        pick = Some((pi, wi));
                    }
                    resp.on_hover_text(format!("{} · {:.0} %", word.text, word.conf));
                }
            }
        }
        if let Some(at) = pick {
            self.review_pick(Some(at));
        }
        // Marcar una zona para volver a leerla.
        if zone_mode {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            if back.drag_started() {
                if let Some(m) = back.interact_pointer_pos() {
                    let i = self.page_at(m, geo);
                    if let Some(r) = self.review.as_mut() {
                        r.drag = Some((i + 1, m, m));
                    }
                }
            }
            if let (Some(m), Some(r)) = (back.interact_pointer_pos(), self.review.as_mut()) {
                if let Some(d) = r.drag.as_mut() {
                    d.2 = m;
                }
            }
            if let Some((page, a, b)) = self.review.as_ref().and_then(|r| r.drag) {
                let z = Rect::from_two_pos(a, b);
                p.rect_filled(z, 0.0, alpha(t.accent, 0.12));
                p.rect_stroke(z, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
                if back.drag_stopped() {
                    let pr = geo.page_rect(page - 1);
                    let (w, h) = self.page_size(page);
                    let to = |q: Pos2| (((q.x - pr.left()) / pr.width() * w).clamp(0.0, w) as f64, ((q.y - pr.top()) / pr.height() * h).clamp(0.0, h) as f64);
                    let (a, b) = (to(z.min), to(z.max));
                    self.reocr(page, Some([a.0, a.1, b.0, b.1]));
                    if let Some(r) = self.review.as_mut() {
                        r.drag = None;
                        r.zone = false;
                    }
                }
            }
        } else if back.clicked() {
            if let Some(r) = self.review.as_mut() {
                r.sel = None;
            }
        }
        // La caja de corregir, debajo de la palabra elegida.
        let mut commit = false;
        let mut cancel = false;
        if let (Some(sr), Some(r)) = (sel_screen, self.review.as_mut()) {
            let er = Rect::from_min_size(pos2(sr.left(), sr.bottom() + 6.0), vec2((sr.width() + 120.0).max(180.0), lk.size * 2.0));
            let id = Id::unique(("pdf-ocr-edit", &self.file));
            let resp = ui.put(er, egui::TextEdit::singleline(&mut r.edit).id(id).font(ui_font(lk.size)).hint_text(tr("Lo que dice (vacío: quitarla)")));
            if std::mem::take(&mut r.edit_new) {
                resp.request_focus();
            }
            if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    commit = true;
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    cancel = true;
                }
            }
        }
        if commit {
            self.review_fix();
        }
        if cancel {
            if let Some(r) = self.review.as_mut() {
                r.sel = None;
            }
        }
        // Tab (o F8): a la siguiente dudosa; Mayús: a la anterior.
        let (tab, shift) = ui.input(|i| (i.key_pressed(Key::Tab) || i.key_pressed(Key::F8), i.modifiers.shift));
        if tab {
            let next = self.review.as_ref().and_then(|r| r.next_doubtful(shift));
            self.review_pick(next);
        }
        self.review_bar(ui, rect, lk);
    }

    /// Vuelve a leer una zona (o la página entera) en otro hilo.
    fn reocr(&mut self, page: usize, zone: Option<[f64; 4]>) {
        let Some(langs) = ocr_langs() else { return };
        let Some(r) = self.review.as_mut() else { return };
        let (src, work, prep) = (self.path.clone(), self.work.clone(), r.prep);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(|| match zone {
                Some(z) => ocr_zone(&src, page, z, prep, &langs, &work),
                None => ocr_page(&src, page, prep, &langs, &work),
            })
            .unwrap_or_else(|_| Err(tr("No se pudo reconocer el texto").into_owned()));
            let _ = tx.send(res.map(|w| (page, zone, w)));
        });
        r.rx = Some(rx);
    }

    /// La barra de abajo al revisar: cuántas hay, y lo que se puede hacer.
    fn review_bar(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let Some(r) = self.review.as_ref() else { return };
        let t = &lk.t;
        let (words, doubt) = r.counts();
        let text = if r.rx.is_some() {
            tr("Volviendo a leer…").into_owned()
        } else if r.zone {
            tr("Arrastra un recuadro sobre la zona que volver a leer").into_owned()
        } else {
            tr(&format!("OCR: {words} palabras, {doubt} dudosas · Tab: la siguiente")).into_owned()
        };
        let sel_word = r.sel.map(|(pi, wi)| r.pages[pi].1[wi].text.clone());
        let page = r.sel.map(|(pi, _)| r.pages[pi].0).unwrap_or(self.current);
        let buttons: Vec<(&str, u8)> = [("Siguiente dudosa", 1), ("Al diccionario", 2), ("Releer una zona", 3), ("Releer la página", 4), ("Descartar", 5), ("Aceptar", 6)].into();
        let font = ui_font(lk.size);
        let bw: Vec<f32> = buttons.iter().map(|(l, _)| text_w(ui.painter(), &tr(l), font.clone()) + 22.0).collect();
        // De ancho fijo (lo que más ocupa el texto), para que los botones no se muevan.
        let longest = text_w(ui.painter(), &tr("Arrastra un recuadro sobre la zona que volver a leer"), font.clone()).max(text_w(ui.painter(), &text, font.clone()));
        let w = (longest + bw.iter().sum::<f32>() + 30.0 + bw.len() as f32 * 6.0).min(rect.width() - 16.0);
        let h = lk.size * 2.4;
        let br = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - h), vec2(w, h));
        let p = ui.painter();
        p.rect_filled(br.translate(vec2(0.0, 2.0)), lk.radius + 2.0, Color32::from_black_alpha(60));
        p.rect_filled(br, lk.radius + 2.0, t.raised);
        ui.interact(br, Id::unique(("pdf-ocr-bar", &self.file)), Sense::click());
        p.text(pos2(br.left() + 14.0, br.center().y), Align2::LEFT_CENTER, &text, font, t.fg);
        let mut x = br.right() - 8.0;
        let mut hit = None;
        for ((label, code), w) in buttons.iter().zip(bw).rev() {
            let b = Rect::from_min_size(pos2(x - w, br.top() + 5.0), vec2(w, h - 10.0));
            x -= w + 6.0;
            if crate::widgets::outline_button(ui, b, Id::unique(("pdf-ocr-b", &self.file, *code)), label, lk, *code == 6).clicked() {
                hit = Some(*code);
            }
        }
        match hit {
            Some(1) => {
                let next = self.review.as_ref().and_then(|r| r.next_doubtful(false));
                self.review_pick(next);
            }
            Some(2) if sel_word.is_none() => self.notice = Some((tr("Elige antes una palabra (pulsándola)").into_owned(), false)),
            Some(2) => {
                if let Some(word) = sel_word {
                    let k = key(&word);
                    if !k.is_empty() {
                        add_to_dict(&word.trim_matches(|c: char| !c.is_alphanumeric()).to_string());
                        if let Some(r) = self.review.as_mut() {
                            r.dict.insert(k);
                        }
                    }
                    let next = self.review.as_ref().and_then(|r| r.next_doubtful(false));
                    self.review_pick(next);
                }
            }
            Some(3) => {
                if let Some(r) = self.review.as_mut() {
                    r.zone = !r.zone;
                    r.sel = None;
                }
            }
            Some(4) => self.reocr(page, None),
            Some(5) => self.review = None,
            Some(6) => self.accept_review(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, conf: f32) -> OcrWord {
        OcrWord { r: [0.0, 0.0, 10.0, 10.0], text: text.into(), conf, fixed: false }
    }

    #[test]
    fn dudosas_y_diccionario() {
        let mut r = Review { pages: vec![(1, vec![w("Hola", 95.0), w("rnundo", 40.0), w("—", 10.0)]), (2, vec![w("Cid", 50.0)])], sel: None, edit: String::new(), edit_new: false, zone: false, drag: None, rx: None, dict: HashSet::new(), prep: Prep::default() };
        assert_eq!(r.counts(), (4, 2));
        assert_eq!(r.next_doubtful(false), Some((0, 1)));
        r.sel = Some((0, 1));
        assert_eq!(r.next_doubtful(false), Some((1, 0)));
        assert_eq!(r.next_doubtful(true), Some((1, 0)));
        // Lo del diccionario deja de ser dudoso (sin tildes ni mayúsculas).
        r.dict.insert(key("cid"));
        assert_eq!(r.counts(), (4, 1));
        r.pages[0].1[1].fixed = true;
        assert_eq!(r.next_doubtful(false), None);
        // A la capa de texto: sin revisar, solo lo bastante seguro; revisado, todo.
        assert_eq!(layer(&r.pages[0].1, false).len(), 2);
        assert_eq!(layer(&r.pages[0].1, true).len(), 3);
    }

    /// Una página con unas líneas en letra grande, algo torcidas (`deg` grados).
    fn scan(deg: f64) -> Vec<u8> {
        use lopdf::{Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(lopdf::dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
        let body = format!("q {c:.5} {s:.5} {:.5} {c:.5} 0 0 cm BT /F1 28 Tf 60 700 Td (Hello world from Cid) Tj 0 -40 Td (The quick brown fox jumps) Tj ET Q", -s);
        let c1 = doc.add_object(Stream::new(lopdf::Dictionary::new(), body.into_bytes()));
        let p1 = doc.add_object(lopdf::dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c1 });
        doc.objects.insert(pages_id, Object::Dictionary(lopdf::dictionary! { "Type" => "Pages", "Kids" => vec![p1.into()], "Count" => 1, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Resources" => lopdf::dictionary! { "Font" => lopdf::dictionary! { "F1" => font } } }));
        let cat = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", cat);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn leer_un_escaneo_torcido() {
        let Some(langs) = ocr_langs() else {
            eprintln!("sin tesseract: no se prueba");
            return;
        };
        let dir = std::env::temp_dir().join(format!("cid-ocr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("torcido.pdf");
        std::fs::write(&f, scan(2.5)).unwrap();
        // Dónde está de verdad cada palabra (lo dice el propio PDF).
        let (_, _, truth) = crate::pdf::page_words(&f, 1).unwrap();
        let at = |w: &str| truth.iter().find(|(_, t)| t == w).map(|(r, _)| *r).unwrap();
        let prep = Prep { rotate: true, deskew: true, denoise: true, binarize: true };
        let words = ocr_page(&f, 1, prep, &langs, &dir).unwrap();
        let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        for want in ["Hello", "world", "quick", "brown", "fox"] {
            assert!(texts.contains(&want), "falta «{want}» en {texts:?}");
        }
        // Las cajas, en su sitio (con unos puntos de margen).
        for want in ["Hello", "quick"] {
            let w = words.iter().find(|w| w.text == want).unwrap();
            let r = at(want);
            let (cx, cy) = ((w.r[0] + w.r[2]) / 2.0, (w.r[1] + w.r[3]) / 2.0);
            assert!((cx - r.center().x as f64).abs() < 12.0 && (cy - r.center().y as f64).abs() < 12.0, "«{want}» en {:?}, debería estar en {r:?}", w.r);
            assert!(w.conf > 50.0);
        }
        // Volver a leer solo una zona: lo de dentro, en su sitio.
        let r = at("quick");
        let zone = [r.left() as f64 - 20.0, r.top() as f64 - 10.0, r.right() as f64 + 160.0, r.bottom() as f64 + 10.0];
        let z = ocr_zone(&f, 1, zone, Prep::default(), &langs, &dir).unwrap();
        let q = z.iter().find(|w| w.text == "quick").unwrap_or_else(|| panic!("{z:?}"));
        assert!(((q.r[0] + q.r[2]) / 2.0 - r.center().x as f64).abs() < 8.0, "{:?} frente a {r:?}", q.r);
        assert!(!z.iter().any(|w| w.text == "Hello"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
