//! El diálogo de abrir archivo, abrir carpeta y guardar como: los lugares a
//! la izquierda (inicio, documentos, el proyecto, las carpetas recientes), la
//! ruta que se puede escribir, un filtro que criba según se teclea, y la
//! lista con tamaño y fecha, que se ordena pulsando las cabeceras. Con las
//! flechas y Enter se maneja sin ratón; Ctrl+clic elige varios ficheros.

use crate::app::{Action, App};
use crate::dialogs::{dialog_frame, expand_home, Dialog, FileMode};
use crate::pdftools::{PdfPick, PdfSave};
use crate::i18n::tr;
use crate::theme::mix;
use crate::widgets::{checkbox, draw_icon, elide, field, icon_button, outline_button, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Id, Key, Rect, Sense, Stroke, StrokeKind, Ui};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

struct Entry {
    name: String,
    dir: bool,
    size: u64,
    mtime: Option<SystemTime>,
}

pub struct FileDialog {
    pub mode: FileMode,
    pub dir: PathBuf,
    path_text: String,
    loaded: Option<PathBuf>,
    entries: Vec<Entry>,
    name: String,
    sel: Option<usize>,
    picked: BTreeSet<String>,
    scroll: f32,
    first: bool,
    filter: String,
    hidden: bool,
    sort: (u8, bool),
    reveal: bool,
}

pub enum Outcome {
    Stay,
    Close,
    /// Se ha puesto otro diálogo en su lugar (¿sustituir el fichero?).
    Replaced,
}

impl FileDialog {
    pub fn new(mode: FileMode, dir: PathBuf, name: String) -> Self {
        Self {
            mode,
            path_text: dir.to_string_lossy().into_owned(),
            dir,
            loaded: None,
            entries: vec![],
            name,
            sel: None,
            picked: BTreeSet::new(),
            scroll: 0.0,
            first: true,
            filter: String::new(),
            hidden: false,
            sort: (0, false),
            reveal: false,
        }
    }
}

fn read_entries(dir: &Path, only_dirs: bool) -> Vec<Entry> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let meta = std::fs::metadata(e.path()).ok();
                    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                    (is_dir || !only_dirs).then(|| Entry {
                        name: e.file_name().to_string_lossy().into_owned(),
                        dir: is_dir,
                        size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                        mtime: meta.and_then(|m| m.modified().ok()),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn size_text(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1_000..=999_999 => format!("{:.1} kB", n as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
    }
}

/// Hace cuánto se cambió; si hace mucho, la fecha.
fn when_text(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let secs = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => tr("ahora mismo").into_owned(),
        60..=3599 => tr(&format!("hace {} min", secs / 60)).into_owned(),
        3600..=86_399 => tr(&format!("hace {} h", secs / 3600)).into_owned(),
        86_400..=172_799 => tr("ayer").into_owned(),
        172_800..=604_799 => tr(&format!("hace {} días", secs / 86_400)).into_owned(),
        _ => {
            // La fecha, del algoritmo de los días civiles.
            let days = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
            let z = days + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z.rem_euclid(146_097);
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
            format!("{d:02}/{m:02}/{y}")
        }
    }
}

fn places(root: &Path, recent: &[String]) -> Vec<(String, PathBuf, bool)> {
    let mut out = Vec::new();
    if let Some(home) = crate::sys::home() {
        out.push((tr("Inicio").into_owned(), home.clone(), false));
        for (label, names) in [("Escritorio", ["Escritorio", "Desktop"]), ("Documentos", ["Documentos", "Documents"]), ("Descargas", ["Descargas", "Downloads"])] {
            if let Some(p) = names.iter().map(|n| home.join(n)).find(|p| p.is_dir()) {
                out.push((tr(label).into_owned(), p, false));
            }
        }
    }
    out.push((tr("Proyecto").into_owned(), root.to_path_buf(), false));
    if cfg!(windows) {
        // Las unidades, en lugar de la raíz.
        for l in 'A'..='Z' {
            let p = PathBuf::from(format!("{l}:\\"));
            if p.is_dir() {
                out.push((format!("{l}:"), p, false));
            }
        }
    } else {
        out.push(("/".to_string(), PathBuf::from("/"), false));
    }
    for r in recent.iter().take(6) {
        let p = PathBuf::from(r);
        if p.is_dir() && p != root {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.clone());
            out.push((name, p, true));
        }
    }
    out
}

