//! La ventana de imprimir (y la de exportar a PDF): a la izquierda la
//! impresora, las copias, las páginas, el papel, la orientación, la doble
//! cara, el color y el tema; a la derecha, las hojas tal como saldrán.

use crate::app::App;
use crate::i18n::tr;
use crate::print::{Built, Content, Job, PendingPdf, PAPERS};
use crate::theme::{alpha, mix};
use crate::widgets::{button, draw_icon, elide, field, outline_button, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Una página hecha imagen: (vez, página, ancho, imagen).
type PageImg = (u64, usize, u32, Result<egui::ColorImage, String>);

pub struct PrintDlg {
    /// Exportar a PDF (con el texto), no imprimir.
    pub export: bool,
    content: Arc<Content>,
    title: String,
    stem: String,
    dir: PathBuf,
    themes: Vec<String>,
    paper: usize,
    landscape: bool,
    duplex: u8,
    color: bool,
    theme: String,
    copies: String,
    range: String,
    /// Las impresoras; `dest == printers.len()` es «Guardar como PDF».
    printers: Vec<String>,
    dest: usize,
    printers_rx: Option<Receiver<(Vec<String>, Option<String>)>>,
    want_printer: String,
    /// La vez que se está haciendo el PDF (cambia con cada opción que lo cambia).
    gen: u64,
    rx: Option<Receiver<(u64, Result<Built, String>)>>,
    built: Option<(u64, Built)>,
    error: Option<String>,
    tex: HashMap<usize, (u32, TextureHandle)>,
    pending: HashSet<usize>,
    ptx: Sender<PageImg>,
    prx: Receiver<PageImg>,
    /// El gris de las imágenes ya hechas (si cambia, se rehacen).
    tex_gray: bool,
    scroll: f32,
    /// La lista desplegada: 0 impresora, 1 papel, 2 doble cara, 3 tema.
    open: Option<u8>,
    list_scroll: f32,
    /// Los PDF de paso hechos aquí (se borran al cerrar, salvo el que se guarda).
    files: Vec<PathBuf>,
}

impl Drop for PrintDlg {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
        // La carpeta, si se ha quedado vacía (si no, aún la usa quien imprime).
        let _ = std::fs::remove_dir(crate::print::work_dir());
    }
}

impl PrintDlg {
    pub fn list_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close_list(&mut self) {
        self.open = None;
    }

    fn is_pdf(&self) -> bool {
        self.export || self.dest >= self.printers.len()
    }

    /// Las opciones que cambian el PDF (lo que no viene ya en páginas).
    fn rebuild(&mut self, app: &App) {
        // Las hojas de antes se siguen viendo hasta que llegan las nuevas.
        self.gen += 1;
        self.error = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let gen = self.gen;
        let content = self.content.clone();
        let title = self.title.clone();
        let st = app.print_style(PAPERS[self.paper].name.to_string(), self.landscape, self.color || self.export, &self.theme);
        let ctx = app.ctx.clone();
        std::thread::spawn(move || {
            let r = crate::print::build(&content, &title, &st, gen);
            let _ = tx.send((gen, r));
            ctx.request_repaint();
        });
    }

    fn sheet(&self) -> (f32, f32) {
        crate::print::sheet_pt(self.paper, self.landscape)
    }

    /// Las páginas elegidas (desde 1).
    fn pages(&self) -> Result<Vec<usize>, String> {
        let n = self.built.as_ref().map(|(_, b)| b.sizes.len()).unwrap_or(0);
        crate::print::parse_range(&self.range, n)
    }
}

/// Un desplegable cerrado: el valor y la flecha.
fn drop_button(ui: &mut Ui, lk: &Look, r: Rect, id: Id, text: &str, open: bool) -> bool {
    let t = &lk.t;
    let resp = ui.interact(r, id, Sense::click());
    let rad = lk.radius.min(r.height() * 0.5);
    ui.painter().rect_filled(r, rad, if resp.hovered() { mix(t.surface, t.raised, 0.7) } else { t.surface });
    ui.painter().rect_stroke(r, rad, Stroke::new(if open { 1.5 } else { 1.0 }, if open { t.accent } else { t.border }), StrokeKind::Inside);
    let text = elide(ui.painter(), text, ui_font(lk.size), r.width() - 40.0);
    ui.painter().text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, text, ui_font(lk.size), t.fg);
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y + 1.0), vec2(lk.size * 0.7, lk.size * 0.7)), Icon::ChevronDown, t.muted, t.muted);
    resp.clicked()
}

