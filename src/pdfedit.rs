//! Cambiar el PDF desde el lector (es un submódulo de `pdfview.rs`): una
//! copia de trabajo a la que se le van haciendo los cambios (cada uno, una
//! versión: se pueden deshacer y rehacer), hechos en otro hilo y en orden;
//! al guardar, la última pasa al fichero.
//!
//! Aquí están las herramientas de anotar (resaltar, notas, texto, dibujos
//! y formas), tachar de verdad, editar texto, medir, ordenar las páginas,
//! los paneles de comentarios y de firmas, abrir los PDF con contraseña y
//! leer en voz alta.

use super::*;
use crate::pdfops::{NewAnnot, Tool};
use lopdf::Document;
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Lo que hacen el ratón y el teclado en las páginas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Elegir texto, rellenar, pulsar enlaces (lo de siempre).
    #[default]
    Select,
    Annot(Tool),
    /// Marcar zonas para tachar de verdad.
    Redact,
    /// Cambiar un texto de la página.
    EditText,
    /// Medir distancias.
    Measure,
    /// Dónde va la firma con certificado (un recuadro).
    PlaceSig,
}

/// Cuánto lleva una operación larga (el OCR).
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

/// Un cambio del PDF: recibe el PDF de ahora (su ruta y el documento) y lo
/// deja cambiado; devuelve lo que se dice al acabar.
pub type OpFn = Box<dyn FnOnce(&Path, &mut Document, &Progress) -> Result<String, String> + Send>;

pub struct Op {
    label: String,
    f: OpFn,
}

/// El cambio que se está haciendo en otro hilo.
pub struct Job {
    label: String,
    rx: Receiver<Result<(PathBuf, String), String>>,
    progress: Arc<Progress>,
}

/// Lo que se está dibujando con el ratón (en puntos de la página).
#[derive(Clone, Debug)]
pub struct Drawing {
    page: usize,
    points: Vec<Pos2>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxKind {
    Note,
    Text,
    /// Cambiar lo que hay en `area` por lo escrito, de ese tamaño.
    Edit { size: f32 },
}

/// Una caja en la que se está escribiendo (una nota, un texto, un cambio).
#[derive(Clone, Debug)]
pub struct TextBox {
    page: usize,
    r: Rect,
    text: String,
    kind: BoxKind,
    fresh: bool,
}

/// Lo que se pide a la ventana además de lo de siempre.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// Firmar con certificado en ese sitio (página, recuadro como se ve).
    SignAt(usize, [f64; 4]),
    /// Firmar con certificado (el botón del panel de firmas).
    SignCert,
}

static SERIAL: AtomicUsize = AtomicUsize::new(0);

/// La carpeta de las copias de trabajo de un lector.
pub fn new_work_dir() -> PathBuf {
    let n = SERIAL.fetch_add(1, Ordering::Relaxed);
    crate::print::work_dir().join(format!("pdf-{n}"))
}

/// Los colores de anotar: amarillo, verde, azul, rojo y negro.
pub const COLORS: [[f32; 3]; 5] = [[1.0, 0.86, 0.0], [0.35, 0.85, 0.35], [0.25, 0.55, 1.0], [0.92, 0.2, 0.2], [0.0, 0.0, 0.0]];

fn c32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

/// Cómo se llama cada tipo de anotación.
pub fn kind_label(k: &str) -> &'static str {
    match k {
        "Text" => "Nota",
        "FreeText" => "Texto",
        "Highlight" => "Resaltado",
        "Underline" => "Subrayado",
        "StrikeOut" => "Tachado",
        "Squiggly" => "Ondulado",
        "Ink" => "Dibujo",
        "Square" => "Rectángulo",
        "Circle" => "Elipse",
        "Line" => "Línea",
        "Polygon" | "PolyLine" => "Polígono",
        "Stamp" => "Sello",
        "Caret" => "Inserción",
        "FileAttachment" => "Adjunto",
        "Redact" => "Para tachar",
        _ => "Anotación",
    }
}

impl Drop for PdfView {
    fn drop(&mut self) {
        self.stop_speaking();
        if self.editable {
            self.drop_recovery();
        }
        if self.work.exists() {
            let _ = std::fs::remove_dir_all(&self.work);
        }
    }
}

impl PdfView {
    // ---- la copia de trabajo y los cambios ----------------------------------------------

    pub fn busy(&self) -> Option<String> {
        self.job.as_ref().map(|j| {
            let (d, t) = (j.progress.done.load(Ordering::Relaxed), j.progress.total.load(Ordering::Relaxed));
            if t > 1 {
                format!("{} {d}/{t}", tr(&j.label))
            } else {
                tr(&j.label).into_owned()
            }
        })
    }

    pub(super) fn next_path(&mut self) -> PathBuf {
        let _ = std::fs::create_dir_all(&self.work);
        self.serial += 1;
        self.work.join(format!("v{}.pdf", self.serial))
    }

    /// Lo rellenado y las firmas, dentro del PDF (como una versión más).
    pub(super) fn bake(&mut self) -> Result<(), String> {
        if self.changed.is_empty() && self.stamps.is_empty() {
            return Ok(());
        }
        let to = self.next_path();
        let stamps = self.stamp_list();
        crate::pdfdoc::save(&self.path, &to, &self.fields, &self.widgets, &self.changed, &stamps)?;
        self.stamps.clear();
        self.stamp_sel = None;
        self.changed.clear();
        self.versions.push(to.clone());
        self.redo.clear();
        self.switch_to(to);
        Ok(())
    }

    /// Las firmas puestas, en puntos de PDF.
    pub(super) fn stamp_list(&self) -> Vec<Stamp> {
        let mut out = Vec::new();
        for s in &self.stamps {
            let Some(inv) = self.geom.get(s.page.wrapping_sub(1)).map(|g| invert(&g.2)) else { continue };
            let at = |p: Pos2| apply(&inv, p.x as f64, p.y as f64);
            out.push(Stamp { page: s.page, corners: [at(s.r.left_bottom()), at(s.r.right_bottom()), at(s.r.left_top())], image: s.image.clone(), clear_white: s.clear_white });
        }
        out
    }