impl App {
    pub fn file_dialog_ui(&mut self, ui: &mut Ui, full: Rect, fd: &mut FileDialog, lk: &Look, id: Id, enter: bool, bh: f32) -> Outcome {
        let t = lk.t.clone();
        let s = lk.size;
        let title = match fd.mode {
            FileMode::OpenFile => "Abrir archivo",
            FileMode::AgentAttach => "Adjuntar a la conversación (Ctrl+clic para varios)",
            FileMode::OpenFolder => "Abrir carpeta",
            FileMode::SaveAs { .. } => "Guardar como",
            FileMode::Export(crate::print::Export::Html) => "Exportar a HTML",
            FileMode::Export(crate::print::Export::Markdown) => "Exportar a Markdown",
            FileMode::Export(crate::print::Export::FromPdf(_)) => "Exportar el PDF",
            FileMode::Export(_) => "Exportar a PDF",
            FileMode::Image => "Insertar una imagen",
            FileMode::Signature => "La imagen de tu firma (PNG o JPG)",
            FileMode::ImportNotes => "Importar a las notas (Markdown, HTML, Word, OpenDocument o PDF)",
            FileMode::PdfPick(PdfPick::Insert) => "Los PDF que meter (Ctrl+clic para varios)",
            FileMode::PdfPick(PdfPick::Image) => "La imagen que poner en la página",
            FileMode::PdfPick(PdfPick::Data) => "Los datos del formulario (XFDF o FDF)",
            FileMode::PdfPick(PdfPick::Compare) => "El PDF con el que comparar",
            FileMode::PdfPick(PdfPick::Cert) => "El certificado (.p12 o .pfx)",
            FileMode::PdfPick(PdfPick::Combine) => "Los PDF que juntar detrás de este (Ctrl+clic para varios)",
            FileMode::PdfPick(PdfPick::Attach) => "El fichero que adjuntar al PDF",
            FileMode::PdfSave(PdfSave::Extract) => "Guardar las páginas en otro PDF",
            FileMode::PdfSave(PdfSave::Data) => "Exportar los datos del formulario (.xfdf o .fdf)",
            FileMode::PdfSave(PdfSave::Combine) => "Guardar los PDF juntos",
            FileMode::PdfSave(PdfSave::Attachment) => "Guardar el adjunto",
        };
        let size = vec2(920.0f32.min(full.width() - 40.0), 640.0f32.min(full.height() - 40.0));
        let rect = dialog_frame(ui, full, size, lk, id, title);
        let fh = (s * 2.5).round();
        if fd.loaded.as_ref() != Some(&fd.dir) {
            fd.entries = read_entries(&fd.dir, fd.mode == FileMode::OpenFolder);
            fd.loaded = Some(fd.dir.clone());
            fd.path_text = fd.dir.to_string_lossy().into_owned();
            fd.sel = None;
            fd.picked.clear();
            fd.scroll = 0.0;
            fd.filter.clear();
        }
        let mut go: Option<PathBuf> = None;
        let mut accept: Vec<PathBuf> = Vec::new();
        let mut close = false;

        // Arriba: subir, la ruta y el filtro.
        let top = rect.top() + 60.0;
        let up = Rect::from_min_size(pos2(rect.left() + 24.0, top), vec2(fh, fh));
        let resp = icon_button(ui, up, id.with("up"), Icon::Up, lk, false, false);
        if resp.clicked() {
            go = fd.dir.parent().map(|p| p.to_path_buf());
        }
        resp.on_hover_text(tr("Subir a la carpeta de arriba (Retroceso)"));
        let filter_w = 210.0f32.min(rect.width() * 0.28);
        let pid = id.with("file-path");
        let pr = Rect::from_min_max(pos2(up.right() + 8.0, top), pos2(rect.right() - 24.0 - filter_w - 8.0, top + fh));
        let presp = field(ui, pr, pid, &mut fd.path_text, "Carpeta", lk, true);
        if presp.lost_focus() && enter {
            let p = PathBuf::from(expand_home(fd.path_text.trim()));
            if p.is_dir() {
                go = Some(p);
            } else if p.is_file() && matches!(fd.mode, FileMode::OpenFile | FileMode::AgentAttach | FileMode::Image | FileMode::Signature | FileMode::ImportNotes | FileMode::PdfPick(_)) {
                accept.push(p);
            } else if let (Some(parent), true) = (p.parent().filter(|d| d.is_dir()), fd.mode.saves()) {
                // Una ruta entera al guardar: su carpeta y su nombre.
                fd.name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                go = Some(parent.to_path_buf());
            }
        }
        let fid = id.with("file-filter");
        let fr = Rect::from_min_max(pos2(pr.right() + 8.0, top), pos2(rect.right() - 24.0, top + fh));
        let before = fd.filter.clone();
        let fresp = field(ui, fr, fid, &mut fd.filter, "Filtrar…", lk, false);
        if fd.filter != before {
            fd.sel = None;
            fd.scroll = 0.0;
        }
        let nid = id.with("file-name");
        if fd.first {
            ui.memory_mut(|m| m.request_focus(if fd.mode.saves() { nid } else { fid }));
        }
        let filter_focus = ui.memory(|m| m.has_focus(fid));
        let no_field = ui.memory(|m| m.focused().is_none());

        // Lo que se ve: sin ocultos (si no se piden), cribado y ordenado.
        let needle = fd.filter.to_lowercase();
        let mut view: Vec<usize> = (0..fd.entries.len())
            .filter(|i| {
                let e = &fd.entries[*i];
                (fd.hidden || !e.name.starts_with('.') || needle.starts_with('.')) && (needle.is_empty() || e.name.to_lowercase().contains(&needle))
            })
            .collect();
        let (col, desc) = fd.sort;
        view.sort_by(|a, b| {
            let (x, y) = (&fd.entries[*a], &fd.entries[*b]);
            let ord = match col {
                1 => x.size.cmp(&y.size),
                2 => x.mtime.cmp(&y.mtime),
                _ => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
            };
            y.dir.cmp(&x.dir).then(if desc { ord.reverse() } else { ord })
        });
        let n = view.len();

        // El teclado: flechas, Enter y Retroceso.
        let (down, upk, back, pgdn, pgup) = ui.input(|i| {
            (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Backspace), i.key_pressed(Key::PageDown), i.key_pressed(Key::PageUp))
        });
        if (filter_focus || no_field) && n > 0 {
            let step: isize = if down { 1 } else if upk { -1 } else if pgdn { 12 } else if pgup { -12 } else { 0 };
            if step != 0 {
                let cur = fd.sel.map(|k| k as isize).unwrap_or(if step > 0 { -1 } else { n as isize });
                fd.sel = Some((cur + step).clamp(0, n as isize - 1) as usize);
                fd.reveal = true;
            }
        }
        if back && ((filter_focus && before.is_empty()) || no_field) {
            go = fd.dir.parent().map(|p| p.to_path_buf());
        }
        let mut open_sel = false;
        if enter && (fresp.lost_focus() || no_field) {
            if fd.sel.is_none() && n > 0 && (!needle.is_empty() || n == 1) {
                fd.sel = Some(0);
            }
            open_sel = true;
            if !fd.mode.saves() {
                ui.memory_mut(|m| m.request_focus(fid));
            }
        }