/// Botones juntos, uno encendido. Devuelve el pulsado.
fn segments(ui: &mut Ui, lk: &Look, r: Rect, id: Id, labels: &[&str], sel: usize) -> Option<usize> {
    let w = (r.width() - 4.0 * (labels.len() - 1) as f32) / labels.len() as f32;
    let mut out = None;
    for (k, l) in labels.iter().enumerate() {
        let b = Rect::from_min_size(pos2(r.left() + k as f32 * (w + 4.0), r.top()), vec2(w, r.height()));
        if button(ui, b, id.with(k), l, lk, true, k == sel).clicked() && k != sel {
            out = Some(k);
        }
    }
    out
}

/// La lista abierta, encima de todo. `Some(Some(i))`: elegido; `Some(None)`: se cierra.
fn drop_list(ui: &mut Ui, lk: &Look, under: Rect, full: Rect, id: Id, items: &[String], sel: usize, scroll: &mut f32) -> Option<Option<usize>> {
    let t = &lk.t;
    let row = (lk.size * 2.1).round();
    let max_h = (full.bottom() - under.bottom() - 16.0).clamp(row * 3.0, row * 12.0);
    let h = (items.len() as f32 * row + 8.0).min(max_h);
    let r = Rect::from_min_size(pos2(under.left(), under.bottom() + 4.0), vec2(under.width(), h));
    let resp = ui.interact(r, id.with("list"), Sense::click());
    let p = ui.painter().clone();
    p.rect_filled(r.translate(vec2(0.0, 3.0)), lk.radius, alpha(Color32::BLACK, 0.25));
    p.rect_filled(r, lk.radius, t.surface);
    p.rect_stroke(r, lk.radius, Stroke::new(1.0, t.border), StrokeKind::Inside);
    let content = items.len() as f32 * row + 8.0;
    // Con el ratón en cualquier parte de la lista (también sobre un tema).
    let _ = resp;
    if ui.rect_contains_pointer(r) {
        *scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    *scroll = scroll.clamp(0.0, (content - h).max(0.0));
    let clip = p.with_clip_rect(r.shrink(2.0));
    let mut out = None;
    for (i, it) in items.iter().enumerate() {
        let y = r.top() + 4.0 + i as f32 * row - *scroll;
        if y + row < r.top() || y > r.bottom() {
            continue;
        }
        let rr = Rect::from_min_size(pos2(r.left() + 4.0, y), vec2(r.width() - 8.0, row));
        let ri = ui.interact(rr.intersect(r), id.with(("it", i)), Sense::click());
        if i == sel {
            clip.rect_filled(rr, lk.radius.min(6.0), alpha(t.accent, 0.18));
        } else if ri.hovered() {
            clip.rect_filled(rr, lk.radius.min(6.0), t.raised);
        }
        clip.text(rr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, it, if i == sel { ui_bold(lk.size) } else { ui_font(lk.size) }, t.fg);
        if ri.clicked() {
            out = Some(Some(i));
        }
    }
    // Un clic fuera la cierra.
    if out.is_none() && ui.input(|i| i.pointer.any_click()) && !ui.rect_contains_pointer(r) && !ui.rect_contains_pointer(under) {
        out = Some(None);
    }
    out
}

impl App {
    /// Abre la ventana de imprimir (o la de exportar a PDF) de la pestaña activa.
    pub fn open_print(&mut self, export: bool) {
        let (content, title, stem, dir) = match self.print_content() {
            Ok(c) => c,
            Err(e) => {
                self.say(e, true);
                return;
            }
        };
        let mut themes: Vec<String> = crate::theme::all().iter().map(|t| t.name.to_string()).collect();
        themes.dedup();
        let theme = if themes.contains(&self.settings.print_theme) { self.settings.print_theme.clone() } else { "White".into() };
        let printers_rx = if export {
            None
        } else {
            let (tx, rx) = channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::print::printers());
                ctx.request_repaint();
            });
            Some(rx)
        };
        let (ptx, prx) = channel();
        let mut files = Vec::new();
        if let Content::Fixed(p) = &content {
            // La copia con lo rellenado de un PDF es de paso.
            if p.starts_with(crate::print::work_dir()) {
                files.push(p.clone());
            }
        }
        let mut dlg = PrintDlg {
            export,
            content: Arc::new(content),
            title,
            stem,
            dir,
            themes,
            paper: crate::print::paper_index(&self.settings.print_paper),
            landscape: self.settings.print_landscape,
            duplex: self.settings.print_duplex.min(2),
            color: self.settings.print_color,
            theme,
            copies: "1".into(),
            range: String::new(),
            printers: vec![],
            dest: 0,
            printers_rx,
            want_printer: self.settings.printer.clone(),
            gen: 0,
            rx: None,
            built: None,
            error: None,
            tex: HashMap::new(),
            pending: HashSet::new(),
            ptx,
            prx,
            tex_gray: false,
            scroll: 0.0,
            open: None,
            list_scroll: 0.0,
            files,
        };
        dlg.rebuild(self);
        self.dialog = Some(crate::dialogs::Dialog::Print(Box::new(dlg)));
    }

    /// Guarda lo elegido para la próxima vez.
    fn remember_print(&mut self, d: &PrintDlg) {
        let s = &mut self.settings;
        s.print_paper = PAPERS[d.paper].name.to_string();
        s.print_landscape = d.landscape;
        s.print_theme = d.theme.clone();
        if !d.export {
            s.print_duplex = d.duplex;
            s.print_color = d.color;
            if let Some(p) = d.printers.get(d.dest) {
                s.printer = p.clone();
            }
        }
        s.save();
    }

    /// La ventana. Devuelve si hay que cerrarla.
    #[allow(clippy::too_many_arguments)]
    pub fn print_ui(&mut self, ui: &mut Ui, full: Rect, d: &mut PrintDlg, lk: &Look, id: Id, enter: bool, bh: f32) -> bool {
        let t = lk.t.clone();
        let s = lk.size;
        let fixed = d.content.fixed();
        // Lo que llega de los hilos: las impresoras, el PDF y las páginas.
        if let Some((list, def)) = d.printers_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            d.printers_rx = None;
            d.dest = list.iter().position(|p| *p == d.want_printer).or_else(|| def.and_then(|n| list.iter().position(|p| *p == n))).unwrap_or(0);
            d.printers = list;
            if d.printers.is_empty() {
                d.dest = 0;
            }
        }
        if let Some((gen, r)) = d.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if gen == d.gen {
                d.rx = None;
                match r {
                    Ok(b) => {
                        if b.pdf.starts_with(crate::print::work_dir()) && !d.files.contains(&b.pdf) {
                            d.files.push(b.pdf.clone());
                        }
                        // Los de antes ya no sirven.
                        if let Some((_, old)) = &d.built {
                            if old.pdf != b.pdf && old.pdf.starts_with(crate::print::work_dir()) && !matches!(&*d.content, Content::Fixed(p) if *p == old.pdf) {
                                let _ = std::fs::remove_file(&old.pdf);
                                d.files.retain(|f| *f != old.pdf);
                            }
                        }
                        d.built = Some((gen, b));
                        d.tex.clear();
                        d.pending.clear();
                    }
                    Err(e) => {
                        d.error = Some(e);
                        d.built = None;
                    }
                }
            }
        }
        let shown = d.built.as_ref().map(|(g, _)| *g);
        while let Ok((gen, n, w, img)) = d.prx.try_recv() {
            if Some(gen) != shown {
                continue;
            }
            d.pending.remove(&n);
            if let Ok(img) = img {
                let tex = ui.ctx().load_texture(format!("cid-print-{gen}-{n}"), img, egui::TextureOptions::LINEAR);
                d.tex.insert(n, (w, tex));
            }
        }
        let gray = !d.export && !d.color;
        if gray != d.tex_gray {
            d.tex_gray = gray;
            d.tex.clear();
            d.pending.clear();
        }

        let title = if d.export { "Exportar a PDF" } else { "Imprimir" };
        let rect = crate::dialogs::dialog_frame(ui, full, vec2(1120.0, 760.0), lk, id, title);
        let fh = (s * 2.4).round();
        let x0 = rect.left() + 26.0;
        let lw = 300.0f32.min(rect.width() * 0.4);
        let mut y = rect.top() + 62.0;
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x0, y), Align2::LEFT_TOP, tr(text), ui_font(s * 0.92), t.muted);
        };
        let lh = s * 1.5;
        let mut anchors: [Rect; 4] = [Rect::NOTHING; 4];
        let mut changed = false;

        // La impresora (o guardar como PDF).
        if !d.export {
            label(ui, y, "Impresora");
            y += lh;
            let r = Rect::from_min_size(pos2(x0, y), vec2(lw, fh));
            let name = if d.printers_rx.is_some() {
                tr("Buscando impresoras…").into_owned()
            } else {
                d.printers.get(d.dest).cloned().unwrap_or_else(|| tr("Guardar como PDF").into_owned())
            };
            if drop_button(ui, lk, r, id.with("pr-dest"), &name, d.open == Some(0)) {
                d.open = if d.open == Some(0) { None } else { Some(0) };
                d.list_scroll = 0.0;
            }
            anchors[0] = r;
            y += fh + 14.0;
            // Copias y páginas.
            label(ui, y, "Copias");
            ui.painter().text(pos2(x0 + 100.0, y), Align2::LEFT_TOP, tr("Páginas"), ui_font(s * 0.92), t.muted);
            y += lh;
            if d.is_pdf() {
                ui.painter().text(pos2(x0 + 10.0, y + fh * 0.5), Align2::LEFT_CENTER, "1", ui_font(s), t.muted);
            } else {
                field(ui, Rect::from_min_size(pos2(x0, y), vec2(86.0, fh)), id.with("pr-copies"), &mut d.copies, "1", lk, false);
                d.copies.retain(|c| c.is_ascii_digit());
            }
            field(ui, Rect::from_min_size(pos2(x0 + 100.0, y), vec2(lw - 100.0, fh)), id.with("pr-range"), &mut d.range, "Todas (o 1-3, 5)", lk, false);
            y += fh + 14.0;
        } else {
            label(ui, y, "Páginas");
            y += lh;
            field(ui, Rect::from_min_size(pos2(x0, y), vec2(lw, fh)), id.with("pr-range"), &mut d.range, "Todas (o 1-3, 5)", lk, false);
            y += fh + 14.0;
        }

        // El papel y la orientación (lo que ya viene en páginas se ajusta a la hoja).
        if !(fixed && d.export) {
            label(ui, y, "Papel");
            y += lh;
            let r = Rect::from_min_size(pos2(x0, y), vec2(lw, fh));
            let p = &PAPERS[d.paper];
            let text = format!("{} · {} × {} mm", tr(p.name), p.w.round(), p.h.round());
            if drop_button(ui, lk, r, id.with("pr-paper"), &text, d.open == Some(1)) {
                d.open = if d.open == Some(1) { None } else { Some(1) };
                d.list_scroll = 0.0;
            }
            anchors[1] = r;
            y += fh + 14.0;
            label(ui, y, "Orientación");
            y += lh;
            if let Some(k) = segments(ui, lk, Rect::from_min_size(pos2(x0, y), vec2(lw, fh)), id.with("pr-orient"), &["Vertical", "Horizontal"], d.landscape as usize) {
                d.landscape = k == 1;
                changed = !fixed;
            }
            y += fh + 14.0;
        }

        if !d.export {
            label(ui, y, "Doble cara");
            y += lh;
            let r = Rect::from_min_size(pos2(x0, y), vec2(lw, fh));
            let names = duplex_names();
            if drop_button(ui, lk, r, id.with("pr-duplex"), &names[d.duplex as usize], d.open == Some(2)) {
                d.open = if d.open == Some(2) { None } else { Some(2) };
                d.list_scroll = 0.0;
            }
            anchors[2] = r;
            y += fh + 14.0;
            label(ui, y, "Color");
            y += lh;
            if let Some(k) = segments(ui, lk, Rect::from_min_size(pos2(x0, y), vec2(lw, fh)), id.with("pr-color"), &["Color", "Blanco y negro"], (!d.color) as usize) {
                d.color = k == 0;
                changed = !fixed;
            }
            y += fh + 14.0;
        }

        // El tema con el que se pinta (el código, Markdown, las notas…).
        if !fixed {
            label(ui, y, "Tema de impresión");
            y += lh;
            let r = Rect::from_min_size(pos2(x0, y), vec2(lw, fh));
            let shown = if d.theme == "White" { format!("White ({})", tr("fondo blanco")) } else { d.theme.clone() };
            if drop_button(ui, lk, r, id.with("pr-theme"), &shown, d.open == Some(3)) {
                d.open = if d.open == Some(3) { None } else { Some(3) };
                d.list_scroll = d.themes.iter().position(|n| *n == d.theme).map(|i| (i as f32 - 3.0).max(0.0) * (s * 2.1).round()).unwrap_or(0.0);
            }
            anchors[3] = r;
            y += fh + 14.0;
        }

        // Una explicación de lo que va a salir.
        let note = match &*d.content {
            Content::Fixed(_) | Content::Word(_) if d.export => "El documento ya viene en páginas: se guarda tal cual, con su texto.",
            Content::Fixed(_) | Content::Word(_) => "El documento ya viene en páginas: cada una se ajusta a la hoja.",
            Content::Code { .. } => "El código sale con los números de línea y las líneas largas ajustadas.",
            _ if d.export => "Como en la vista previa, con el texto (se puede buscar y copiar).",
            _ => "Como en la vista previa, con los colores del tema elegido.",
        };
        let mut job = egui::text::LayoutJob::simple(tr(note).into_owned(), ui_font(s * 0.9), t.muted, lw);
        job.wrap.max_rows = 4;
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(x0, y), g, t.muted);
        #[cfg(windows)]
        if !d.export && !d.is_pdf() {
            let g = ui.painter().layout(tr("En Windows, el papel, la doble cara y el color los pone la impresora.").into_owned(), ui_font(s * 0.85), t.muted, lw);
            ui.painter().galley(pos2(x0, y + s * 4.2), g, t.muted);
        }

        // Los botones.
        let pages = d.pages();
        let ready = d.built.is_some() && d.rx.is_none() && pages.is_ok();
        let yb = rect.bottom() - 24.0 - bh;
        let main_label = if d.export {
            "Exportar…"
        } else if d.is_pdf() {
            "Guardar PDF…"
        } else {
            "Imprimir"
        };
        let ok = Rect::from_min_size(pos2(x0 + lw - 140.0, yb), vec2(140.0, bh));
        let cancel = Rect::from_min_size(pos2(ok.left() - 120.0, yb), vec2(110.0, bh));
        if let Err(e) = &pages {
            if d.built.is_some() {
                let g = ui.painter().layout(e.clone(), ui_font(s * 0.88), t.red, lw);
                ui.painter().galley(pos2(x0, yb - g.size().y - 10.0), g, t.red);
            }
        }
        if outline_button(ui, cancel, id.with("pr-cancel"), "Cancelar", lk, false).clicked() {
            return true;
        }
        let go = if ready {
            outline_button(ui, ok, id.with("pr-ok"), main_label, lk, true).clicked() || (enter && d.open.is_none())
        } else {
            button(ui, ok, id.with("pr-ok"), main_label, lk, false, false);
            false
        };

        // Las hojas.
        let area = Rect::from_min_max(pos2(x0 + lw + 28.0, rect.top() + 56.0), pos2(rect.right() - 20.0, rect.bottom() - 20.0));
        self.sheets_ui(ui, d, area, lk, id);

        // La lista abierta, encima de todo.
        if let Some(which) = d.open {
            let (items, sel): (Vec<String>, usize) = match which {
                0 => {
                    let mut v = d.printers.clone();
                    v.push(tr("Guardar como PDF").into_owned());
                    (v, d.dest)
                }
                1 => (PAPERS.iter().map(|p| format!("{} · {} × {} mm", tr(p.name), p.w.round(), p.h.round())).collect(), d.paper),
                2 => (duplex_names(), d.duplex as usize),
                _ => (d.themes.iter().map(|n| if n == "White" { format!("White ({})", tr("fondo blanco")) } else { n.clone() }).collect(), d.themes.iter().position(|n| *n == d.theme).unwrap_or(0)),
            };
            match drop_list(ui, lk, anchors[which as usize], full, id.with(("pr-list", which)), &items, sel, &mut d.list_scroll) {
                Some(Some(i)) => {
                    match which {
                        0 => d.dest = i,
                        1 => {
                            changed = !fixed && i != d.paper;
                            d.paper = i;
                        }
                        2 => d.duplex = i as u8,
                        _ => {
                            changed = d.themes[i] != d.theme;
                            d.theme = d.themes[i].clone();
                        }
                    }
                    d.open = None;
                }
                Some(None) => d.open = None,
                None => {}
            }
        }
        if changed {
            d.rebuild(self);
        }

        if go {
            let Some((_, b)) = d.built.clone() else { return false };
            let pages = pages.unwrap_or_default();
            self.remember_print(d);
            // El PDF hecho aquí es de paso: ahora lo borra quien lo usa.
            let temp = d.files.contains(&b.pdf);
            d.files.retain(|f| *f != b.pdf);
            if d.is_pdf() {
                // En blanco y negro, o en otro papel, lo que ya venía en páginas se guarda hecho imagen (como saldría).
                let sheet = d.sheet();
                let other_paper = b.sizes.iter().any(|&(w, h)| (w - sheet.0).abs() > sheet.0 * 0.03 || (h - sheet.1).abs() > sheet.1 * 0.03);
                let raster = (fixed && !d.export && (!d.color || other_paper)).then_some((sheet, !d.color));
                let all = pages.len() == b.sizes.len();
                let pending = PendingPdf { pdf: b.pdf, pages: if all { vec![] } else { pages }, raster, temp };
                let (dir, stem) = (d.dir.clone(), d.stem.clone());
                self.ask_pdf_name(pending, dir, &stem);
                return true;
            }
            let job = Job {
                printer: d.printers.get(d.dest).cloned().unwrap_or_default(),
                copies: d.copies.parse().unwrap_or(1).clamp(1, 999),
                pages: if pages.len() == b.sizes.len() { vec![] } else { pages },
                paper: d.paper,
                landscape: d.landscape,
                duplex: d.duplex,
                color: d.color,
                fit: fixed,
            };
            self.print_job(b.pdf, temp, job);
            return true;
        }
        false
    }

    /// Las hojas tal como saldrán, una detrás de otra (con la rueda se pasa).
    fn sheets_ui(&mut self, ui: &mut Ui, d: &mut PrintDlg, area: Rect, lk: &Look, id: Id) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(area);
        p.rect_filled(area, lk.radius, mix(t.bg, t.surface, 0.3));
        let Some((gen, b)) = d.built.clone() else {
            let (msg, color) = match &d.error {
                Some(e) => (e.clone(), t.red),
                None => (tr("Preparando la vista previa…").into_owned(), t.muted),
            };
            let g = p.layout(msg, ui_font(s), color, area.width() - 60.0);
            p.galley(area.center() - g.size() * 0.5, g, color);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        let pages = d.pages().unwrap_or_else(|_| (1..=b.sizes.len()).collect());
        let sheet = if d.content.fixed() && d.export { None } else { Some(d.sheet()) };
        // La hoja cabe entera de alto; si caben dos (o más) de ancho, van en fila.
        let pad = 22.0;
        let cap = s * 1.6;
        let aspect = |n: usize| -> f32 {
            match sheet {
                Some((w, h)) => h / w,
                None => b.sizes.get(n - 1).map(|(w, h)| h / w.max(1.0)).unwrap_or(1.414),
            }
        };
        let sh = (area.height() - pad * 2.0 - cap).max(80.0);
        let sw = (sh / aspect(pages.first().copied().unwrap_or(1))).min(area.width() - pad * 2.0);
        let cols = ((area.width() - pad) / (sw + pad)).floor().max(1.0) as usize;
        let row_h = sh + cap + pad;
        let rows = pages.len().div_ceil(cols);
        let total = rows as f32 * row_h + pad;
        let resp = ui.interact(area, id.with("pr-sheets"), Sense::hover());
        if resp.hovered() && d.open.is_none() {
            d.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        d.scroll = d.scroll.clamp(0.0, (total - area.height()).max(0.0));
        let ppp = ui.ctx().pixels_per_point();
        let x_start = area.left() + (area.width() - (cols as f32 * (sw + pad) - pad)) * 0.5;
        let mut want = Vec::new();
        for (k, &n) in pages.iter().enumerate() {
            let (row, col) = (k / cols, k % cols);
            let top = area.top() + pad + row as f32 * row_h - d.scroll;
            if top > area.bottom() || top + row_h < area.top() {
                continue;
            }
            let a = aspect(n);
            let (w, h) = if a * sw <= sh { (sw, sw * a) } else { (sh / a, sh) };
            let r = Rect::from_min_size(pos2(x_start + col as f32 * (sw + pad) + (sw - w) * 0.5, top + (sh - h) * 0.5), vec2(w, h));
            // El papel, con su sombra.
            let paper_color = Color32::WHITE;
            p.rect_filled(r.translate(vec2(0.0, 3.0)), 2.0, alpha(Color32::BLACK, 0.22));
            p.rect_filled(r, 2.0, paper_color);
            // La página, ajustada a la hoja.
            let (pw, ph) = b.sizes.get(n - 1).copied().unwrap_or((1.0, 1.0));
            let k2 = (r.width() / pw.max(1.0)).min(r.height() / ph.max(1.0));
            let pr = Rect::from_center_size(r.center(), vec2(pw * k2, ph * k2));
            let need = ((pr.width() * ppp) / 64.0).ceil() as u32 * 64;
            match d.tex.get(&n) {
                Some((tw, tex)) => {
                    p.image(tex.id(), pr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    if *tw < need * 3 / 4 {
                        want.push((n, need));
                    }
                }
                None => {
                    p.text(pr.center(), Align2::CENTER_CENTER, "…", ui_font(s * 1.4), Color32::GRAY);
                    want.push((n, need));
                }
            }
            p.rect_stroke(r, 2.0, Stroke::new(1.0, alpha(Color32::BLACK, 0.18)), StrokeKind::Outside);
            // Debajo: qué hoja es (y qué cara, a doble cara).
            let caption = if !d.export && d.duplex > 0 {
                format!("{} {} · {} · {} {n}", tr("Hoja"), k / 2 + 1, tr(if k % 2 == 0 { "cara" } else { "dorso" }), tr("pág."))
            } else {
                format!("{} {n} / {}", tr("Página"), b.sizes.len())
            };
            p.text(pos2(r.center().x, top + sh + 6.0), Align2::CENTER_TOP, caption, ui_font(s * 0.85), t.muted);
        }
        if d.rx.is_some() {
            let w = text_w(&p, &tr("Actualizando…"), ui_font(s * 0.9)) + 20.0;
            let r = Rect::from_min_size(pos2(area.right() - w - 10.0, area.top() + 10.0), vec2(w, s * 1.8));
            p.rect_filled(r, lk.radius, t.surface);
            p.text(r.center(), Align2::CENTER_CENTER, tr("Actualizando…"), ui_font(s * 0.9), t.muted);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Las que faltan, en otro hilo (unas pocas a la vez).
        let gray = d.tex_gray;
        for (n, w) in want {
            if d.pending.len() >= 4 || !d.pending.insert(n) {
                continue;
            }
            let (tx, pdf, ctx) = (d.ptx.clone(), b.pdf.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let img = crate::pdf::render_page(&pdf, n, w.clamp(64, 2400)).map(|mut img| {
                    if gray {
                        for px in img.pixels_mut() {
                            let l = crate::print::gray_of(*px);
                            *px = Color32::from_rgb(l, l, l);
                        }
                    }
                    img
                });
                let _ = tx.send((gen, n, w, img));
                ctx.request_repaint();
            });
        }
        if !d.pending.is_empty() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
        // La barra para desplazarse, si no caben.
        if total > area.height() {
            let track = Rect::from_min_max(pos2(area.right() - 8.0, area.top() + 4.0), pos2(area.right() - 3.0, area.bottom() - 4.0));
            let hh = (track.height() * area.height() / total).max(30.0);
            let ty = track.top() + (track.height() - hh) * (d.scroll / (total - area.height()).max(1.0));
            p.rect_filled(Rect::from_min_size(pos2(track.left(), ty), vec2(track.width(), hh)), 3.0, t.border);
        }
    }
}

fn duplex_names() -> Vec<String> {
    ["Una cara", "Doble cara (borde largo)", "Doble cara (borde corto)"].iter().map(|n| tr(n).into_owned()).collect()
}