    /// Pasa a dibujar otra versión del PDF (sin perder por dónde se va).
    pub(super) fn switch_to(&mut self, p: PathBuf) {
        self.path = p;
        self.redraw();
        let (ttx, trx) = channel();
        self.ttx = ttx;
        self.trx = trx;
        self.texts.clear();
        self.text_pending.clear();
        self.no_text = false;
        self.sel = None;
        self.press = None;
        self.focus = None;
        self.choice_open = None;
        self.annot_sel = None;
        self.sigs = None;
        self.sig_rx = None;
        match crate::pdf::info_rot(&self.path, self.view_rot) {
            Ok((n, r)) => {
                self.pages = n;
                self.ratio = r;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        self.current = self.current.clamp(1, self.pages.max(1));
        self.page_sel.retain(|p| *p <= self.pages);
        if let Some(f) = self.find.as_mut() {
            f.searched.clear();
        }
        self.read_inside();
    }

    /// Pone un cambio en la cola (se hace en otro hilo, después de los de antes).
    pub fn queue_op(&mut self, label: &str, f: impl FnOnce(&Path, &mut Document, &Progress) -> Result<String, String> + Send + 'static) {
        self.queue.push_back(Op { label: label.into(), f: Box::new(f) });
    }

    /// Empieza el siguiente cambio de la cola y recoge el que ha acabado.
    pub(super) fn tick_jobs(&mut self, ctx: &egui::Context) {
        if let Some(j) = &self.job {
            match j.rx.try_recv() {
                Ok(Ok((next, msg))) => {
                    self.job = None;
                    self.versions.push(next.clone());
                    self.redo.clear();
                    self.switch_to(next);
                    self.drawing = None;
                    if self.queue.is_empty() {
                        self.ghosts.clear();
                    }
                    if !msg.is_empty() {
                        self.notice = Some((msg, false));
                    }
                }
                Ok(Err(e)) => {
                    self.job = None;
                    self.drawing = None;
                    self.ghosts.clear();
                    self.notice = Some((e, true));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                Err(_) => {
                    self.job = None;
                    self.notice = Some((tr("No se pudo cambiar el PDF").into_owned(), true));
                }
            }
        }
        // Mientras se lee lo de dentro (los campos), se espera: si no, lo
        // rellenado se perdería al cambiar.
        if self.job.is_some() || self.srx.is_some() {
            return;
        }
        let Some(op) = self.queue.pop_front() else { return };
        if let Err(e) = self.bake() {
            self.notice = Some((e, true));
            self.queue.clear();
            return;
        }
        let src = self.path.clone();
        let next = self.next_path();
        let (tx, rx) = channel();
        let progress = Arc::new(Progress::default());
        let pr = progress.clone();
        let c = ctx.clone();
        let f = op.f;
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut doc = crate::pdfops::load(&src, None)?;
                let msg = f(&src, &mut doc, &pr)?;
                crate::pdfops::write(&mut doc, &next)?;
                Ok((next, msg))
            }))
            .unwrap_or_else(|_| Err(tr("No se pudo cambiar el PDF").into_owned()));
            let _ = tx.send(res);
            c.request_repaint();
        });
        self.job = Some(Job { label: op.label, rx, progress });
    }

    /// Deshace el último cambio del PDF.
    pub fn undo_op(&mut self) -> bool {
        if self.job.is_some() || !self.queue.is_empty() {
            return false;
        }
        let Some(last) = self.versions.pop() else { return false };
        self.redo.push(last);
        let to = self.versions.last().cloned().unwrap_or_else(|| self.base.clone());
        self.stamps.clear();
        self.changed.clear();
        self.switch_to(to);
        true
    }

    pub fn redo_op(&mut self) -> bool {
        if self.job.is_some() {
            return false;
        }
        let Some(p) = self.redo.pop() else { return false };
        self.versions.push(p.clone());
        self.stamps.clear();
        self.changed.clear();
        self.switch_to(p);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.versions.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Guardado en el fichero: lo de ahora pasa a ser lo de partida.
    pub(super) fn saved(&mut self) {
        for v in self.versions.drain(..).chain(self.redo.drain(..)) {
            let _ = std::fs::remove_file(v);
        }
        self.protect = None;
    }

    /// Guarda en `to` el fichero de ahora con lo que cambia `full` añadido al
    /// final (actualización incremental), de forma atómica.
    pub(super) fn save_incremental(&self, full: &Path, to: &Path) -> Result<(), String> {
        let orig = std::fs::read(&self.file).map_err(|e| e.to_string())?;
        let bytes = std::fs::read(full).map_err(|e| e.to_string())?;
        #[allow(deprecated)]
        let new = Document::load_mem(&bytes).map_err(|e| e.to_string())?;
        if new.is_encrypted() {
            return Err("cifrado".into());
        }
        match crate::pdfops::incremental(&orig, self.password.as_deref(), &new)? {
            Some(out) => crate::fsutil::write_atomic(to, &out).map_err(|e| e.to_string()),
            None if to == self.file => Ok(()),
            None => crate::fsutil::write_atomic(to, &orig).map_err(|e| e.to_string()),
        }
    }

    /// El cifrado que hay que poner al guardar en `to` (lo escrito ya está ahí).
    pub(super) fn secure(&mut self, to: &Path, from_work: bool) -> Result<(), String> {
        match self.protect.clone() {
            Some(Some(p)) => {
                let mut d = crate::pdfops::load(to, None)?;
                d.encryption_state = None;
                crate::pdfops::protect(&mut d, &p)?;
                crate::pdfops::write(&mut d, to)?;
                self.password = (!p.user.is_empty()).then(|| p.user.clone());
                self.encrypted = true;
            }
            Some(None) => {
                let mut d = crate::pdfops::load(to, None)?;
                d.encryption_state = None;
                crate::pdfops::write(&mut d, to)?;
                self.password = None;
                self.enc = None;
                self.encrypted = false;
            }
            None if from_work => {
                if let Some(state) = self.enc.clone() {
                    let mut d = crate::pdfops::load(to, None)?;
                    d.encryption_state = None;
                    d.encrypt(&state).map_err(|e| e.to_string())?;
                    crate::pdfops::write(&mut d, to)?;
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Lo que cifraba el fichero original (para volver a ponerlo al guardar).
    pub(super) fn remember_encryption(&mut self) {
        if self.enc.is_none() && self.password.is_none() {
            if let Ok(d) = crate::pdfops::load(&self.file, None) {
                self.enc = d.encryption_state.clone();
            }
        }
    }

    // ---- abrir con contraseña ---------------------------------------------------------------

    /// Abre el PDF con su contraseña (en una copia sin cifrar, para verlo).
    pub fn unlock(&mut self, pw: &str) -> Result<(), String> {
        let mut d = crate::pdfops::load(&self.file, Some(pw)).map_err(|_| tr("La contraseña no es esa").into_owned())?;
        self.enc = d.encryption_state.clone();
        d.encryption_state = None;
        let _ = std::fs::create_dir_all(&self.work);
        let base = self.work.join("base.pdf");
        crate::pdfops::write(&mut d, &base)?;
        self.base = base.clone();
        self.password = Some(pw.to_string());
        self.encrypted = true;
        self.locked = false;
        self.switch_to(base);
        Ok(())
    }

    /// La pantalla de pedir la contraseña.
    pub(super) fn locked_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = &lk.t;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.bg);
        let c = rect.center();
        let id = Id::unique(("pdf-pw", &self.file));
        p.text(c - vec2(0.0, 60.0), Align2::CENTER_CENTER, tr("Este PDF está protegido con contraseña"), ui_bold(lk.size * 1.1), t.fg);
        let fr = Rect::from_center_size(c, vec2(260.0, lk.size * 2.2));
        let resp = ui.put(fr, egui::TextEdit::singleline(&mut self.pw_text).id(id).password(true).hint_text(tr("Contraseña")));
        if !resp.has_focus() && !self.pw_tried {
            resp.request_focus();
            self.pw_tried = true;
        }
        let br = Rect::from_center_size(c + vec2(0.0, lk.size * 3.0), vec2(120.0, lk.size * 2.0));
        let go = crate::widgets::outline_button(ui, br, id.with("ok"), "Abrir", lk, true).clicked() || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        if go {
            let pw = self.pw_text.clone();
            match self.unlock(&pw) {
                Ok(()) => self.pw_text.clear(),
                Err(e) => {
                    self.pw_error = Some(e);
                    resp.request_focus();
                }
            }
        }
        if let Some(e) = &self.pw_error {
            p.text(c + vec2(0.0, lk.size * 5.0), Align2::CENTER_CENTER, e, ui_font(lk.size), t.red);
        }
    }

    // ---- las páginas ---------------------------------------------------------------

    /// Las páginas elegidas en las miniaturas (o la de ahora).
    pub fn chosen_pages(&self) -> Vec<usize> {
        if self.page_sel.is_empty() {
            vec![self.current.clamp(1, self.pages.max(1))]
        } else {
            self.page_sel.iter().copied().collect()
        }
    }

    pub fn rotate_pages(&mut self, by: i64) {
        let which = self.chosen_pages();
        self.queue_op("Girando las páginas…", move |_, d, _| crate::pdfops::rotate(d, &which, by).map(|_| String::new()));
    }

    pub fn delete_pages(&mut self) {
        let which = self.chosen_pages();
        if which.len() >= self.pages {
            self.notice = Some((tr("No se pueden borrar todas las páginas").into_owned(), true));
            return;
        }
        self.page_sel.clear();
        let n = which.len();
        self.queue_op("Borrando las páginas…", move |_, d, _| crate::pdfops::delete(d, &which).map(|_| if n == 1 { tr("Página borrada").into_owned() } else { tr(&format!("{n} páginas borradas")).into_owned() }));
    }

    pub fn insert_blank(&mut self) {
        let after = self.chosen_pages().last().copied().unwrap_or(self.pages);
        self.queue_op("Insertando una página…", move |_, d, _| crate::pdfops::insert_blank(d, after).map(|_| String::new()));
    }

    /// Mete las páginas de otros PDF detrás de la elegida (o al final).
    pub fn insert_pdfs(&mut self, files: Vec<PathBuf>, at_end: bool) {
        let after = if at_end { self.pages } else { self.chosen_pages().last().copied().unwrap_or(self.pages) };
        self.queue_op("Juntando los PDF…", move |_, d, _| {
            let mut at = after;
            let mut total = 0;
            for f in &files {
                let other = crate::pdfops::load(f, None).map_err(|e| format!("{}: {e}", f.display()))?;
                // Su índice, dentro de una entrada con su nombre.
                let title = (!crate::pdfmeta::read_outline(&other).is_empty()).then(|| f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
                let n = crate::pdfops::insert_doc(d, other, at, title.as_deref())?;
                at += n;
                total += n;
            }
            Ok(tr(&format!("{total} páginas añadidas")).into_owned())
        });
    }

    pub fn move_pages(&mut self, which: Vec<usize>, before: usize) {
        let n = which.len();
        self.page_sel.clear();
        self.queue_op("Moviendo las páginas…", move |_, d, _| crate::pdfops::move_to(d, &which, before).map(|_| String::new()));
        let _ = n;
    }

    /// Guarda las páginas `which` en otro PDF (sin tocar este).
    pub fn extract_to(&mut self, which: Vec<usize>, to: PathBuf) -> Result<(), String> {
        self.bake()?;
        let d = crate::pdfops::load(&self.path, None)?;
        let mut out = crate::pdfops::extract(&d, &which)?;
        crate::pdfops::write(&mut out, &to)
    }

    // ---- anotar ---------------------------------------------------------------------

    fn new_annot(&self, page: usize, tool: Tool) -> NewAnnot {
        NewAnnot { page, tool, rects: vec![], strokes: vec![], color: self.color, width: self.stroke as f64, text: String::new(), size: self.text_size as f64, author: self.author.clone() }
    }

    /// Resalta (o subraya, o tacha) lo elegido.
    pub fn mark_selection(&mut self, tool: Tool) {
        let Some((a, b)) = self.selection() else { return };
        let mut list = Vec::new();
        for pg in a.0..=b.0 {
            let Some(pt) = self.texts.get(&pg) else { continue };
            let lo = if pg == a.0 { a.1 } else { 0 };
            let hi = if pg == b.0 { b.1 } else { usize::MAX };
            let mut lines: Vec<Rect> = Vec::new();
            for k in lo..pt.words.len().min(hi.saturating_add(1)) {
                let w = &pt.words[k];
                match lines.last_mut() {
                    Some(l) if k > lo && same_line(&pt.words[k - 1], w) => *l = l.union(w.r),
                    _ => lines.push(w.r),
                }
            }
            if lines.is_empty() {
                continue;
            }
            let mut a = self.new_annot(pg, tool);
            if tool == Tool::Highlight && self.color == COLORS[4] {
                a.color = COLORS[0];
            }
            a.rects = lines.iter().map(|r| [r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64]).collect();
            list.push(a);
        }
        self.sel = None;
        if list.is_empty() {
            return;
        }
        self.queue_op("Anotando…", move |_, d, _| {
            for a in &list {
                crate::pdfops::add_annot(d, a)?;
            }
            Ok(String::new())
        });
    }

    /// Una nota con lo escrito, en lo elegido (o donde se diga).
    pub fn note_on_selection(&mut self) {
        let Some((a, _)) = self.selection() else { return };
        let Some(w) = self.texts.get(&a.0).and_then(|pt| pt.words.get(a.1)) else { return };
        let at = pos2(w.r.right() + 2.0, w.r.top() - 18.0);
        self.typing_box = Some(TextBox { page: a.0, r: Rect::from_min_size(at, vec2(220.0, 90.0)), text: String::new(), kind: BoxKind::Note, fresh: true });
    }

    fn commit_drawing(&mut self, mode: Mode, d: Drawing) {
        let pts: Vec<(f64, f64)> = d.points.iter().map(|p| (p.x as f64, p.y as f64)).collect();
        let (Some(first), Some(last)) = (pts.first().copied(), pts.last().copied()) else { return };
        let r = [first.0.min(last.0), first.1.min(last.1), first.0.max(last.0), first.1.max(last.1)];
        let big = (r[2] - r[0]) > 3.0 || (r[3] - r[1]) > 3.0;
        match mode {
            Mode::Annot(tool @ (Tool::Rect | Tool::Ellipse)) if big => {
                let mut a = self.new_annot(d.page, tool);
                a.rects = vec![r];
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            Mode::Annot(tool @ (Tool::Line | Tool::Arrow)) if big => {
                let mut a = self.new_annot(d.page, tool);
                a.strokes = vec![vec![first, last]];
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            Mode::Annot(Tool::Ink) => {
                let mut a = self.new_annot(d.page, Tool::Ink);
                a.strokes = vec![pts];
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            Mode::Annot(tool @ (Tool::Highlight | Tool::Underline | Tool::Strike)) if big => {
                // Sin texto debajo (un escaneo): el recuadro.
                let mut a = self.new_annot(d.page, tool);
                if tool == Tool::Highlight && self.color == COLORS[4] {
                    a.color = COLORS[0];
                }
                a.rects = vec![r];
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            Mode::Annot(Tool::Note) => {
                self.typing_box = Some(TextBox { page: d.page, r: Rect::from_min_size(pos2(last.0 as f32, last.1 as f32), vec2(220.0, 90.0)), text: String::new(), kind: BoxKind::Note, fresh: true });
            }
            Mode::Annot(Tool::Text) => {
                let rr = if big { Rect::from_min_max(pos2(r[0] as f32, r[1] as f32), pos2(r[2] as f32, r[3] as f32)) } else { Rect::from_min_size(pos2(last.0 as f32, last.1 as f32), vec2(200.0, self.text_size * 1.6)) };
                self.typing_box = Some(TextBox { page: d.page, r: rr, text: String::new(), kind: BoxKind::Text, fresh: true });
            }
            Mode::Redact if big => {
                self.redactions.push((d.page, Rect::from_min_max(pos2(r[0] as f32, r[1] as f32), pos2(r[2] as f32, r[3] as f32))));
            }
            Mode::EditText => {
                // Un recuadro, o la línea en la que se ha pulsado.
                let area = if big {
                    Some(Rect::from_min_max(pos2(r[0] as f32, r[1] as f32), pos2(r[2] as f32, r[3] as f32)))
                } else {
                    self.texts.get(&d.page).and_then(|pt| {
                        let k = pt.nearest(pos2(last.0 as f32, last.1 as f32))?;
                        let w = &pt.words[k];
                        w.r.expand(2.0).contains(pos2(last.0 as f32, last.1 as f32)).then(|| {
                            let (mut a, mut b) = (k, k);
                            while a > 0 && same_line(&pt.words[a - 1], &pt.words[a]) {
                                a -= 1;
                            }
                            while b + 1 < pt.words.len() && same_line(&pt.words[b], &pt.words[b + 1]) {
                                b += 1;
                            }
                            pt.words[a..=b].iter().fold(pt.words[a].r, |r, w| r.union(w.r))
                        })
                    })
                };
                let Some(area) = area else { return };
                let words: Vec<&Word> = self.texts.get(&d.page).map(|pt| pt.words.iter().filter(|w| area.contains(w.r.center())).collect()).unwrap_or_default();
                let size = words.iter().map(|w| w.r.height()).fold(0.0f32, f32::max).max(6.0) * 0.98;
                let mut text = String::new();
                for (i, w) in words.iter().enumerate() {
                    if i > 0 {
                        text.push(if same_line(words[i - 1], w) { ' ' } else { '\n' });
                    }
                    text.push_str(&w.text);
                }
                let area = words.iter().fold(area, |r, w| r.union(w.r));
                self.typing_box = Some(TextBox { page: d.page, r: area, text, kind: BoxKind::Edit { size }, fresh: true });
            }
            Mode::PlaceSig if big => {
                self.need = Some(Need::SignAt(d.page, r));
                self.mode = Mode::Select;
            }
            _ => {}
        }
    }

    fn commit_box(&mut self, b: TextBox) {
        let text = b.text.trim_end().to_string();
        match b.kind {
            BoxKind::Note if !text.trim().is_empty() => {
                let mut a = self.new_annot(b.page, Tool::Note);
                if a.color == COLORS[4] {
                    a.color = COLORS[0];
                }
                a.rects = vec![[b.r.left() as f64, b.r.top() as f64, b.r.left() as f64 + 18.0, b.r.top() as f64 + 18.0]];
                a.text = text;
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            BoxKind::Text if !text.trim().is_empty() => {
                let mut a = self.new_annot(b.page, Tool::Text);
                if a.color == COLORS[0] {
                    a.color = COLORS[4];
                }
                let (w, h) = crate::pdfops::free_text_size(&text, a.size);
                let x1 = (b.r.left() as f64 + w).max(b.r.right() as f64);
                a.rects = vec![[b.r.left() as f64, b.r.top() as f64, x1, b.r.top() as f64 + h.max(b.r.height() as f64)]];
                a.text = text;
                self.queue_op("Anotando…", move |_, doc, _| crate::pdfops::add_annot(doc, &a).map(|_| String::new()));
            }
            BoxKind::Edit { size } => {
                let area = [b.r.left() as f64, b.r.top() as f64, b.r.right() as f64, b.r.bottom() as f64];
                let page = b.page;
                let at = (b.r.left() as f64, b.r.top() as f64);
                self.queue_op("Cambiando el texto…", move |_, doc, _| {
                    crate::pdfredact::redact(doc, page, &[area], None)?;
                    if !text.trim().is_empty() {
                        crate::pdfops::add_text(doc, page, at, &text, size as f64, [0.0, 0.0, 0.0])?;
                    }
                    Ok(String::new())
                });
            }
            _ => {}
        }
    }

    /// Tacha de verdad las zonas marcadas.
    pub fn apply_redactions(&mut self) {
        let mut by_page: std::collections::BTreeMap<usize, Vec<[f64; 4]>> = Default::default();
        for (p, r) in self.redactions.drain(..) {
            by_page.entry(p).or_default().push([r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64]);
        }
        if by_page.is_empty() {
            return;
        }
        self.queue_op("Tachando…", move |_, doc, _| {
            let mut total = crate::pdfredact::Removed::default();
            for (p, areas) in &by_page {
                let r = crate::pdfredact::redact(doc, *p, areas, Some([0.0, 0.0, 0.0]))?;
                total.glyphs += r.glyphs;
                total.images += r.images;
                total.annots += r.annots;
            }
            Ok(tr(&format!("Tachado: {} letras, {} imágenes y {} anotaciones quitadas del PDF", total.glyphs, total.images, total.annots)).into_owned())
        });
    }

    /// Tacha de verdad lo elegido.
    pub fn redact_selection(&mut self) {
        let Some((a, b)) = self.selection() else { return };
        for pg in a.0..=b.0 {
            let Some(pt) = self.texts.get(&pg) else { continue };
            let lo = if pg == a.0 { a.1 } else { 0 };
            let hi = if pg == b.0 { b.1 } else { usize::MAX };
            for k in lo..pt.words.len().min(hi.saturating_add(1)) {
                self.redactions.push((pg, pt.words[k].r.expand(0.5)));
            }
        }
        self.sel = None;
        self.apply_redactions();
    }

    pub fn delete_annot(&mut self, i: usize) {
        let Some(a) = self.annots.get(i).cloned() else { return };
        self.annot_sel = None;
        self.queue_op("Quitando la anotación…", move |_, d, _| crate::pdfops::delete_annot(d, a.page, a.id).map(|_| String::new()));
    }

    /// Responde a un comentario (con tu nombre).
    pub fn reply_annot(&mut self, i: usize, text: String) {
        let Some(a) = self.annots.get(i).cloned() else { return };
        if text.is_empty() {
            return;
        }
        let author = self.author.clone();
        self.queue_op("Respondiendo…", move |_, d, _| crate::pdfops::add_reply(d, a.page, a.id, &text, &author).map(|_| String::new()));
    }

    pub fn set_annot_text(&mut self, i: usize, text: String) {
        let Some(a) = self.annots.get(i).cloned() else { return };
        self.queue_op("Cambiando el comentario…", move |_, d, _| crate::pdfops::set_annot_text(d, a.page, a.id, &text).map(|_| String::new()));
    }

    /// Una imagen en medio de la página de ahora (se puede mover y agrandar
    /// como una firma, antes de guardar).
    pub fn add_image(&mut self, path: &Path, ctx: &egui::Context) -> Result<(), String> {
        self.sign_target = None;
        self.begin_stamp(path, ctx)?;
        if let Some(mut s) = self.placing.take() {
            // Sin quitar el blanco del fondo: es una imagen, no una firma.
            s.clear_white = false;
            let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
            let (w, h) = img.dimensions();
            s.tex = ctx.load_texture(format!("img:{}", path.display()), ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()), TextureOptions::LINEAR);
            let (pw, ph) = self.page_size(self.current);
            let k = (pw * 0.5 / w as f32).min(ph * 0.5 / h as f32);
            let size = vec2(w as f32 * k, h as f32 * k);
            s.page = self.current;
            s.r = Rect::from_center_size(pos2(pw / 2.0, ph / 2.0), size);
            self.stamps.push(s);
            self.stamp_sel = Some(self.stamps.len() - 1);
        }
        Ok(())
    }

    // ---- formularios ---------------------------------------------------------------

    /// Los campos con nombre y valor (para exportarlos).
    pub fn form_values(&self) -> Vec<crate::pdfops::FieldValue> {
        crate::pdfops::field_values(&self.fields)
    }

    pub fn has_form(&self) -> bool {
        self.fields.iter().any(|f| !matches!(f.kind, Kind::Sig))
    }

    /// Rellena con los datos de un FDF o XFDF. Devuelve cuántos campos.
    pub fn import_values(&mut self, values: &[(String, String)]) -> usize {
        let mut n = 0;
        for (name, v) in values {
            let Some(fi) = self.fields.iter().position(|f| &f.name == name) else { continue };
            let v = match self.fields[fi].kind {
                Kind::Check | Kind::Radio if v == "Off" => String::new(),
                _ => v.clone(),
            };
            self.set_value(fi, v);
            n += 1;
        }
        n
    }

    /// Vuelve a calcular los campos calculados (tras cambiar uno).
    pub(super) fn recalc(&mut self) {
        if !self.fields.iter().any(|f| f.calc.is_some()) {
            return;
        }
        for fi in crate::pdfjs::recalc(&mut self.fields, &self.calc_order) {
            if self.orig.get(fi) == Some(&self.fields[fi].value) {
                self.changed.remove(&fi);
            } else {
                self.changed.insert(fi);
            }
        }
    }

    // ---- marcas, protección ----------------------------------------------------------

    pub fn add_marks(&mut self, m: crate::pdfops::Marks) {
        self.queue_op("Poniendo las marcas…", move |_, d, _| crate::pdfops::add_marks(d, &m).map(|_| String::new()));
    }

    // ---- leer en voz alta ------------------------------------------------------------

    /// Lo que se va a leer: lo elegido o, si no, desde la página de ahora.
    pub fn speech_text(&mut self) -> String {
        if let Some(s) = self.selected_text() {
            return s;
        }
        let last = (self.current + 30).min(self.pages);
        page_texts(&self.path, self.current.max(1), last.max(1), self.view_rot).map(|v| v.iter().map(|pt| pt.text(0, usize::MAX)).collect::<Vec<_>>().join("\n\n")).unwrap_or_default()
    }

    pub fn speaking(&self) -> bool {
        self.speech.lock().map(|c| c.is_some()).unwrap_or(false)
    }

    pub fn stop_speaking(&mut self) {
        if let Ok(mut c) = self.speech.lock() {
            if let Some(mut ch) = c.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
    }

    /// Lee en voz alta (con espeak-ng o speech-dispatcher; en Windows, la voz del sistema).
    pub fn speak(&mut self, text: String) -> Result<(), String> {
        self.stop_speaking();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err(tr("No hay texto que leer").into_owned());
        }
        let lang = if crate::i18n::english() { "en" } else { "es" };
        let mut cmd = speech_command(lang).ok_or_else(|| tr("Para leer en voz alta hace falta espeak-ng o speech-dispatcher (en Arch: sudo pacman -S espeak-ng)").into_owned())?;
        let mut child = cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        let slot = self.speech.clone();
        *slot.lock().map_err(|e| e.to_string())? = Some(child);
        std::thread::spawn(move || {
            if let Some(mut s) = stdin {
                use std::io::Write;
                let _ = s.write_all(text.as_bytes());
            }
            // Al acabar, se quita solo.
            loop {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let Ok(mut g) = slot.lock() else { return };
                match g.as_mut().map(|c| c.try_wait()) {
                    Some(Ok(Some(_))) | None => {
                        *g = None;
                        return;
                    }
                    _ => {}
                }
            }
        });
        Ok(())
    }

    // ---- las firmas --------------------------------------------------------------------

    /// Comprueba las firmas del PDF (en otro hilo) si no se ha hecho ya.
    pub(super) fn want_sigs(&mut self, ctx: &egui::Context) {
        if self.sigs.is_some() || self.sig_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let p = self.path.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| crate::pdfsign::verify(&p)).unwrap_or_else(|_| Err("no se pudo leer".into()));
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.sig_rx = Some(rx);
    }

    pub(super) fn tick_sigs(&mut self) {
        if let Some(Ok(r)) = self.sig_rx.as_ref().map(|rx| rx.try_recv()) {
            self.sig_rx = None;
            self.sigs = Some(r.unwrap_or_default());
        }
    }

    // ---- la barra de herramientas de anotar ------------------------------------------------

    /// Dónde va la barra (arriba, en medio), si se ve.
    pub(super) fn bar_rect(&self, rect: Rect, lk: &Look) -> Option<Rect> {
        if !(self.tools_bar && self.chrome && self.editable) {
            return None;
        }
        let h = (lk.size * 2.3).round();
        // Lo mismo que se va poniendo en `bar_ui`.
        let inner = h - 8.0;
        let w = 6.0 + BAR_ITEMS.len() as f32 * (inner + 2.0) + 3.0 * 5.0 + 14.0 + COLORS.len() as f32 * (inner * 0.7 + 3.0) + 6.0 + 2.0 * inner * 0.8 + inner + 4.0 + 2.0 * (inner + 2.0) + 6.0;
        let w = w.min(rect.width() - 20.0);
        Some(Rect::from_min_size(pos2(rect.center().x - w / 2.0, rect.top() + 6.0), vec2(w, h + 8.0)))
    }

    pub(super) fn bar_ui(&mut self, ui: &mut Ui, bar: Rect, lk: &Look) {
        let t = &lk.t;
        let p = ui.painter_at(bar.expand(4.0));
        p.rect_filled(bar.translate(vec2(0.0, 2.0)), lk.radius + 2.0, Color32::from_black_alpha(50));
        p.rect_filled(bar, lk.radius + 2.0, t.surface);
        p.rect_stroke(bar, lk.radius + 2.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
        ui.interact(bar, Id::unique(("pdf-bar", &self.file)), Sense::click_and_drag());
        let h = bar.height() - 8.0;
        let mut x = bar.left() + 6.0;
        let y = bar.top() + 4.0;
        for (k, (mode, tip)) in BAR_ITEMS.iter().enumerate() {
            if matches!(mode, Mode::Annot(Tool::Note) | Mode::Annot(Tool::Ink) | Mode::Redact) {
                p.vline(x + 1.0, (y + 4.0)..=(y + h - 4.0), Stroke::new(1.0, t.border));
                x += 5.0;
            }
            let r = Rect::from_min_size(pos2(x, y), vec2(h, h));
            x += h + 2.0;
            let resp = ui.interact(r, Id::unique(("pdf-tool", &self.file, k)), Sense::click());
            let on = self.mode == *mode;
            if on || resp.hovered() {
                p.rect_filled(r, lk.radius.min(h * 0.4), if on { alpha(t.accent, 0.28) } else { t.raised });
            }
            draw_tool(&p, r.shrink(h * 0.2), *mode, if on { t.accent } else { t.fg }, c32(self.color));
            if resp.clicked() {
                self.mode = if on { Mode::Select } else { *mode };
                self.drawing = None;
                self.measure_from = None;
            }
            resp.on_hover_text(tr(tip));
        }
        x += 6.0;
        p.vline(x, (y + 4.0)..=(y + h - 4.0), Stroke::new(1.0, t.border));
        x += 8.0;
        for (k, c) in COLORS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, y + h * 0.15), vec2(h * 0.7, h * 0.7));
            x += h * 0.7 + 3.0;
            let resp = ui.interact(r, Id::unique(("pdf-color", &self.file, k)), Sense::click());
            p.circle_filled(r.center(), r.width() * 0.42, c32(*c));
            if self.color == *c {
                p.circle_stroke(r.center(), r.width() * 0.55, Stroke::new(2.0, t.accent));
            } else if resp.hovered() {
                p.circle_stroke(r.center(), r.width() * 0.52, Stroke::new(1.0, t.muted));
            }
            if resp.clicked() {
                self.color = *c;
            }
        }
        x += 6.0;
        // Grosor (o tamaño de la letra, con «Texto»).
        let texty = matches!(self.mode, Mode::Annot(Tool::Text));
        for (k, d) in [(0, -1.0f32), (1, 1.0)] {
            let r = Rect::from_min_size(pos2(x, y), vec2(h * 0.8, h));
            x += h * 0.8;
            let resp = ui.interact(r, Id::unique(("pdf-size", &self.file, k)), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(h * 0.4), t.raised);
            }
            p.text(r.center(), Align2::CENTER_CENTER, if d < 0.0 { "−" } else { "+" }, ui_bold(lk.size), t.fg);
            if resp.clicked() {
                if texty {
                    self.text_size = (self.text_size + d * 2.0).clamp(6.0, 48.0);
                } else {
                    self.stroke = (self.stroke + d).clamp(1.0, 12.0);
                }
            }
            resp.on_hover_text(tr(if texty { "Tamaño de la letra" } else { "Grosor del trazo" }));
        }
        let label = if texty { format!("{}", self.text_size as i32) } else { format!("{}", self.stroke as i32) };
        let r = Rect::from_min_size(pos2(x, y), vec2(h, h));
        p.text(r.center(), Align2::CENTER_CENTER, label, ui_font(lk.size * 0.9), t.muted);
        x += h + 4.0;
        // Deshacer y rehacer lo hecho al PDF.
        for (k, (icon, tip, can)) in [(Icon::Undo, "Deshacer el último cambio del PDF (Ctrl+Z)", self.can_undo()), (Icon::Redo, "Rehacer (Ctrl+Y)", self.can_redo())].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, y), vec2(h, h));
            x += h + 2.0;
            if !can {
                let side = (r.height() * 0.62).min(lk.size * 1.4);
                crate::widgets::draw_icon(&p, Rect::from_center_size(r.center(), vec2(side, side)), icon, t.border, t.border);
                continue;
            }
            let resp = icon_button(ui, r, Id::unique(("pdf-undo", &self.file, k)), icon, lk, false, true);
            if resp.clicked() {
                if k == 0 {
                    self.undo_op();
                } else {
                    self.redo_op();
                }
            }
            resp.on_hover_text(tr(tip));
        }
    }

    /// Lo que se pinta encima de las páginas: la anotación elegida, lo que
    /// se está dibujando, las zonas para tachar y las medidas.
    pub(super) fn overlays(&mut self, ui: &mut Ui, p: &egui::Painter, geo: &Geo, first: usize, last: usize, lk: &Look) {
        let t = &lk.t;
        let shown = |page: usize| page > first && page <= last + 1;
        // La anotación elegida: su recuadro y su bocadillo.
        if let Some(a) = self.annot_sel.and_then(|i| self.annots.get(i)).filter(|a| shown(a.page)) {
            if let Some(r) = self.pdf_rect(a.page, &a.rect).map(|r| self.to_screen(a.page, r, geo)) {
                p.rect_stroke(r.expand(2.0), 2.0, Stroke::new(1.5, t.accent), StrokeKind::Outside);
                let mut lines = vec![format!("{} · {}", tr(kind_label(&a.kind)), if a.author.is_empty() { a.date.clone() } else { format!("{} · {}", a.author, a.date) })];
                if !a.text.trim().is_empty() {
                    lines.push(a.text.clone());
                }
                let g = ui.painter().layout(lines.join("\n"), ui_font(lk.size * 0.92), t.fg, 280.0);
                let br = Rect::from_min_size(pos2(r.right() + 8.0, r.top()), g.size() + vec2(16.0, 12.0));
                p.rect_filled(br.translate(vec2(0.0, 2.0)), lk.radius, Color32::from_black_alpha(50));
                p.rect_filled(br, lk.radius, t.surface);
                p.rect_stroke(br, lk.radius, Stroke::new(1.0, t.border), StrokeKind::Inside);
                p.galley(br.min + vec2(8.0, 6.0), g, t.fg);
            }
        }
        let col = c32(self.color);
        for g in self.ghosts.iter().filter(|g| shown(g.page)) {
            let pr = geo.page_rect(g.page - 1);
            let (w, h) = self.page_size(g.page);
            let pts: Vec<Pos2> = g.points.iter().map(|q| pos2(pr.left() + q.x * geo.page_w / w, pr.top() + q.y * geo.page_h / h)).collect();
            p.line(pts, Stroke::new((self.stroke * geo.page_w / w).max(1.0), col));
        }
        // Lo que se está dibujando (y lo que espera a hacerse).
        if let Some(d) = self.drawing.as_ref().filter(|d| shown(d.page)) {
            let pr = geo.page_rect(d.page - 1);
            let (w, h) = self.page_size(d.page);
            let sc = |q: Pos2| pos2(pr.left() + q.x * geo.page_w / w, pr.top() + q.y * geo.page_h / h);
            let pts: Vec<Pos2> = d.points.iter().map(|q| sc(*q)).collect();
            let k = geo.page_w / w;
            let sw = Stroke::new((self.stroke * k).max(1.0), col);
            if let (Some(a), Some(b)) = (pts.first().copied(), pts.last().copied()) {
                let r = Rect::from_two_pos(a, b);
                match self.mode {
                    Mode::Annot(Tool::Ink) => {
                        p.line(pts.clone(), sw);
                    }
                    Mode::Annot(Tool::Rect) => {
                        p.rect_stroke(r, 0.0, sw, StrokeKind::Middle);
                    }
                    Mode::Annot(Tool::Ellipse) => {
                        p.add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2.0, sw));
                    }
                    Mode::Annot(Tool::Line | Tool::Arrow) => {
                        p.line_segment([a, b], sw);
                    }
                    Mode::Annot(Tool::Highlight | Tool::Underline | Tool::Strike) => {
                        p.rect_filled(r, 0.0, alpha(col, 0.35));
                    }
                    Mode::Redact => {
                        p.rect_filled(r, 0.0, Color32::from_black_alpha(140));
                    }
                    Mode::EditText | Mode::Annot(Tool::Text) | Mode::PlaceSig => {
                        p.rect_stroke(r, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Middle);
                    }
                    _ => {}
                }
            }
        }
        // Las zonas para tachar, y su barra de «aplicar».
        for (pg, r) in self.redactions.iter().filter(|(pg, _)| shown(*pg)) {
            let sr = self.to_screen(*pg, *r, geo);
            p.rect_filled(sr, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 110));
            p.rect_stroke(sr, 0.0, Stroke::new(1.5, t.red), StrokeKind::Outside);
        }
        // Las medidas.
        let mut segs: Vec<(usize, Pos2, Pos2, bool)> = self.measures.iter().map(|(pg, a, b)| (*pg, *a, *b, false)).collect();
        if let (Some((pg, a)), Some(m)) = (self.measure_from, ui.input(|i| i.pointer.latest_pos())) {
            if let Some(b) = self.page_point(m, geo).filter(|(p2, _)| *p2 == pg).map(|x| x.1) {
                segs.push((pg, a, b, true));
            }
        }
        for (pg, a, b, live) in segs.into_iter().filter(|s| shown(s.0)) {
            let pr = geo.page_rect(pg - 1);
            let (w, h) = self.page_size(pg);
            let sc = |q: Pos2| pos2(pr.left() + q.x * geo.page_w / w, pr.top() + q.y * geo.page_h / h);
            let (sa, sb) = (sc(a), sc(b));
            let stroke = Stroke::new(1.8, if live { t.accent } else { Color32::from_rgb(220, 40, 120) });
            p.line_segment([sa, sb], stroke);
            for q in [sa, sb] {
                p.circle_filled(q, 3.0, stroke.color);
            }
            let label = self.measure_label(a, b);
            let mid = sa + (sb - sa) * 0.5 + vec2(0.0, -12.0);
            let tw = text_w(p, &label, ui_font(lk.size * 0.9)) + 10.0;
            let lr = Rect::from_center_size(mid, vec2(tw, lk.size * 1.5));
            p.rect_filled(lr, 3.0, Color32::from_rgba_unmultiplied(20, 20, 20, 210));
            p.text(lr.center(), Align2::CENTER_CENTER, label, ui_font(lk.size * 0.9), Color32::WHITE);
        }
    }

    /// Lo que mide una línea de la página (1 punto = 1/72 de pulgada), con la escala.
    pub(super) fn measure_label(&self, a: Pos2, b: Pos2) -> String {
        let pts = (b - a).length() as f64;
        let mm = pts / 72.0 * 25.4 * self.scale.max(0.0001) as f64;
        let s = if mm >= 1000.0 {
            format!("{:.2} m", mm / 1000.0)
        } else if mm >= 100.0 {
            format!("{:.1} cm", mm / 10.0)
        } else {
            format!("{mm:.1} mm")
        };
        if crate::i18n::english() { s } else { s.replace('.', ",") }
    }

    /// Un punto de la pantalla, en la página (desde 1) y en sus puntos.
    pub(super) fn page_point(&self, m: Pos2, geo: &Geo) -> Option<(usize, Pos2)> {
        let i = self.page_at(m, geo);
        let pr = geo.page_rect(i);
        if !pr.expand(4.0).contains(m) {
            return None;
        }
        let (w, h) = self.page_size(i + 1);
        Some((i + 1, pos2(((m.x - pr.left()) * w / geo.page_w).clamp(0.0, w), ((m.y - pr.top()) * h / geo.page_h).clamp(0.0, h))))
    }

    /// La anotación que hay en un punto de la pantalla.
    pub(super) fn annot_at(&self, m: Pos2, geo: &Geo, first: usize, last: usize) -> Option<usize> {
        self.annots.iter().enumerate().rev().filter(|(_, a)| a.page > first && a.page <= last + 1).find(|(_, a)| self.pdf_rect(a.page, &a.rect).is_some_and(|r| self.to_screen(a.page, r, geo).contains(m))).map(|(i, _)| i)
    }

    /// El ratón con una herramienta que dibuja (no la de elegir texto).
    /// Devuelve si se ha usado (para no elegir texto a la vez).
    pub(super) fn tool_input(&mut self, ui: &Ui, geo: &Geo, inside: Option<Pos2>) -> bool {
        let draws = match self.mode {
            Mode::Select => false,
            // Resaltar con texto debajo: se elige el texto (y se marca al soltar).
            Mode::Annot(Tool::Highlight | Tool::Underline | Tool::Strike) => {
                let on_text = inside.and_then(|m| self.page_point(m, geo)).is_some_and(|(pg, q)| self.texts.get(&pg).is_some_and(|pt| pt.words.iter().any(|w| w.r.expand(3.0).contains(q))));
                self.drawing.is_some() || !on_text
            }
            _ => true,
        };
        if !draws {
            return false;
        }
        let (pressed, down, released) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));
        let mouse = ui.input(|i| i.pointer.latest_pos());
        if self.mode == Mode::Measure {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if pressed {
                if let Some((pg, q)) = inside.and_then(|m| self.page_point(m, geo)) {
                    match self.measure_from.take() {
                        Some((p0, a)) if p0 == pg => self.measures.push((pg, a, q)),
                        _ => self.measure_from = Some((pg, q)),
                    }
                }
            }
            if self.measure_from.is_some() {
                ui.ctx().request_repaint();
            }
            return true;
        }
        if inside.is_some() || self.drawing.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if pressed && self.typing_box.is_none() {
            if let Some((pg, q)) = inside.and_then(|m| self.page_point(m, geo)) {
                self.drawing = Some(Drawing { page: pg, points: vec![q] });
            }
        } else if down {
            if let (Some(d), Some(m)) = (self.drawing.as_mut(), mouse) {
                let pr = geo.page_rect(d.page - 1);
                let (w, h) = self.geom.get(d.page - 1).map(|g| (g.0.max(1.0), g.1.max(1.0))).unwrap_or((595.0, 595.0 * self.ratio));
                let q = pos2(((m.x - pr.left()) * w / geo.page_w).clamp(0.0, w), ((m.y - pr.top()) * h / geo.page_h).clamp(0.0, h));
                if self.mode == Mode::Annot(Tool::Ink) {
                    if d.points.last().is_none_or(|l| (*l - q).length() > 0.8) {
                        d.points.push(q);
                    }
                } else if d.points.len() < 2 {
                    d.points.push(q);
                } else {
                    *d.points.last_mut().unwrap() = q;
                }
                ui.ctx().request_repaint();
            }
        }
        if released || (!down && self.drawing.is_some()) {
            if let Some(d) = self.drawing.take() {
                let keep = matches!(self.mode, Mode::Annot(Tool::Ink));
                self.commit_drawing(self.mode, d.clone());
                // El trazo se ve hasta que está hecho.
                if keep {
                    self.drawing = None;
                    self.ghosts.push(d);
                }
            }
        }
        true
    }

    /// La caja en la que se está escribiendo (nota, texto o cambio).
    pub(super) fn box_ui(&mut self, ui: &mut Ui, geo: &Geo, first: usize, last: usize, lk: &Look) {
        let Some(mut b) = self.typing_box.take() else { return };
        if b.page <= first || b.page > last + 1 {
            self.typing_box = Some(b);
            return;
        }
        let sr = self.to_screen(b.page, b.r, geo);
        let k = geo.page_w / self.page_size(b.page).0;
        let id = Id::unique(("pdf-box", &self.file));
        let (size, min) = match b.kind {
            BoxKind::Note => (lk.size, vec2(240.0, 110.0)),
            BoxKind::Text => (self.text_size * k, vec2(160.0, self.text_size * k * 1.5)),
            BoxKind::Edit { size } => (size * k, vec2(40.0, size * k * 1.3)),
        };
        let mut area = Rect::from_min_size(sr.min, sr.size().max(min));
        if matches!(b.kind, BoxKind::Edit { .. }) {
            // Hasta el margen de la página: la letra de Cid no es la del PDF.
            let pr = geo.page_rect(b.page - 1);
            area.max.x = area.max.x.max(pr.right() - 20.0 * k);
        }
        let bg = match b.kind {
            BoxKind::Note => Color32::from_rgb(255, 248, 196),
            BoxKind::Edit { .. } => Color32::WHITE,
            BoxKind::Text => Color32::from_rgba_unmultiplied(255, 255, 255, 235),
        };
        ui.painter().rect_filled(area.expand(3.0), 3.0, bg);
        ui.painter().rect_stroke(area.expand(3.0), 3.0, Stroke::new(1.5, lk.t.accent), StrokeKind::Outside);
        let ink = if b.kind == BoxKind::Text { c32(if self.color == COLORS[0] { COLORS[4] } else { self.color }) } else { Color32::BLACK };
        let old = ui.visuals().clone();
        ui.visuals_mut().text_cursor.stroke.color = Color32::BLACK;
        ui.visuals_mut().selection.bg_fill = Color32::from_rgb(170, 200, 255);
        let hint = match b.kind {
            BoxKind::Note => tr("Escribe el comentario (Ctrl+Intro para acabar, Esc para dejarlo)"),
            BoxKind::Text => tr("Escribe (Ctrl+Intro para acabar)"),
            BoxKind::Edit { .. } => tr("El texto nuevo (Ctrl+Intro para cambiarlo)"),
        };
        let te = egui::TextEdit::multiline(&mut b.text).id(id).frame(egui::Frame::NONE).font(FontId::proportional(size)).text_color(ink).desired_width(area.width()).margin(egui::Margin::ZERO).hint_text(hint);
        let r = ui.put(area, te);
        *ui.visuals_mut() = old;
        if std::mem::take(&mut b.fresh) {
            r.request_focus();
            self.typing_box = Some(b);
            return;
        }
        let (enter, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::COMMAND, Key::Enter), i.key_pressed(Key::Escape)));
        if esc {
            return;
        }
        if enter || r.lost_focus() {
            self.commit_box(b);
            return;
        }
        self.typing_box = Some(b);
    }

    pub(super) fn box_has_focus(&self, ctx: &egui::Context) -> bool {
        self.typing_box.is_some() && ctx.memory(|m| m.focused() == Some(Id::unique(("pdf-box", &self.file))))
    }

    /// La barra de abajo cuando hay zonas para tachar, o se mide, o se trabaja.
    pub(super) fn hint_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = &lk.t;
        self.hint_r = None;
        let msg: Option<(String, Vec<(&str, u8)>)> = if let Some(b) = self.busy() {
            Some((b, vec![]))
        } else if !self.redactions.is_empty() {
            let n = self.redactions.len();
            let what = if n == 1 { tr("1 zona para tachar: lo de debajo se borrará del PDF").into_owned() } else { tr(&format!("{n} zonas para tachar: lo de debajo se borrará del PDF")).into_owned() };
            Some((what, vec![("Tachar", 1), ("Quitar las marcas", 2)]))
        } else {
            match self.mode {
                Mode::Redact => Some((tr("Marca las zonas que tachar (arrastra un recuadro)").into_owned(), vec![])),
                Mode::EditText => Some((tr("Pulsa en una línea o arrastra un recuadro para cambiar su texto").into_owned(), vec![])),
                Mode::Measure => Some((format!("{} · {} 1:{}", tr("Pulsa en dos puntos para medir"), tr("escala"), self.scale), vec![("Escala…", 3), ("Borrar las medidas", 4)])),
                Mode::PlaceSig => Some((tr("Arrastra un recuadro donde quieras que se vea la firma (Esc para dejarlo)").into_owned(), vec![])),
                _ => None,
            }
        };
        let Some((text, buttons)) = msg else { return };
        let font = ui_font(lk.size);
        let bw: Vec<f32> = buttons.iter().map(|(l, _)| text_w(ui.painter(), &tr(l), font.clone()) + 24.0).collect();
        let w = text_w(ui.painter(), &text, font.clone()) + bw.iter().sum::<f32>() + 30.0 + bw.len() as f32 * 6.0;
        let h = lk.size * 2.4;
        let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - h), vec2(w.min(rect.width() - 20.0), h));
        self.hint_r = Some(r);
        let p = ui.painter();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), lk.radius + 2.0, Color32::from_black_alpha(60));
        p.rect_filled(r, lk.radius + 2.0, t.raised);
        ui.interact(r, Id::unique(("pdf-hint", &self.file)), Sense::click());
        p.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, &text, font, t.fg);
        let mut x = r.right() - 8.0;
        for ((label, code), w) in buttons.iter().zip(bw).rev() {
            let br = Rect::from_min_size(pos2(x - w, r.top() + 5.0), vec2(w, h - 10.0));
            x -= w + 6.0;
            if crate::widgets::outline_button(ui, br, Id::unique(("pdf-hint-b", &self.file, *code)), label, lk, *code == 1).clicked() {
                match code {
                    1 => self.apply_redactions(),
                    2 => self.redactions.clear(),
                    3 => self.need_scale = true,
                    _ => {
                        self.measures.clear();
                        self.measure_from = None;
                    }
                }
            }
        }
    }

    // ---- los paneles de la barra lateral -------------------------------------------------

    /// Los comentarios (anotaciones) del PDF, para ir a ellos, cambiarlos o quitarlos.
    pub(super) fn comments_ui(&mut self, ui: &mut Ui, list: Rect, lk: &Look) -> bool {
        let t = lk.t.clone();
        let mut clicked = false;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(6.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(list);
        if self.annots.is_empty() {
            child.add_space(16.0);
            child.add(egui::Label::new(egui::RichText::new(tr("No hay comentarios. Pulsa «Anotar» arriba, o elige texto y pulsa con el botón derecho para resaltarlo.")).color(t.muted)).wrap());
            return false;
        }
        let mut go = None;
        let mut delete = None;
        let mut save = None;
        let mut reply = None;
        let sel = self.annot_sel;
        // Las conversaciones: cada comentario con sus respuestas (y las de estas) debajo.
        let ids: HashMap<lopdf::ObjectId, usize> = self.annots.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
        let parent = |i: usize| self.annots[i].reply_to.and_then(|p| ids.get(&p).copied()).filter(|p| *p != i);
        let mut kids: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..self.annots.len() {
            if let Some(p) = parent(i) {
                kids.entry(p).or_default().push(i);
            }
        }
        let thread = |root: usize| {
            let mut out = Vec::new();
            let mut stack: Vec<(usize, usize)> = kids.get(&root).map(|k| k.iter().rev().map(|c| (*c, 1)).collect()).unwrap_or_default();
            while let Some((i, depth)) = stack.pop() {
                if out.len() > 500 || out.iter().any(|(j, _)| *j == i) {
                    break;
                }
                out.push((i, depth));
                if let Some(k) = kids.get(&i) {
                    stack.extend(k.iter().rev().map(|c| (*c, depth + 1)));
                }
            }
            out
        };
        let roots: Vec<(usize, Vec<(usize, usize)>)> = (0..self.annots.len()).filter(|i| parent(*i).is_none()).map(|i| (i, thread(i))).collect();
        egui::ScrollArea::vertical().id_salt(("pdf-comments", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
            let mut page = 0;
            for (i, replies) in &roots {
                let (i, a) = (*i, &self.annots[*i]);
                if a.page != page {
                    page = a.page;
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(tr(&format!("Página {page}"))).color(t.muted).size(lk.size * 0.85));
                }
                let on = sel == Some(i);
                let frame = egui::Frame::new().fill(if on { alpha(t.accent, 0.15) } else { t.surface }).corner_radius(lk.radius).inner_margin(egui::Margin::symmetric(8, 6)).stroke(Stroke::new(1.0, if on { t.accent } else { t.border }));
                let resp = frame
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.5, a.color.map(c32).unwrap_or(t.muted));
                            ui.label(egui::RichText::new(tr(kind_label(&a.kind))).strong().color(t.fg));
                            let who = if a.author.is_empty() { a.date.clone() } else { format!("{} · {}", a.author, a.date) };
                            ui.label(egui::RichText::new(who).color(t.muted).size(lk.size * 0.85));
                        });
                        if on {
                            ui.add(egui::TextEdit::multiline(&mut self.annot_text).desired_rows(3).desired_width(ui.available_width()).hint_text(tr("Comentario")));
                            ui.horizontal(|ui| {
                                if ui.button(tr("Guardar el comentario")).clicked() {
                                    save = Some(i);
                                }
                                if ui.button(tr("Quitar")).clicked() {
                                    delete = Some(i);
                                }
                            });
                        } else if !a.text.trim().is_empty() {
                            let short: String = a.text.chars().take(160).collect();
                            ui.label(egui::RichText::new(short).color(t.fg));
                        }
                        // Las respuestas, sangradas según a cuál contestan.
                        for (j, depth) in replies {
                            let r = &self.annots[*j];
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.add_space(10.0 * *depth as f32);
                                let (bar, _) = ui.allocate_exact_size(vec2(3.0, lk.size * 1.4), Sense::hover());
                                ui.painter().rect_filled(bar, 1.0, alpha(t.accent, 0.5));
                                ui.vertical(|ui| {
                                    let who = if r.author.is_empty() { r.date.clone() } else { format!("{} · {}", r.author, r.date) };
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(who).color(t.muted).size(lk.size * 0.85));
                                        if on && ui.small_button(tr("Quitar")).clicked() {
                                            delete = Some(*j);
                                        }
                                    });
                                    ui.add(egui::Label::new(egui::RichText::new(r.text.as_str()).color(t.fg)).wrap());
                                });
                            });
                        }
                        if on {
                            ui.add_space(4.0);
                            ui.add(egui::TextEdit::multiline(&mut self.reply_text).desired_rows(2).desired_width(ui.available_width()).hint_text(tr("Responder…")));
                            if ui.add_enabled(!self.reply_text.trim().is_empty(), egui::Button::new(tr("Responder"))).clicked() {
                                reply = Some(i);
                            }
                        } else if !replies.is_empty() && replies.len() > 3 {
                            ui.label(egui::RichText::new(tr(&format!("{} respuestas", replies.len()))).color(t.muted).size(lk.size * 0.85));
                        }
                    })
                    .response;
                if !on && ui.interact(resp.rect, Id::unique(("pdf-comment", &self.file, i)), Sense::click()).clicked() {
                    go = Some(i);
                }
                ui.add_space(4.0);
            }
        });
        if let Some(i) = go {
            self.annot_sel = Some(i);
            self.annot_text = self.annots[i].text.clone();
            let a = &self.annots[i];
            let y = self.pdf_rect(a.page, &a.rect).map(|r| r.top());
            self.go = Some((a.page, y));
            self.reveal_only = true;
            clicked = true;
        }
        if let Some(i) = save {
            let text = self.annot_text.clone();
            self.set_annot_text(i, text);
        }
        if let Some(i) = delete {
            self.delete_annot(i);
        }
        if let Some(i) = reply {
            let text = std::mem::take(&mut self.reply_text);
            self.reply_annot(i, text.trim().to_string());
        }
        clicked
    }

    /// Las firmas del PDF: quién, cuándo y si valen; y firmar.
    pub(super) fn sigs_ui(&mut self, ui: &mut Ui, list: Rect, lk: &Look) -> bool {
        let t = lk.t.clone();
        let ctx = ui.ctx().clone();
        self.want_sigs(&ctx);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(6.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(list);
        let mut clicked = false;
        child.add_space(4.0);
        if self.editable && child.add_sized(vec2(child.available_width(), lk.size * 2.0), egui::Button::new(tr("Firmar con certificado…"))).clicked() {
            self.need = Some(Need::SignCert);
            clicked = true;
        }
        child.add_space(8.0);
        let Some(sigs) = self.sigs.clone() else {
            child.label(egui::RichText::new(tr("Comprobando las firmas…")).color(t.muted));
            return clicked;
        };
        if sigs.is_empty() {
            child.add(egui::Label::new(egui::RichText::new(tr("Este PDF no tiene firmas electrónicas.")).color(t.muted)).wrap());
            return clicked;
        }
        let mut go = None;
        egui::ScrollArea::vertical().id_salt(("pdf-sigs", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
            for (i, s) in sigs.iter().enumerate() {
                let (mark, color, state) = match &s.status {
                    crate::pdfsign::Status::Valid if s.whole => ("✔", t.green, tr("Firma válida").into_owned()),
                    crate::pdfsign::Status::Valid => ("✔", t.warn, tr("Firma válida, pero el PDF se ha cambiado después").into_owned()),
                    crate::pdfsign::Status::Broken(e) => ("✖", t.red, e.clone()),
                    crate::pdfsign::Status::Unknown(e) => ("?", t.warn, e.clone()),
                };
                let resp = egui::Frame::new()
                    .fill(t.surface)
                    .corner_radius(lk.radius)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .stroke(Stroke::new(1.0, t.border))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(mark).color(color).strong().size(lk.size * 1.2));
                            ui.label(egui::RichText::new(if s.signer.is_empty() { s.field.clone() } else { s.signer.clone() }).strong().color(t.fg));
                        });
                        ui.label(egui::RichText::new(state).color(color));
                        let mut lines = Vec::new();
                        if !s.date.is_empty() {
                            lines.push(format!("{} {}", tr("Fecha:"), s.date));
                        }
                        if !s.reason.is_empty() {
                            lines.push(format!("{} {}", tr("Motivo:"), s.reason));
                        }
                        if !s.location.is_empty() {
                            lines.push(format!("{} {}", tr("Lugar:"), s.location));
                        }
                        if !s.issuer.is_empty() {
                            lines.push(format!("{} {}", tr("Certificado de:"), s.issuer));
                        }
                        if s.expired {
                            lines.push(tr("El certificado ha caducado").into_owned());
                        }
                        for l in lines {
                            ui.label(egui::RichText::new(l).color(t.muted).size(lk.size * 0.9));
                        }
                    })
                    .response;
                if s.page.is_some() && ui.interact(resp.rect, Id::unique(("pdf-sig", &self.file, i)), Sense::click()).clicked() {
                    go = Some(i);
                }
                ui.add_space(4.0);
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(tr("Cid comprueba que lo firmado no ha cambiado y que la firma es del certificado; no comprueba si la entidad que lo emitió es de confianza ni si está revocado.")).color(t.muted).size(lk.size * 0.85)).wrap());
        });
        if let Some(i) = go {
            let s = &sigs[i];
            if let Some(pg) = s.page {
                let y = s.rect.and_then(|r| self.pdf_rect(pg, &r)).map(|r| r.top());
                self.go = Some((pg, y));
                clicked = true;
            }
        }
        clicked
    }

    /// La fila de botones de ordenar páginas (encima de las miniaturas).
    pub(super) fn organize_bar(&mut self, ui: &mut Ui, r: Rect, lk: &Look) -> bool {
        let h = r.height() - 4.0;
        let mut x = r.left() + 4.0;
        let n = self.chosen_pages().len();
        let items: [(Icon, &str, u8); 6] = [
            (Icon::Undo, "Girar a la izquierda", 0),
            (Icon::Redo, "Girar a la derecha", 1),
            (Icon::Close, "Borrar las páginas elegidas", 2),
            (Icon::Plus, "Insertar una página en blanco detrás", 3),
            (Icon::Folder, "Insertar las páginas de otro PDF detrás…", 4),
            (Icon::Export, "Guardar las páginas elegidas en otro PDF…", 5),
        ];
        let mut clicked = false;
        for (icon, tip, k) in items {
            let br = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(h, h));
            x += h + 2.0;
            let resp = icon_button(ui, br, Id::unique(("pdf-org", &self.file, k)), icon, lk, false, true);
            if resp.clicked() && self.editable {
                clicked = true;
                match k {
                    0 => self.rotate_pages(-90),
                    1 => self.rotate_pages(90),
                    2 => self.delete_pages(),
                    3 => self.insert_blank(),
                    4 => self.ask = Some(PdfAsk::InsertPdf),
                    _ => self.ask = Some(PdfAsk::Extract(self.chosen_pages())),
                }
            }
            resp.on_hover_text(tr(tip));
        }
        if n > 1 {
            ui.painter().text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, tr(&format!("{n} elegidas")), ui_font(lk.size * 0.85), lk.t.muted);
        }
        clicked
    }
}