        // A la izquierda, los lugares.
        let bottom_h = bh + 24.0 + if fd.mode.saves() { fh + 10.0 } else { 0.0 };
        let places_w = 176.0f32.min(rect.width() * 0.24);
        let area_top = top + fh + 12.0;
        let area_bottom = rect.bottom() - bottom_h - 12.0;
        let pl = Rect::from_min_max(pos2(rect.left() + 24.0, area_top), pos2(rect.left() + 24.0 + places_w, area_bottom));
        let row_h = (s * 2.05).round();
        let pp = ui.painter_at(pl);
        let mut py = pl.top();
        let mut recent_head = false;
        for (k, (label, path, recent)) in places(&self.root, &self.settings.recent_folders).into_iter().enumerate() {
            if recent && !recent_head {
                recent_head = true;
                py += 8.0;
                pp.text(pos2(pl.left() + 8.0, py + row_h * 0.5), Align2::LEFT_CENTER, tr("Recientes"), ui_font(s * 0.9), t.muted);
                py += row_h * 0.9;
            }
            let r = Rect::from_min_size(pos2(pl.left(), py), vec2(pl.width(), row_h - 2.0));
            if r.bottom() > pl.bottom() {
                break;
            }
            let resp = ui.interact(r, id.with(("place", k)), Sense::click());
            let here = path == fd.dir;
            if here {
                pp.rect_filled(r, lk.radius.min(7.0), t.raised);
            } else if resp.hovered() {
                pp.rect_filled(r, lk.radius.min(7.0), mix(t.surface, t.raised, 0.6));
            }
            draw_icon(&pp, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(13.0, 13.0)), Icon::Folder, if here { t.accent } else { t.muted }, t.muted);
            let label = elide(&pp, &label, ui_font(s), r.width() - 38.0);
            pp.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, label, ui_font(s), t.fg);
            if resp.clicked() {
                go = Some(path.clone());
            }
            resp.on_hover_text(path.to_string_lossy());
            py += row_h;
        }

        // La lista, con sus cabeceras.
        let frame = Rect::from_min_max(pos2(pl.right() + 12.0, area_top), pos2(rect.right() - 24.0, area_bottom));
        ui.painter().rect_stroke(frame, lk.radius, Stroke::new(1.0, t.border), StrokeKind::Outside);
        let head_h = (s * 1.9).round();
        let head = Rect::from_min_max(frame.min, pos2(frame.right(), frame.top() + head_h));
        let list = Rect::from_min_max(pos2(frame.left(), head.bottom()), frame.max);
        let date_w = (s * 8.5).round();
        let size_w = (s * 6.0).round();
        let wide = frame.width() > 430.0;
        let x_date = frame.right() - date_w;
        let x_size = x_date - size_w;
        let cols: Vec<(u8, &str, f32, f32)> = if wide {
            vec![(0, "Nombre", frame.left(), x_size), (1, "Tamaño", x_size, x_date), (2, "Modificado", x_date, frame.right())]
        } else {
            vec![(0, "Nombre", frame.left(), frame.right())]
        };
        for (c, label, x0, x1) in &cols {
            let r = Rect::from_min_max(pos2(*x0, head.top()), pos2(*x1, head.bottom()));
            let resp = ui.interact(r, id.with(("col", *c)), Sense::click());
            let on = fd.sort.0 == *c;
            let color = if on { t.fg } else if resp.hovered() { t.fg } else { t.muted };
            let label = tr(label);
            ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, &*label, ui_font(s * 0.92), color);
            if on {
                let lw = text_w(ui.painter(), &label, ui_font(s * 0.92));
                draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0 + lw, r.center().y), vec2(7.0, 7.0)), if fd.sort.1 { Icon::Up } else { Icon::Down }, t.muted, t.muted);
            }
            if resp.clicked() {
                fd.sort = if on { (*c, !fd.sort.1) } else { (*c, *c != 0) };
            }
        }
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.border));
        if ui.rect_contains_pointer(list) {
            fd.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        if std::mem::take(&mut fd.reveal) {
            if let Some(k) = fd.sel {
                let y = k as f32 * row_h;
                if y < fd.scroll {
                    fd.scroll = y;
                } else if y + row_h > fd.scroll + list.height() {
                    fd.scroll = y + row_h - list.height();
                }
            }
        }
        fd.scroll = fd.scroll.clamp(0.0, (n as f32 * row_h - list.height()).max(0.0));
        let p = ui.painter_at(list);
        let ctrl = ui.input(|i| i.modifiers.ctrl);
        let first_row = (fd.scroll / row_h) as usize;
        for k in first_row..n.min(first_row + (list.height() / row_h) as usize + 2) {
            let e = &fd.entries[view[k]];
            let r = Rect::from_min_size(pos2(list.left(), list.top() + k as f32 * row_h - fd.scroll), vec2(list.width(), row_h));
            let resp = ui.interact(r.intersect(list), id.with(("entry", k)), Sense::click());
            let selected = fd.sel == Some(k) || fd.picked.contains(&e.name);
            if selected {
                p.rect_filled(r, 0.0, t.raised);
            } else if resp.hovered() {
                p.rect_filled(r, 0.0, mix(t.surface, t.raised, 0.5));
            }
            let x = r.left() + 12.0;
            let hidden = e.name.starts_with('.');
            if e.dir {
                draw_icon(&p, Rect::from_center_size(pos2(x + 8.0, r.center().y), vec2(14.0, 14.0)), Icon::Folder, t.blue, t.blue);
            } else {
                // Una hoja: el color dice si es código, una cabecera, una imagen...
                let ext = e.name.rsplit('.').next().unwrap_or("").to_lowercase();
                let color = match ext.as_str() {
                    "h" | "hpp" | "hh" | "hxx" => t.warn,
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "pdf" => t.vnc,
                    "md" | "txt" | "rst" | "org" => t.muted,
                    "toml" | "yaml" | "yml" | "json" | "ini" | "conf" | "xml" => t.green,
                    _ if e.name.contains('.') && !hidden => t.accent,
                    _ => t.muted,
                };
                let b = Rect::from_center_size(pos2(x + 8.0, r.center().y), vec2(10.0, 13.0));
                p.rect_stroke(b, 2.0, Stroke::new(1.3, color), StrokeKind::Inside);
                p.hline(b.left() + 3.0..=b.right() - 3.0, b.center().y - 1.5, Stroke::new(1.0, color));
                p.hline(b.left() + 3.0..=b.right() - 3.0, b.center().y + 1.5, Stroke::new(1.0, color));
            }
            let name_room = if wide { x_size - x - 34.0 } else { r.width() - 46.0 };
            let font = if e.dir { ui_bold(s) } else { ui_font(s) };
            let name = elide(&p, &e.name, font.clone(), name_room);
            p.text(pos2(x + 26.0, r.center().y), Align2::LEFT_CENTER, name, font, if hidden { t.muted } else { t.fg });
            if wide {
                if !e.dir {
                    p.text(pos2(x_date - 14.0, r.center().y), Align2::RIGHT_CENTER, size_text(e.size), ui_font(s * 0.92), t.muted);
                }
                p.text(pos2(x_date + 12.0, r.center().y), Align2::LEFT_CENTER, when_text(e.mtime), ui_font(s * 0.92), t.muted);
            }
            if resp.double_clicked() {
                fd.sel = Some(k);
                open_sel = true;
            } else if resp.clicked() {
                if ctrl && matches!(fd.mode, FileMode::OpenFile | FileMode::AgentAttach | FileMode::Image | FileMode::Signature | FileMode::ImportNotes | FileMode::PdfPick(_)) && !e.dir {
                    // Ctrl+clic: varios ficheros a la vez.
                    if let Some(prev) = fd.sel.take().and_then(|k| view.get(k)).map(|i| &fd.entries[*i]).filter(|e| !e.dir) {
                        fd.picked.insert(prev.name.clone());
                    }
                    if !fd.picked.remove(&e.name) {
                        fd.picked.insert(e.name.clone());
                    }
                } else {
                    fd.picked.clear();
                    fd.sel = Some(k);
                    if !e.dir && fd.mode.saves() {
                        fd.name = e.name.clone();
                    }
                }
            }
        }
        if n == 0 {
            let msg = if fd.entries.is_empty() { "La carpeta está vacía" } else { "Nada coincide con el filtro" };
            p.text(list.center(), Align2::CENTER_CENTER, tr(msg), ui_font(s), t.muted);
        }

        // Abajo: el nombre (al guardar), los ocultos y los botones.
        let mut y = area_bottom + 12.0;
        if fd.mode.saves() {
            let nr = Rect::from_min_size(pos2(rect.left() + 24.0, y), vec2(rect.width() - 48.0, fh));
            let nresp = field(ui, nr, nid, &mut fd.name, "Nombre del archivo", lk, false);
            if nresp.lost_focus() && enter && !fd.name.trim().is_empty() {
                accept.push(fd.dir.join(fd.name.trim()));
            }
            y += fh + 10.0;
        }
        fd.first = false;
        let ok_label = match fd.mode {
            FileMode::Image => "Insertar",
            FileMode::Signature => "Firmar",
            FileMode::ImportNotes => "Importar",
            FileMode::OpenFile if fd.picked.len() > 1 => "Abrir todos",
            FileMode::OpenFile => "Abrir",
            FileMode::AgentAttach => "Adjuntar",
            FileMode::OpenFolder => "Abrir esta carpeta",
            FileMode::SaveAs { .. } => "Guardar",
            FileMode::Export(_) => "Exportar",
            FileMode::PdfPick(PdfPick::Insert) => "Insertar",
            FileMode::PdfPick(PdfPick::Compare) => "Comparar",
            FileMode::PdfPick(PdfPick::Combine) => "Juntar",
            FileMode::PdfPick(_) => "Elegir",
            FileMode::PdfSave(_) => "Guardar",
        };
        let w = text_w(ui.painter(), &tr(ok_label), ui_bold(s)) + 36.0;
        let ok = Rect::from_min_size(pos2(rect.right() - 24.0 - w, y), vec2(w, bh));
        let cancel = Rect::from_min_size(pos2(ok.left() - 120.0, y), vec2(110.0, bh));
        let mut hidden = fd.hidden;
        let (hit, end) = checkbox(ui, pos2(rect.left() + 24.0, y), bh, id.with("hidden"), "Ver los ocultos", &mut hidden, lk);
        if hit {
            fd.hidden = hidden;
            fd.sel = None;
        }
        let info = if fd.mode == FileMode::OpenFolder {
            fd.dir.to_string_lossy().into_owned()
        } else if fd.picked.len() > 1 {
            tr(&format!("{} elegidos", fd.picked.len())).into_owned()
        } else {
            tr(&format!("{n} elementos")).into_owned()
        };
        let info = elide(ui.painter(), &info, ui_font(s), (cancel.left() - end - 30.0).max(10.0));
        ui.painter().text(pos2(end + 18.0, ok.center().y), Align2::LEFT_CENTER, info, ui_font(s), t.muted);
        if outline_button(ui, cancel, id.with("cancel"), "Cancelar", lk, false).clicked() {
            close = true;
        }
        let ok_clicked = outline_button(ui, ok, id.with("ok"), ok_label, lk, true).clicked();
        if ok_clicked || open_sel {
            let chosen = fd.sel.and_then(|k| view.get(k)).map(|i| (fd.entries[*i].name.clone(), fd.entries[*i].dir));
            match fd.mode {
                FileMode::OpenFolder => match chosen {
                    // Con doble clic o Enter se entra; con el botón se abre.
                    Some((name, _)) if open_sel => go = Some(fd.dir.join(name)),
                    Some((name, _)) => accept.push(fd.dir.join(name)),
                    None if ok_clicked => accept.push(fd.dir.clone()),
                    None => {}
                },
                FileMode::OpenFile | FileMode::AgentAttach | FileMode::Image | FileMode::Signature | FileMode::ImportNotes | FileMode::PdfPick(_) => {
                    if !fd.picked.is_empty() {
                        accept.extend(fd.picked.iter().map(|n| fd.dir.join(n)));
                        if let Some((name, false)) = &chosen {
                            if !fd.picked.contains(name) {
                                accept.push(fd.dir.join(name));
                            }
                        }
                    } else if let Some((name, is_dir)) = chosen {
                        if is_dir {
                            go = Some(fd.dir.join(name));
                        } else {
                            accept.push(fd.dir.join(name));
                        }
                    }
                }
                FileMode::SaveAs { .. } | FileMode::Export(_) | FileMode::PdfSave(_) => match chosen {
                    Some((name, true)) if open_sel => go = Some(fd.dir.join(name)),
                    _ if ok_clicked && !fd.name.trim().is_empty() => accept.push(fd.dir.join(fd.name.trim())),
                    _ => {}
                },
            }
        }
        if let Some(d) = go {
            fd.dir = d;
        }
        if accept.is_empty() {
            return if close { Outcome::Close } else { Outcome::Stay };
        }
        match fd.mode {
            FileMode::OpenFile => {
                for p in accept {
                    self.actions.push(Action::OpenPath(p));
                }
            }
            FileMode::AgentAttach => self.agent_attach(accept),
            FileMode::OpenFolder => self.actions.push(Action::OpenFolder(accept.remove(0))),
            FileMode::ImportNotes => self.actions.push(Action::ImportNotes(accept)),
            FileMode::Signature => self.actions.push(Action::PdfSignature(accept.remove(0))),
            FileMode::PdfPick(what) => self.actions.push(Action::PdfFiles(what, accept)),
            FileMode::PdfSave(what) => {
                let mut p = accept.remove(0);
                if matches!(what, PdfSave::Extract | PdfSave::Combine) && p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("pdf")) {
                    p.set_extension("pdf");
                }
                if p.exists() {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.dialog = Some(Dialog::confirm(format!("«{name}» ya existe. ¿Sustituirlo?"), vec![("Sustituir".into(), Action::PdfSaveTo(what, p), true)]));
                    return Outcome::Replaced;
                }
                self.actions.push(Action::PdfSaveTo(what, p));
            }
            FileMode::Image => {
                for p in accept {
                    self.actions.push(Action::NoteCmd(crate::rich::Cmd::ImageFile(p)));
                }
            }
            FileMode::SaveAs { doc, close } => {
                let p = accept.remove(0);
                let same = self.docs.iter().find(|d| d.id == doc).and_then(|d| d.path.as_ref()) == Some(&p);
                if p.exists() && !same {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.dialog = Some(Dialog::confirm(format!("«{name}» ya existe. ¿Sustituirlo?"), vec![("Sustituir".into(), Action::SaveAsPath(doc, p, close), true)]));
                    return Outcome::Replaced;
                }
                self.actions.push(Action::SaveAsPath(doc, p, close));
            }
            FileMode::Export(what) => {
                let mut p = accept.remove(0);
                let ext = what.ext();
                if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
                    p.set_extension(ext);
                }
                if p.exists() {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.dialog = Some(Dialog::confirm(format!("«{name}» ya existe. ¿Sustituirlo?"), vec![("Sustituir".into(), Action::ExportTo(what, p), true)]));
                    return Outcome::Replaced;
                }
                self.actions.push(Action::ExportTo(what, p));
            }
        }
        Outcome::Close
    }
}