/// Las herramientas de la barra, con su ayuda.
pub const BAR_ITEMS: [(Mode, &str); 13] = [
    (Mode::Annot(Tool::Highlight), "Resaltar (elige el texto)"),
    (Mode::Annot(Tool::Underline), "Subrayar"),
    (Mode::Annot(Tool::Strike), "Tachar (una raya encima)"),
    (Mode::Annot(Tool::Note), "Nota (un comentario)"),
    (Mode::Annot(Tool::Text), "Texto en la página"),
    (Mode::Annot(Tool::Ink), "Dibujar a mano"),
    (Mode::Annot(Tool::Rect), "Rectángulo"),
    (Mode::Annot(Tool::Ellipse), "Elipse"),
    (Mode::Annot(Tool::Line), "Línea"),
    (Mode::Annot(Tool::Arrow), "Flecha"),
    (Mode::Redact, "Tachar de verdad (borra lo de debajo)"),
    (Mode::EditText, "Editar texto"),
    (Mode::Measure, "Medir"),
];

/// El dibujo de cada herramienta.
pub fn draw_tool(p: &egui::Painter, r: Rect, mode: Mode, fg: Color32, color: Color32) {
    let s = Stroke::new(1.6, fg);
    let (l, rt, t, b, c) = (r.left(), r.right(), r.top(), r.bottom(), r.center());
    let font = FontId::proportional(r.height() * 0.95);
    match mode {
        Mode::Annot(Tool::Highlight) => {
            p.rect_filled(Rect::from_min_max(pos2(l, c.y - r.height() * 0.05), pos2(rt, b)), 1.0, alpha(color, 0.6));
            p.text(pos2(c.x, c.y - r.height() * 0.08), Align2::CENTER_CENTER, "A", font, fg);
        }
        Mode::Annot(Tool::Underline) => {
            p.text(pos2(c.x, c.y - r.height() * 0.1), Align2::CENTER_CENTER, "U", font, fg);
            p.hline(l..=rt, b, Stroke::new(2.0, color));
        }
        Mode::Annot(Tool::Strike) => {
            p.text(c, Align2::CENTER_CENTER, "S", font, fg);
            p.hline(l..=rt, c.y, Stroke::new(2.0, color));
        }
        Mode::Annot(Tool::Note) => {
            p.rect_stroke(r.shrink(1.0), 2.0, s, StrokeKind::Middle);
            for k in 1..=3 {
                let y = t + r.height() * 0.25 * k as f32;
                p.hline((l + 4.0)..=(rt - 4.0), y, Stroke::new(1.2, fg));
            }
        }
        Mode::Annot(Tool::Text) => {
            p.text(c, Align2::CENTER_CENTER, "T", FontId::proportional(r.height() * 1.1), fg);
        }
        Mode::Annot(Tool::Ink) => {
            let pts: Vec<Pos2> = (0..=16).map(|i| {
                let f = i as f32 / 16.0;
                pos2(l + f * r.width(), c.y + (f * 9.0).sin() * r.height() * 0.3)
            }).collect();
            p.line(pts, Stroke::new(1.8, fg));
        }
        Mode::Annot(Tool::Rect) => {
            p.rect_stroke(r.shrink2(vec2(0.0, r.height() * 0.15)), 0.0, s, StrokeKind::Middle);
        }
        Mode::Annot(Tool::Ellipse) => {
            p.add(egui::Shape::ellipse_stroke(c, vec2(r.width() * 0.5, r.height() * 0.36), s));
        }
        Mode::Annot(Tool::Line) => {
            p.line_segment([pos2(l, b), pos2(rt, t)], s);
        }
        Mode::Annot(Tool::Arrow) => {
            p.line_segment([pos2(l, b), pos2(rt, t)], s);
            p.line_segment([pos2(rt, t), pos2(rt - r.width() * 0.45, t)], s);
            p.line_segment([pos2(rt, t), pos2(rt, t + r.height() * 0.45)], s);
        }
        Mode::Redact => {
            p.rect_filled(Rect::from_min_max(pos2(l, c.y - r.height() * 0.22), pos2(rt, c.y + r.height() * 0.22)), 1.0, fg);
        }
        Mode::EditText => {
            p.text(pos2(c.x - r.width() * 0.12, c.y), Align2::CENTER_CENTER, "Ab", FontId::proportional(r.height() * 0.8), fg);
            p.vline(rt - 1.0, t..=b, Stroke::new(1.4, fg));
        }
        Mode::Measure => {
            p.line_segment([pos2(l, b - 2.0), pos2(rt, t + 2.0)], s);
            for k in 0..4 {
                let f = 0.15 + k as f32 * 0.22;
                let q = pos2(l + f * r.width(), b - 2.0 - f * (r.height() - 4.0));
                p.line_segment([q, q + vec2(3.0, 3.0)], Stroke::new(1.2, fg));
            }
        }
        Mode::Select | Mode::PlaceSig => {}
    }
}

/// El programa que lee en voz alta (leyendo de su entrada).
fn speech_command(lang: &str) -> Option<std::process::Command> {
    if cfg!(windows) {
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak([Console]::In.ReadToEnd())"]);
        return Some(c);
    }
    if cfg!(target_os = "macos") {
        return Some(std::process::Command::new("say"));
    }
    let has = |p: &str| std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(p).is_file()));
    if has("espeak-ng") {
        let mut c = std::process::Command::new("espeak-ng");
        c.args(["-v", lang, "--stdin"]);
        return Some(c);
    }
    if has("spd-say") {
        let mut c = std::process::Command::new("spd-say");
        c.args(["-l", lang, "-w", "-e"]);
        return Some(c);
    }
    if has("espeak") {
        let mut c = std::process::Command::new("espeak");
        c.args(["-v", lang, "--stdin"]);
        return Some(c);
    }
    None
}

/// Lo que se recuerda de las páginas elegidas en las miniaturas.
pub type PageSel = BTreeSet<usize>;

/// Lo que habla (lo comparten el lector y el hilo que espera a que acabe).
pub type Speech = Arc<Mutex<Option<std::process::Child>>>;

/// La cola de cambios.
pub type Queue = VecDeque<Op>;
