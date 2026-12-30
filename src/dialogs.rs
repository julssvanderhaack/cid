//! Los menús y los diálogos, dibujados con los colores del tema: el
//! menú del logo y los del clic derecho, Ajustes, Acerca de, las preguntas,
//! pedir un texto, elegir un fichero o una carpeta y elegir de una lista.

use crate::i18n::tr;
use crate::app::{Action, App, APP_NAME, DEFAULT_FONT, RELEASE_DATE, WARRANTY, DEFAULT_RADIUS};
use crate::theme::{alpha, mix};
use crate::widgets::{self, button, checkbox, draw_icon, elide, field, outline_button, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use std::path::PathBuf;

pub struct MenuItem {
    pub label: String,
    pub hint: String,
    pub action: Option<Action>,
    pub enabled: bool,
    pub sep: bool, // una raya encima
    pub sub: Vec<MenuItem>,
    /// Un interruptor: encendido (con su marca) o apagado.
    pub check: Option<bool>,
}

impl MenuItem {
    pub fn new(label: &str, hint: &str, action: Action) -> Self {
        // El atajo que vale (el usuario puede haberlo cambiado).
        Self { label: tr(label).into_owned(), hint: tr(&crate::keys::hint(label, hint)).into_owned(), action: Some(action), enabled: true, sep: false, sub: vec![], check: None }
    }
    pub fn sub(label: &str, items: Vec<MenuItem>) -> Self {
        Self { label: tr(label).into_owned(), hint: String::new(), action: None, enabled: !items.is_empty(), sep: false, sub: items, check: None }
    }
    pub fn sep(mut self) -> Self {
        self.sep = true;
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    /// Un interruptor, con su marca si está encendido.
    pub fn check(mut self, on: bool) -> Self {
        self.check = Some(on);
        self
    }
}

pub struct Menu {
    pub pos: Pos2,
    pub items: Vec<MenuItem>,
    pub sub: Option<usize>,
}

impl Menu {
    pub fn new(pos: Pos2, items: Vec<MenuItem>) -> Self {
        Self { pos, items, sub: None }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileMode {
    OpenFile,
    OpenFolder,
    SaveAs { doc: u64, close: bool },
    /// Una imagen para meter en la nota.
    Image,
    /// La imagen de la firma, para ponerla en un PDF.
    Signature,
    /// Markdown, HTML o PDF que importar a una carpeta de notas.
    ImportNotes,
    /// Dónde y con qué nombre exportar (PDF o HTML).
    Export(crate::print::Export),
    /// Ficheros para el PDF (páginas, una imagen, datos, el certificado…).
    PdfPick(crate::pdftools::PdfPick),
    /// Dónde guardar algo del PDF (unas páginas, los datos del formulario).
    PdfSave(crate::pdftools::PdfSave),
    /// Ficheros que darle al agente con el mensaje.
    AgentAttach,
}

impl FileMode {
    /// Se elige un nombre nuevo (guardar o exportar), no un fichero que ya está.
    pub fn saves(self) -> bool {
        matches!(self, FileMode::SaveAs { .. } | FileMode::Export(_) | FileMode::PdfSave(_))
    }
}

#[derive(Clone)]
pub enum PromptKind {
    GotoLine,
    RenameSymbol,
    NewFile(PathBuf),
    /// Un fichero nuevo con la plantilla elegida en Plantillas….
    NewFileFrom(PathBuf, String),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Git(crate::git::GitAsk),
    Task,
    Debug,
    NoteLink,
    NoteFolder(PathBuf),
    RenameNoteFolder(PathBuf),
    /// El nombre de una disposición de los paneles.
    Layout,
    /// Tu nombre en los comentarios de los PDF.
    PdfAuthor,
    /// La escala de las medidas de un PDF.
    PdfScale,
    /// La carpeta de un proyecto nuevo con IA.
    NewProject,
}

pub use crate::filedialog::FileDialog;

pub enum Dialog {
    Settings,
    About,
    Confirm { text: String, buttons: Vec<(String, Action, bool)> },
    Prompt { title: String, value: String, kind: PromptKind, first: bool },
    File(FileDialog),
    /// El formulario de un evento de la agenda.
    Event(Box<crate::agenda::EventForm>),
    /// Plantillas de ficheros y de código, por lenguaje.
    Gallery(Box<crate::gallery::Gallery>),
    /// Imprimir o exportar a PDF, con la vista de las hojas.
    Print(Box<crate::printdlg::PrintDlg>),
    /// El explorador de procesos.
    Procs(Box<crate::procview::ProcView>),
    /// Fusionar a tres bandas los conflictos de un fichero.
    Merge(Box<crate::merge::MergeView>),
    /// Las herramientas de PDF: marcas, proteger, firmar, accesibilidad.
    Pdf(Box<crate::pdftools::PdfDlg>),
    Picker {
        title: String,
        filter: String,
        items: Vec<(String, Action)>,
        sel: usize,
        scroll: f32,
        first: bool,
        /// Abrir rápido: entiende `:N` y `#nombre`.
        quick: bool,
        /// Lo que se ve para el filtro de la última vez: (índice, letras que casan).
        cache: Option<(String, Vec<(usize, Vec<usize>)>)>,
    },
}

impl Dialog {
    pub fn confirm(text: String, buttons: Vec<(String, Action, bool)>) -> Self {
        Dialog::Confirm { text: tr(&text).into_owned(), buttons: buttons.into_iter().map(|(l, a, p)| (tr(&l).into_owned(), a, p)).collect() }
    }
    pub fn prompt(title: &str, value: String, kind: PromptKind) -> Self {
        Dialog::Prompt { title: tr(title).into_owned(), value, kind, first: true }
    }
    pub fn file(mode: FileMode, dir: PathBuf, name: String) -> Self {
        Dialog::File(FileDialog::new(mode, dir, name))
    }
    pub fn picker(title: &str, items: Vec<(String, Action)>) -> Self {
        Self::picker_raw(&tr(title), items.into_iter().map(|(l, a)| (tr(&l).into_owned(), a)).collect())
    }
    /// Sin traducir las entradas (ya vienen traducidas, o son nombres de ficheros).
    pub fn picker_raw(title: &str, items: Vec<(String, Action)>) -> Self {
        Dialog::Picker { title: title.into(), filter: String::new(), items, sel: 0, scroll: 0.0, first: true, quick: false, cache: None }
    }
}

/// Dónde empieza (en horizontal) un menú de ancho `w`, para que quepa. Un
/// submenú que no cabe a la derecha se abre a la izquierda de su menú
/// (`parent`: dónde empieza este), sin taparlo; si tampoco cabe ahí, se
/// arrima al borde con más sitio.
fn menu_left(x: f32, w: f32, full: Rect, parent: Option<f32>) -> f32 {
    let (min, max) = (full.left() + 4.0, full.right() - 4.0 - w);
    if x <= max {
        return x;
    }
    match parent {
        Some(p) if p + 3.0 - w >= min => p + 3.0 - w,
        Some(p) if p - full.left() > full.right() - x => min,
        _ => max,
    }
}

/// Dibuja un panel de menú; devuelve lo que se ha elegido. `parent` es dónde
/// empieza el menú del que sale, si es un submenú.
fn menu_panel(ui: &mut Ui, lk: &Look, items: &[MenuItem], pos: Pos2, full: Rect, id: Id, sub: &mut Option<usize>, parent: Option<f32>) -> Option<Action> {
    let t = &lk.t;
    let row_h = (lk.size * 2.25).round();
    let pad = 6.0;
    let font = ui_font(lk.size);
    let mut w: f32 = 190.0;
    let mut h = pad * 2.0;
    for it in items {
        let hint = if it.hint.is_empty() { 0.0 } else { text_w(ui.painter(), &it.hint, font.clone()) + 34.0 };
        w = w.max(text_w(ui.painter(), &it.label, font.clone()) + hint + 76.0 + if it.check.is_some() { 18.0 } else { 0.0 });
        h += row_h + if it.sep { 9.0 } else { 0.0 };
    }
    let w = w.min(560.0);
    let depth = usize::from(parent.is_some());
    let mut rect = Rect::from_min_size(pos2(menu_left(pos.x, w, full, parent), pos.y), vec2(w, h));
    if rect.bottom() > full.bottom() - 4.0 {
        rect = rect.translate(vec2(0.0, full.bottom() - 4.0 - rect.bottom()));
    }
    // Más alto que la ventana: arriba del todo, y lo que sobra baja con la rueda.
    let room = full.height() - 8.0;
    let extra = (h - room).max(0.0);
    if extra > 0.0 {
        rect = Rect::from_min_size(pos2(rect.left(), full.top() + 4.0), vec2(w, room));
    }
    let panel = ui.interact(rect, id.with("panel"), Sense::click());
    let off_id = id.with("scroll");
    let mut off: f32 = ui.data(|d| d.get_temp(off_id)).unwrap_or(0.0);
    if extra > 0.0 && (panel.hovered() || panel.contains_pointer()) {
        off -= ui.input(|i| i.smooth_scroll_delta().y);
    }
    let off = off.clamp(0.0, extra);
    ui.data_mut(|d| d.insert_temp(off_id, off));
    let rad = lk.radius;
    ui.painter().rect_filled(rect.translate(vec2(0.0, 3.0)).expand(2.0), rad + 2.0, alpha(Color32::BLACK, if t.light { 0.10 } else { 0.25 }));
    ui.painter().rect_filled(rect, rad, t.surface);
    ui.painter().rect_stroke(rect, rad, Stroke::new(1.0, t.border), StrokeKind::Inside);
    let inner = rect.shrink2(vec2(0.0, if extra > 0.0 { 2.0 } else { 0.0 }));
    let clip = inner.intersect(ui.clip_rect());
    let mut chosen = None;
    let mut y = rect.top() + pad - off;
    let mut open_sub: Option<(usize, Pos2)> = None;
    for (i, it) in items.iter().enumerate() {
        let p = ui.painter().with_clip_rect(clip);
        if it.sep {
            p.hline(rect.left() + 14.0..=rect.right() - 14.0, y + 4.0, Stroke::new(1.0, t.border));
            y += 9.0;
        }
        let row = Rect::from_min_size(pos2(rect.left() + pad, y), vec2(w - pad * 2.0, row_h));
        // Una fila tapada (fuera del menú, al bajarlo) no se puede pulsar.
        let seen = row.intersect(clip);
        if seen.height() <= 0.0 {
            y += row_h;
            continue;
        }
        let resp = ui.interact(seen, id.with(i), Sense::click());
        let hot = it.enabled && (resp.hovered() || (depth == 0 && *sub == Some(i) && !it.sub.is_empty()));
        if hot {
            p.rect_filled(row, rad.min(6.0), t.raised);
        }
        if resp.hovered() && depth == 0 {
            *sub = (it.enabled && !it.sub.is_empty()).then_some(i);
        }
        let color = if it.enabled { t.fg } else { t.muted };
        let label = elide(&p, &it.label, font.clone(), w - 60.0);
        let lx = if it.check.is_some() { row.left() + 34.0 } else { row.left() + 16.0 };
        if let Some(on) = it.check {
            let b = Rect::from_center_size(pos2(row.left() + 19.0, row.center().y), vec2(14.0, 14.0));
            if on {
                p.rect_filled(b, 3.0, t.accent);
                draw_icon(&p, b.shrink(2.0), Icon::Check, t.on_accent, t.on_accent);
            } else {
                p.rect_stroke(b, 3.0, Stroke::new(1.2, t.muted), StrokeKind::Inside);
            }
        }
        p.text(pos2(lx, row.center().y), Align2::LEFT_CENTER, label, font.clone(), color);
        if !it.sub.is_empty() {
            draw_icon(&p, Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), vec2(10.0, 10.0)), Icon::ChevronRight, t.muted, t.muted);
        } else if !it.hint.is_empty() {
            p.text(pos2(row.right() - 12.0, row.center().y), Align2::RIGHT_CENTER, &it.hint, font.clone(), t.muted);
        }
        if resp.clicked() && it.enabled {
            if let Some(a) = &it.action {
                chosen = Some(a.clone());
            }
        }
        if depth == 0 && *sub == Some(i) && !it.sub.is_empty() {
            open_sub = Some((i, pos2(rect.right() - 3.0, y - pad)));
        }
        y += row_h;
    }
    if let Some((i, at)) = open_sub {
        let mut none = None;
        if let Some(a) = menu_panel(ui, lk, &items[i].sub, at, full, id.with(("sub", i)), &mut none, Some(rect.left())) {
            chosen = Some(a);
        }
    }
    chosen
}

/// El fondo oscurecido y el panel de un diálogo, con el borde de acento.
pub fn dialog_frame(ui: &mut Ui, full: Rect, size: egui::Vec2, lk: &Look, id: Id, title: &str) -> Rect {
    let title = tr(title);
    let title: &str = &title;
    let t = &lk.t;
    ui.interact(full, id.with("block"), Sense::click_and_drag());
    ui.painter().rect_filled(full, 0.0, alpha(Color32::BLACK, if t.light { 0.25 } else { 0.5 }));
    let size = vec2(size.x.min(full.width() - 30.0), size.y.min(full.height() - 30.0));
    let rect = Rect::from_center_size(full.center(), size);
    ui.interact(rect, id.with("panel"), Sense::click());
    let rad = lk.radius + 2.0;
    ui.painter().rect_filled(rect, rad, t.surface);
    ui.painter().rect_stroke(rect, rad, Stroke::new(2.0, t.accent), StrokeKind::Outside);
    if !title.is_empty() {
        ui.painter().text(rect.min + vec2(26.0, 22.0), Align2::LEFT_TOP, title, ui_bold(lk.size * 1.15), t.fg);
    }
    rect
}

/// [−] valor [+] «Por defecto». Devuelve -1, +1 o 0 (por defecto).
fn stepper(ui: &mut Ui, lk: &Look, pos: Pos2, h: f32, id: Id, value: &str, is_default: bool) -> Option<i32> {
    let t = &lk.t;
    let mut out = None;
    let b = vec2(h, h);
    let minus = Rect::from_min_size(pos, b);
    let plus = Rect::from_min_size(pos + vec2(h + 110.0, 0.0), b);
    for (r, icon, d) in [(minus, Icon::Minimize, -1), (plus, Icon::Plus, 1)] {
        let resp = ui.interact(r, id.with(d), Sense::click());
        let rad = lk.radius.min(h * 0.5);
        if resp.hovered() {
            ui.painter().rect_filled(r, rad, t.raised);
        }
        ui.painter().rect_stroke(r, rad, Stroke::new(1.3, t.accent), StrokeKind::Inside);
        draw_icon(ui.painter(), Rect::from_center_size(r.center(), vec2(h * 0.42, h * 0.42)), icon, t.fg, t.fg);
        if resp.clicked() {
            out = Some(d);
        }
    }
    ui.painter().text(pos2(pos.x + h + 55.0, pos.y + h * 0.5), Align2::CENTER_CENTER, value, ui_bold(lk.size), t.fg);
    let dw = text_w(ui.painter(), &crate::i18n::tr("Por defecto"), ui_font(lk.size));
    let dr = Rect::from_min_size(pos + vec2(h * 2.0 + 128.0, 0.0), vec2(dw + 8.0, h));
    let resp = ui.interact(dr, id.with("def"), Sense::click());
    let c = if is_default { t.muted } else if resp.hovered() { t.accent } else { t.fg };
    ui.painter().text(dr.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, tr("Por defecto"), ui_font(lk.size), c);
    if resp.clicked() {
        out = Some(0);
    }
    out
}

impl App {
    pub fn draw_menu(&mut self, ui: &mut Ui, full: Rect) {
        let Some(mut menu) = self.menu.take() else { return };
        let lk = self.look();
        let id = Id::unique("cid-menu");
        let blocker = ui.interact(full, id.with("block"), Sense::click());
        let chosen = menu_panel(ui, &lk, &menu.items, menu.pos, full, id, &mut menu.sub, None);
        let esc = ui.input(|i| i.key_pressed(Key::Escape));
        if let Some(a) = chosen {
            self.actions.push(a);
        } else if !(esc || blocker.clicked() || blocker.secondary_clicked()) {
            self.menu = Some(menu);
        }
    }

    pub fn draw_dialog(&mut self, ui: &mut Ui, full: Rect) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let lk = self.look();
        let t = lk.t.clone();
        let s = lk.size;
        let id = Id::unique("cid-dialog");
        let (esc, enter, ctrl) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter), i.modifiers.ctrl));
        let _ = ctrl;
        let mut close = esc;
        let bh = (s * 2.5).round(); // el alto de los botones
        if let (true, Dialog::File(fd)) = (esc, &mut dialog) {
            // Esc cierra primero el menú o el nombre que se escribe.
            close = !egui::Popup::is_any_open(ui.ctx()) && !fd.cancel_edit();
        }
        match &mut dialog {
            Dialog::Settings => {
                let row_h = (s * 2.9).round();
                let rect = dialog_frame(ui, full, vec2(960.0f32.min(full.width() - 20.0), (70.0 + bh + 24.0 + 15.5 * row_h + bh + 62.0).min(full.height() - 20.0)), &lk, id, "Ajustes");
                // Apariencia lleva sus secciones en una columna a la izquierda.
                let side_w = if self.settings_page <= 1 && self.settings_query.trim().is_empty() { 200.0 } else { 0.0 };
                let x_label = rect.left() + 30.0 + side_w;
                let x_ctl = if side_w > 0.0 { x_label + 215.0 } else { rect.left() + 290.0 };
                let mut y = rect.top() + 70.0;
                let label = |ui: &Ui, y: f32, text: &str| {
                    ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
                };
                // Las páginas: botones arriba.
                let mut x = rect.left() + 30.0;
                for (k, name) in SETTINGS_PAGES.into_iter().enumerate() {
                    let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                    let on = self.settings_page == k as u8;
                    if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("page", k)), name, &lk, true, on && self.settings_query.is_empty()).clicked() {
                        self.settings_page = k as u8;
                        self.settings_scroll = 0.0;
                        self.settings_query.clear();
                    }
                    x += w + 10.0;
                }
                // Buscar una opción.
                let qw = (rect.right() - 30.0 - x - 10.0).clamp(120.0, 230.0);
                let qr = Rect::from_min_size(pos2(rect.right() - 30.0 - qw, y), vec2(qw, bh));
                let qid = id.with("settings-search");
                let before = self.settings_query.clone();
                field(ui, qr, qid, &mut self.settings_query, "Buscar en Ajustes", &lk, false);
                if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                    ui.memory_mut(|m| m.request_focus(qid));
                }
                if self.settings_query != before {
                    self.settings_scroll = 0.0;
                }
                y += bh + 10.0;
                ui.painter().hline(rect.left() + 20.0..=rect.right() - 20.0, y, egui::Stroke::new(1.0, t.border));
                y += 16.0;
                let mut changed = false;
                // Las secciones de Apariencia, como en los ajustes de GNOME.
                if side_w > 0.0 {
                    let col = Rect::from_min_max(pos2(rect.left() + 16.0, y - 6.0), pos2(rect.left() + 16.0 + side_w - 18.0, rect.bottom() - 24.0 - bh - 14.0));
                    ui.painter().rect_filled(col, lk.radius, mix(t.surface, t.raised, 0.5));
                    let row = (s * 2.5).round();
                    let editor_page = self.settings_page == 1;
                    let sections: &[(&str, Icon)] = if editor_page { &EDITOR_SECTIONS } else { &APPEARANCE_SECTIONS };
                    for (k, (name, icon)) in sections.iter().enumerate() {
                        let r = Rect::from_min_size(pos2(col.left() + 6.0, col.top() + 6.0 + k as f32 * (row + 4.0)), vec2(col.width() - 12.0, row));
                        let resp = ui.interact(r, id.with(("app-sub", k)), Sense::click());
                        let on = if editor_page { self.settings_sub_ed } else { self.settings_sub } == k as u8;
                        if on {
                            ui.painter().rect_filled(r, lk.radius, alpha(t.accent, 0.2));
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, lk.radius, t.raised);
                        }
                        let isz = s * 1.15;
                        draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 10.0 + isz * 0.5, r.center().y), vec2(isz, isz)), *icon, if on { t.accent } else { t.muted }, t.muted);
                        ui.painter().text(pos2(r.left() + 18.0 + isz, r.center().y), Align2::LEFT_CENTER, tr(name), if on { ui_bold(s) } else { ui_font(s) }, t.fg);
                        if resp.clicked() && !on {
                            if editor_page {
                                self.settings_sub_ed = k as u8;
                            } else {
                                self.settings_sub = k as u8;
                            }
                            self.settings_scroll = 0.0;
                            self.theme_drop = false;
                            self.winbtn_drop = false;
                        }
                    }
                }
                let sub_k = self.settings_sub.min(APPEARANCE_SECTIONS.len() as u8 - 1);
                let ed_k = self.settings_sub_ed.min(EDITOR_SECTIONS.len() as u8 - 1);
                // La página va en su zona, recortada, y baja con la rueda.
                let area = Rect::from_min_max(pos2(rect.left() + 2.0 + side_w, y - 8.0), pos2(rect.right() - 2.0, rect.bottom() - 24.0 - bh - 14.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                child.set_clip_rect(area.intersect(ui.clip_rect()));
                let top = y;
                let mut y = y - self.settings_scroll;
                // La opción buscada: se ilumina un momento y se lleva a la vista.
                let flash = self.settings_flash.clone().filter(|f| f.1.elapsed().as_secs_f32() < 1.8);
                let found_y: std::cell::Cell<Option<f32>> = std::cell::Cell::new(None);
                let lit = |ui: &Ui, y: f32, text: &str| {
                    if let Some((want, at, _)) = &flash {
                        if want == text {
                            found_y.set(Some(y));
                            let k = (1.0 - at.elapsed().as_secs_f32() / 1.8).clamp(0.0, 1.0);
                            let r = Rect::from_min_max(pos2(x_label - 12.0, y - 3.0), pos2(rect.right() - 20.0, y + bh + 3.0));
                            ui.painter().rect_filled(r, lk.radius, alpha(t.accent, 0.22 * k));
                        }
                    }
                };
                let label = |ui: &Ui, y: f32, text: &str| {
                    lit(ui, y, text);
                    label(ui, y, text);
                };
                // Una casilla en su fila.
                let check = |ui: &mut Ui, y: &mut f32, key: &str, text: &str, v: &mut bool| -> bool {
                    lit(ui, *y, text);
                    let c = checkbox(ui, pos2(x_ctl, *y), bh, id.with(("chk", key)), text, v, &lk).0;
                    *y += (s * 2.5).round();
                    c
                };
                let ui = &mut child;
                let query = self.settings_query.trim().to_string();
                if !query.is_empty() {
                    // Lo encontrado, en vez de la página.
                    let hits = settings_search(&query);
                    if hits.is_empty() {
                        ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr("No hay ninguna opción así"), ui_font(s), t.muted);
                    }
                    let enter_hit = enter && !hits.is_empty();
                    for (n, (page, group, text)) in hits.iter().enumerate() {
                        let r = Rect::from_min_size(pos2(x_label - 12.0, y), vec2(rect.width() - 36.0, bh + 6.0));
                        let resp = ui.interact(r, id.with(("hit", n)), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, lk.radius, t.raised);
                        }
                        ui.painter().text(pos2(x_label, r.center().y), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
                        let mut place = tr(SETTINGS_PAGES[*page as usize]).into_owned();
                        if group != text && *group != SETTINGS_PAGES[*page as usize] {
                            place = format!("{place} › {}", tr(group));
                        }
                        ui.painter().text(pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, place, ui_font(s * 0.9), t.muted);
                        if resp.clicked() || (enter_hit && n == 0) {
                            self.settings_page = *page;
                            if *page == 0 {
                                self.settings_sub = appearance_section(group);
                            }
                            if *page == 1 {
                                self.settings_sub_ed = editor_section(group);
                            }
                            self.settings_query.clear();
                            self.settings_scroll = 0.0;
                            self.settings_flash = Some((text.to_string(), std::time::Instant::now(), true));
                            ui.ctx().request_repaint();
                        }
                        y += bh + 10.0;
                    }
                } else {
                match self.settings_page {
                    0 => {
                        if sub_k == 0 {
                        // El tema, con una muestra de sus colores.
                        label(ui, y, "Tema");
                        // Un desplegable: cada tema con sus colores.
                        let cur = self.theme.clone();
                        let combo = Rect::from_min_size(pos2(x_ctl, y), vec2(300.0, bh));
                        let resp = ui.interact(combo, id.with("theme-combo"), Sense::click());
                        let rad = lk.radius.min(bh * 0.5);
                        ui.painter().rect_filled(combo, rad, if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
                        ui.painter().text(pos2(combo.left() + 14.0, combo.center().y), Align2::LEFT_CENTER, cur.name, ui_bold(s), t.fg);
                        let sw = [cur.accent, cur.red, cur.green, cur.warn, cur.blue, cur.ssh];
                        for (k, c) in sw.iter().enumerate() {
                            let sx = combo.right() - 34.0 - (sw.len() - k) as f32 * 11.0;
                            ui.painter().rect_filled(Rect::from_min_size(pos2(sx, combo.center().y - 4.0), vec2(8.0, 8.0)), 2.0, *c);
                        }
                        draw_icon(ui.painter(), Rect::from_center_size(pos2(combo.right() - 16.0, combo.center().y + 1.0), vec2(9.0, 9.0)), Icon::ChevronDown, t.muted, t.muted);
                        if resp.clicked() {
                            self.theme_drop = !self.theme_drop;
                        }
                        ui.painter().text(
                            pos2(combo.right() + 14.0, combo.center().y),
                            Align2::LEFT_CENTER,
                            format!("{} {}", self.themes.len(), tr("temas (los de Omarchy incluidos)")),
                            ui_font(s * 0.9),
                            t.muted,
                        );
                        if self.theme_drop {
                            let themes = self.themes.clone();
                            let row = (s * 2.1).round();
                            let area = egui::Area::new(id.with("theme-drop")).order(egui::Order::Tooltip).fixed_pos(combo.left_bottom() + vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
                                egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                                        for th in &themes {
                                            let (r, rr) = ui.allocate_exact_size(vec2(combo.width() - 12.0, row), Sense::click());
                                            let hot = rr.hovered();
                                            let on = th.name == cur.name;
                                            let p = ui.painter();
                                            let bx = r.shrink2(vec2(1.0, 1.5));
                                            p.rect_filled(bx, 4.0, th.surface);
                                            p.rect_stroke(bx, 4.0, egui::Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { th.accent } else { th.border }), egui::StrokeKind::Inside);
                                            let cy = r.center().y;
                                            if on {
                                                let cx = r.left() + 9.0;
                                                p.line_segment([pos2(cx, cy), pos2(cx + 3.0, cy + 3.0)], egui::Stroke::new(1.6, th.accent));
                                                p.line_segment([pos2(cx + 3.0, cy + 3.0), pos2(cx + 9.0, cy - 4.0)], egui::Stroke::new(1.6, th.accent));
                                            }
                                            p.text(pos2(r.left() + 26.0, cy), Align2::LEFT_CENTER, th.name, if on { ui_bold(s) } else { ui_font(s) }, th.fg);
                                            let sw = [th.accent, th.red, th.green, th.warn, th.blue, th.ssh];
                                            for (k, c) in sw.iter().enumerate() {
                                                let sx = r.right() - 12.0 - (sw.len() - k) as f32 * 11.0;
                                                p.rect_filled(Rect::from_min_size(pos2(sx, cy - 4.0), vec2(8.0, 8.0)), 2.0, *c);
                                            }
                                            if rr.clicked() {
                                                self.actions.push(Action::SetTheme(th.name.to_string()));
                                                self.theme_drop = false;
                                            }
                                        }
                                    });
                                });
                            });
                            let (pressed, esc, pos) = ui.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
                            if esc || (pressed && pos.is_some_and(|p| !area.response.rect.contains(p) && !combo.contains(p))) {
                                self.theme_drop = false;
                            }
                        }
                        y += row_h;
                        }
                        if sub_k == 1 {
                        for (is_ui, text, current, own) in [
                            (false, "Tipografía del editor", self.settings.font.clone(), "JetBrains Mono"),
                            (true, "Tipografía de la interfaz", self.settings.ui_font.clone(), "Ubuntu"),
                        ] {
                            label(ui, y, text);
                            let name = if current.is_empty() { own.to_string() } else { current };
                            let w = (text_w(ui.painter(), &name, ui_font(s)) + 44.0).max(200.0);
                            let r = Rect::from_min_size(pos2(x_ctl, y), vec2(w, bh));
                            let resp = ui.interact(r, id.with(("fontpick", is_ui)), Sense::click());
                            ui.painter().rect_filled(r, lk.radius.min(bh * 0.5), if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
                            ui.painter().text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, &name, ui_font(s), t.fg);
                            draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y + 1.0), vec2(9.0, 9.0)), Icon::ChevronDown, t.muted, t.muted);
                            if resp.clicked() {
                                self.actions.push(Action::PickFont(is_ui));
                            }
                            y += row_h;
                        }
                        label(ui, y, "Tamaño de letra del editor");
                        let v = format!("{} pt", self.settings.font_size);
                        if let Some(d) = stepper(ui, &lk, pos2(x_ctl, y), bh, id.with("font"), &v, self.settings.font_size == DEFAULT_FONT) {
                            self.settings.font_size = if d == 0 { DEFAULT_FONT } else { (self.settings.font_size + d as f32).clamp(8.0, 40.0) };
                            changed = true;
                        }
                        y += row_h;
                        label(ui, y, "Tamaño de letra de la interfaz");
                        let v = format!("{} pt", self.settings.ui_font_size);
                        if let Some(d) = stepper(ui, &lk, pos2(x_ctl, y), bh, id.with("uifont"), &v, self.settings.ui_font_size == DEFAULT_FONT) {
                            self.settings.ui_font_size = if d == 0 { DEFAULT_FONT } else { (self.settings.ui_font_size + d as f32).clamp(10.0, 24.0) };
                            changed = true;
                        }
                        y += row_h;
                        }
                        if sub_k == 2 {
                        label(ui, y, "Redondez de las esquinas");
                        let v = format!("{} px", self.settings.corner_radius);
                        if let Some(d) = stepper(ui, &lk, pos2(x_ctl, y), bh, id.with("radius"), &v, self.settings.corner_radius == DEFAULT_RADIUS) {
                            self.settings.corner_radius = if d == 0 { DEFAULT_RADIUS } else { (self.settings.corner_radius + d as f32).clamp(0.0, 16.0) };
                            changed = true;
                        }
                        y += row_h;
                        }
                        if sub_k == 1 {
                        label(ui, y, "Idioma");
                        let mut x = x_ctl;
                        for (code, name) in [("es", "Español"), ("en", "English")] {
                            let w = text_w(ui.painter(), name, ui_bold(s)) + 30.0;
                            let on = self.settings.lang == code || (code == "es" && self.settings.lang != "en");
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("lang", code)), name, &lk, true, on).clicked() && !on {
                                self.actions.push(Action::SetLang(code.to_string()));
                            }
                            x += w + 10.0;
                        }
                        y += row_h;
                        }
                        if sub_k == 2 {
                        // Los botones de la ventana: un desplegable, como el de los temas, cada estilo con su muestra.
                        label(ui, y, "Botones de la ventana");
                        {
                            use crate::winbtn::{Style, STYLES};
                            let cur = Style::from_key(&self.settings.window_buttons);
                            let sample = |p: &egui::Painter, st: Style, r: Rect| {
                                // Los tres botones sobre una franja del color de la barra, a la derecha de la fila.
                                let strip = Rect::from_min_max(pos2(r.right() - st.width() - 8.0, r.top() + 2.0), pos2(r.right() - 4.0, r.bottom() - 2.0));
                                let pp = p.with_clip_rect(strip);
                                pp.rect_filled(strip, 3.0, t.bg);
                                crate::winbtn::preview(&pp, strip.shrink2(vec2(2.0, 0.0)), st, &t);
                            };
                            let combo = Rect::from_min_size(pos2(x_ctl, y), vec2(340.0, bh + 6.0));
                            let resp = ui.interact(combo, id.with("winbtn-combo"), Sense::click());
                            ui.painter().rect_filled(combo, lk.radius.min(bh * 0.5), if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
                            ui.painter().text(pos2(combo.left() + 14.0, combo.center().y), Align2::LEFT_CENTER, tr(cur.name()), ui_bold(s), t.fg);
                            sample(ui.painter(), cur, Rect::from_min_max(combo.min, pos2(combo.right() - 26.0, combo.bottom())));
                            draw_icon(ui.painter(), Rect::from_center_size(pos2(combo.right() - 14.0, combo.center().y + 1.0), vec2(9.0, 9.0)), Icon::ChevronDown, t.muted, t.muted);
                            if resp.clicked() {
                                self.winbtn_drop = !self.winbtn_drop;
                            }
                            if self.winbtn_drop {
                                let row = (s * 2.5).round();
                                let area = egui::Area::new(id.with("winbtn-drop")).order(egui::Order::Tooltip).fixed_pos(combo.left_bottom() + vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
                                    egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                                        for (st, key, name) in STYLES {
                                            let (r, rr) = ui.allocate_exact_size(vec2(combo.width() - 12.0, row), Sense::click());
                                            let on = st == cur;
                                            if rr.hovered() || on {
                                                ui.painter().rect_filled(r, 4.0, if rr.hovered() { t.raised } else { alpha(t.accent, 0.12) });
                                            }
                                            ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, tr(name), if on { ui_bold(s) } else { ui_font(s) }, t.fg);
                                            sample(ui.painter(), st, r);
                                            if rr.clicked() {
                                                self.settings.window_buttons = key.to_string();
                                                self.winbtn_drop = false;
                                                changed = true;
                                            }
                                        }
                                    });
                                });
                                let (pressed, esc, pos) = ui.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
                                if esc || (pressed && pos.is_some_and(|p| !area.response.rect.contains(p) && !combo.contains(p))) {
                                    self.winbtn_drop = false;
                                }
                            }
                        }
                        y += row_h + 6.0;
                        label(ui, y, "Posición de los botones de la ventana");
                        let mut x = x_ctl;
                        for (code, name) in [("left", "Izquierda"), ("right", "Derecha"), ("hidden", "Ocultos")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = crate::winbtn::Position::from_key(&self.settings.window_buttons_position)
                                == crate::winbtn::Position::from_key(code);
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("winbtn-position", code)), name, &lk, true, on).clicked() && !on {
                                self.settings.window_buttons_position = code.to_string();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        y += row_h;
                        label(ui, y, "Botones de arriba");
                        let mut x = x_ctl;
                        for (code, name) in [("icon", "Solo icono"), ("text", "Solo texto"), ("both", "Icono y texto")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = self.settings.toolbar_style == code || (code == "icon" && !matches!(self.settings.toolbar_style.as_str(), "text" | "both"));
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("tbstyle", code)), name, &lk, true, on).clicked() && !on {
                                self.settings.toolbar_style = code.to_string();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        y += row_h;
                        label(ui, y, "Logo de Cid");
                        let mut x = x_ctl;
                        for (code, name) in [("both", "Icono y texto"), ("icon", "Solo icono"), ("text", "Solo texto")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = self.settings.logo_style == code || (code == "both" && !matches!(self.settings.logo_style.as_str(), "icon" | "text"));
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("logostyle", code)), name, &lk, true, on).clicked() && !on {
                                self.settings.logo_style = code.to_string();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        y += row_h;
                        label(ui, y, "Posición del menú de Cid");
                        let mut x = x_ctl;
                        for (code, name) in [("left", "Izquierda"), ("right", "Derecha")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = if code == "left" {
                                self.settings.cid_menu_position != "right"
                            } else {
                                self.settings.cid_menu_position == code
                            };
                            if button(
                                ui,
                                Rect::from_min_size(pos2(x, y), vec2(w, bh)),
                                id.with(("cid-menu-position", code)),
                                name,
                                &lk,
                                true,
                                on,
                            )
                            .clicked()
                                && !on
                            {
                                self.settings.cid_menu_position = code.to_string();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        y += row_h;
                        }
                        if sub_k == 0 {
                        // Los colores de las pestañas: uno por tipo; clic en uno para cambiarlo.
                        label(ui, y, "Colores de las pestañas");
                        let edit_id = id.with("tabcol-edit");
                        let mut editing: Option<usize> = ui.data(|d| d.get_temp(edit_id)).flatten();
                        let cols = t.tab_colors_with(&self.settings.tab_colors);
                        let mut x = x_ctl;
                        for (k, name) in ["Código", "Cabeceras", "Documentos"].into_iter().enumerate() {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0 + bh * 0.6;
                            let r = Rect::from_min_size(pos2(x, y), vec2(w, bh));
                            let on = editing == Some(k);
                            let resp = ui.interact(r, id.with(("tabcol", k)), Sense::click());
                            let rad = lk.radius.min(bh * 0.5);
                            ui.painter().rect_filled(r, rad, if on { crate::theme::mix(t.surface, cols[k], 0.25) } else if resp.hovered() { t.raised } else { t.surface });
                            ui.painter().rect_stroke(r, rad, egui::Stroke::new(if on { 1.5 } else { 1.0 }, if on { cols[k] } else { t.border }), egui::StrokeKind::Inside);
                            let sw = Rect::from_center_size(pos2(r.left() + 12.0 + bh * 0.25, r.center().y), vec2(bh * 0.5, bh * 0.5));
                            ui.painter().rect_filled(sw, 4.0, cols[k]);
                            ui.painter().text(pos2(sw.right() + 8.0, r.center().y), Align2::LEFT_CENTER, tr(name), ui_bold(s), t.fg);
                            if resp.clicked() {
                                editing = if on { None } else { Some(k) };
                            }
                            x += w + 10.0;
                        }
                        if let Some(k) = editing {
                            y += row_h;
                            // Una paleta, el del tema y cualquier otro con el selector.
                            const PALETTE: [u32; 12] = [0xE5484D, 0xF76B15, 0xFFC53D, 0x46A758, 0x12A594, 0x00A2C7, 0x0090FF, 0x3E63DD, 0x8E4EC6, 0xD6409F, 0xAD7F58, 0x8B8D98];
                            let mut x = x_ctl;
                            let d = bh * 0.8;
                            for (i, v) in PALETTE.iter().enumerate() {
                                let c = crate::theme::rgb(*v);
                                let r = Rect::from_center_size(pos2(x + d * 0.5, y + bh * 0.5), vec2(d, d));
                                let resp = ui.interact(r, id.with(("tabpal", i)), Sense::click());
                                let sel = cols[k] == c && !self.settings.tab_colors[k].is_empty();
                                ui.painter().rect_filled(r.shrink(if resp.hovered() { 0.0 } else { 1.5 }), 5.0, c);
                                if sel {
                                    ui.painter().rect_stroke(r.expand(2.0), 6.0, egui::Stroke::new(2.0, t.fg), egui::StrokeKind::Inside);
                                }
                                if resp.clicked() {
                                    self.settings.tab_colors[k] = crate::theme::to_hex(c);
                                    changed = true;
                                }
                                x += d + 6.0;
                            }
                            x += 6.0;
                            // El selector de egui, para cualquier color.
                            let mut rgbv = [cols[k].r(), cols[k].g(), cols[k].b()];
                            let pr = Rect::from_min_size(pos2(x, y + (bh - d) * 0.5), vec2(d * 1.6, d));
                            let presp = ui.scope_builder(egui::UiBuilder::new().max_rect(pr), |ui| {
                                ui.spacing_mut().interact_size = pr.size();
                                egui::color_picker::color_edit_button_srgb(ui, &mut rgbv)
                            });
                            if presp.inner.changed() {
                                self.settings.tab_colors[k] = crate::theme::to_hex(egui::Color32::from_rgb(rgbv[0], rgbv[1], rgbv[2]));
                                changed = true;
                            }
                            presp.inner.on_hover_text(tr("Cualquier otro color"));
                            x += d * 1.6 + 12.0;
                            let w = text_w(ui.painter(), &tr("El del tema"), ui_bold(s)) + 30.0;
                            let is_theme = self.settings.tab_colors[k].is_empty();
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("tabtheme", k)), "El del tema", &lk, true, is_theme).clicked() && !is_theme {
                                self.settings.tab_colors[k].clear();
                                changed = true;
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(edit_id, editing));
                        y += row_h;
                        }
                        if sub_k == 2 {
                        label(ui, y, "Pantalla completa (F11)");
                        let mut x = x_ctl;
                        for (code, name) in [("window", "Toda la ventana"), ("editor", "Solo el editor y la terminal")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = self.settings.f11_mode == code || (code == "window" && self.settings.f11_mode != "editor");
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("f11mode", code)), name, &lk, true, on).clicked() && !on {
                                self.settings.f11_mode = code.to_string();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        if self.settings.f11_mode == "editor" && self.settings.agent_panel {
                            y += row_h;
                            let (c, _) = checkbox(ui, pos2(x_ctl, y), bh, id.with("f11agent"), "Con la barra del agente de IA", &mut self.settings.f11_agent, &lk);
                            changed |= c;
                        }
                        y += row_h;
                        // El orden de los botones de las barras: se arrastran.
                        label(ui, y, "Orden de los botones");
                        ui.painter().text(pos2(x_ctl, y + bh * 0.5), Align2::LEFT_CENTER, tr("Arrastra un botón para cambiarlo de sitio"), ui_font(s * 0.9), t.muted);
                        y += row_h;
                        let right = rect.right() - 30.0;
                        for (bar_k, (bar_name, all)) in [("Barra de arriba", crate::chrome::TOP_BUTTONS), ("Barra de abajo (a la izquierda)", crate::chrome::BOTTOM_BUTTONS)].into_iter().enumerate() {
                            ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(bar_name), ui_bold(s * 0.95), t.fg);
                            let saved = if bar_k == 0 { &mut self.settings.top_buttons } else { &mut self.settings.bottom_buttons };
                            let def_w = text_w(ui.painter(), &tr("Por defecto"), ui_font(s)) + 24.0;
                            let dr = Rect::from_min_size(pos2(right - def_w, y), vec2(def_w, bh));
                            if button(ui, dr, id.with(("order-def", bar_k)), "Por defecto", &lk, !saved.is_empty(), false).clicked() {
                                saved.clear();
                                changed = true;
                            }
                            y += bh + 8.0;
                            let mut order = crate::chrome::bar_order(saved, all);
                            // Las fichas, en filas que caben.
                            let mut rects = Vec::new();
                            let (mut cx, mut cy) = (x_label, y);
                            for key in &order {
                                let (_, name, _) = all.iter().find(|(k, _, _)| k == key).copied().unwrap_or(("", "", Icon::Plus));
                                let w = text_w(ui.painter(), &tr(name), ui_font(s)) + s * 1.2 + 30.0;
                                if cx + w > right && cx > x_label {
                                    cx = x_label;
                                    cy += bh + 8.0;
                                }
                                rects.push(Rect::from_min_size(pos2(cx, cy), vec2(w, bh)));
                                cx += w + 8.0;
                            }
                            let mut dragging = None;
                            for (i, key) in order.iter().enumerate() {
                                let (_, name, icon) = all.iter().find(|(k, _, _)| k == key).copied().unwrap_or(("", "", Icon::Plus));
                                let r = rects[i];
                                let resp = ui.interact(r, id.with(("order", bar_k, *key)), Sense::click_and_drag());
                                let held = resp.dragged();
                                if held {
                                    dragging = Some(i);
                                }
                                let rad = lk.radius.min(bh * 0.5);
                                ui.painter().rect_filled(r, rad, if held { alpha(t.accent, 0.25) } else if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
                                ui.painter().rect_stroke(r, rad, egui::Stroke::new(1.0, if held { t.accent } else { t.border }), egui::StrokeKind::Inside);
                                let isz = s * 1.2;
                                draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 10.0 + isz * 0.5, r.center().y), vec2(isz, isz)), icon, t.fg, t.fg);
                                ui.painter().text(pos2(r.left() + 16.0 + isz, r.center().y), Align2::LEFT_CENTER, tr(name), ui_font(s), t.fg);
                                if resp.hovered() || held {
                                    ui.ctx().set_cursor_icon(if held { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                                }
                            }
                            // Al pasar por encima de otro, se cambian de sitio.
                            if let (Some(i), Some(p)) = (dragging, ui.input(|i| i.pointer.interact_pos())) {
                                if let Some(j) = rects.iter().position(|r| r.contains(p)).filter(|j| *j != i) {
                                    let k = order.remove(i);
                                    order.insert(j, k);
                                    *saved = order.iter().map(|k| k.to_string()).collect();
                                    changed = true;
                                }
                            }
                            y = rects.last().map(|r| r.bottom()).unwrap_or(y) + 18.0;
                        }
                        }
                        if sub_k == 3 {
                        label(ui, y, "Se ve en el editor");
                        let st = &mut self.settings;
                        changed |= check(ui, &mut y, "minimap", "Minimapa a la derecha del texto", &mut st.minimap);
                        changed |= check(ui, &mut y, "hidden", "Archivos ocultos en el explorador", &mut st.show_hidden);
                        changed |= check(ui, &mut y, "guides", "Guías de sangría", &mut st.indent_guides);
                        changed |= check(ui, &mut y, "sticky", "Cabecera fija con el bloque donde estás", &mut st.sticky_header);
                        changed |= check(ui, &mut y, "crumbs", "Ruta y símbolos sobre el editor", &mut st.breadcrumbs);
                        changed |= check(ui, &mut y, "colors", "Muestras de los colores (#hex, rgb)", &mut st.css_colors);
                        changed |= check(ui, &mut y, "rainbow", "Cada pareja de paréntesis de un color", &mut st.rainbow);
                        changed |= check(ui, &mut y, "unicode", "Marcar caracteres invisibles o que engañan", &mut st.unicode_marks);
                        changed |= check(ui, &mut y, "preview_follow", "La vista previa al lado sigue al cursor", &mut st.preview_follow);
                        changed |= check(ui, &mut y, "hints", "Tipos deducidos al final de la línea (servidor de lenguaje)", &mut st.inlay_hints);
                        changed |= check(ui, &mut y, "values", "Al depurar, los valores de las variables junto al código", &mut st.debug_values);
                        changed |= check(ui, &mut y, "refcounts", "Cuántas veces se usa cada función (servidor de lenguaje)", &mut st.ref_counts);
                        }
                    }
                    1 => {
                        if ed_k == 0 {
                        label(ui, y, "Líneas largas");
                        let mut wrap = self.settings.wrap;
                        if checkbox(ui, pos2(x_ctl, y), bh, id.with("wrap"), "Ajustarlas al ancho de la ventana", &mut wrap, &lk).0 {
                            self.actions.push(Action::ToggleWrap);
                        }
                        y += row_h;
                        label(ui, y, "Margen derecho");
                        let m = self.settings.margin;
                        let v = if m == 0 { tr("No").into_owned() } else { format!("{m} col.") };
                        if let Some(d) = stepper(ui, &lk, pos2(x_ctl, y), bh, id.with("margin"), &v, m == 0) {
                            self.settings.margin = match d {
                                0 => 0,
                                1 if m == 0 => 80,
                                1 => (m + 10).min(200),
                                _ if m <= 40 => 0,
                                _ => m - 10,
                            };
                            changed = true;
                        }
                        y += row_h;
                        label(ui, y, "Teclado");
                        let mut x = x_ctl;
                        for (vim, name) in [(false, "Normal"), (true, "Vim")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = self.settings.vim == vim;
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("keymode", vim)), name, &lk, true, on).clicked() && !on {
                                self.settings.vim = vim;
                                self.vim.reset();
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        ui.painter().text(pos2(x + 4.0, y + bh * 0.5), Align2::LEFT_CENTER, tr("Vim: modos Normal, Insertar y Visual; :w, :q, /buscar…"), ui_font(s * 0.9), lk.t.muted);
                        y += row_h;
                        let st = &mut self.settings;
                        label(ui, y, "Al escribir");
                        changed |= check(ui, &mut y, "snipsug", "Sugerir los esqueletos (if, switch, for…) al escribir", &mut st.suggest_snippets);
                        changed |= check(ui, &mut y, "pairs", "Cerrar solos los paréntesis y las comillas", &mut st.auto_pairs);
                        changed |= check(ui, &mut y, "emmet", "Emmet con Tab en HTML y CSS", &mut st.emmet);
                        changed |= check(ui, &mut y, "linked", "Cambiar a la vez la etiqueta de apertura y la de cierre (HTML, XML)", &mut st.linked_tags);
                        y += 6.0;
                        label(ui, y, "Ortografía");
                        changed |= check(ui, &mut y, "spell", "Corregir la ortografía (textos y comentarios, con hunspell)", &mut st.spell_check);
                        if st.spell_check {
                            let fr = Rect::from_min_size(pos2(x_ctl + 28.0, y), vec2(200.0, bh));
                            if crate::widgets::field(ui, fr, id.with("spell-lang"), &mut st.spell_lang, "es_ES", &lk, false).changed() {
                                changed = true;
                            }
                            ui.painter().text(pos2(fr.right() + 12.0, fr.center().y), Align2::LEFT_CENTER, tr("diccionario (es_ES, en_US… o una ruta)"), ui_font(s * 0.9), lk.t.muted);
                            y += row_h;
                        }
                        }
                        if ed_k == 1 {
                        let st = &mut self.settings;
                        label(ui, y, "Ficheros nuevos");
                        changed |= check(ui, &mut y, "templates", "Con su plantilla (el main de C, la guarda de un .h…)", &mut st.templates);
                        if st.templates {
                            let fr = Rect::from_min_size(pos2(x_ctl + 28.0, y), vec2(200.0, bh));
                            if crate::widgets::field(ui, fr, id.with("license"), &mut st.license, "MIT, GPL-3.0-or-later…", &lk, false).changed() {
                                changed = true;
                            }
                            ui.painter().text(pos2(fr.right() + 12.0, fr.center().y), Align2::LEFT_CENTER, tr("licencia de la cabecera (vacía: sin cabecera)"), ui_font(s * 0.9), lk.t.muted);
                            y += row_h;
                        }
                        y += 6.0;
                        label(ui, y, "Al guardar");
                        changed |= check(ui, &mut y, "trim", "Quitar los espacios del final de las líneas", &mut st.trim_on_save);
                        changed |= check(ui, &mut y, "format", "Dar formato (rustfmt, clang-format, prettier…)", &mut st.format_on_save);
                        changed |= check(ui, &mut y, "autosave", "Guardar solo al dejar de escribir", &mut st.autosave);
                        y += 6.0;
                        }
                        if ed_k == 2 {
                        let st = &mut self.settings;
                        label(ui, y, "Git");
                        changed |= check(ui, &mut y, "gutter", "Marcas de cambios en el margen", &mut st.git_gutter);
                        changed |= check(ui, &mut y, "blame", "Autor del último cambio de la línea", &mut st.inline_blame);
                        y += 6.0;
                        label(ui, y, "Notas");
                        changed |= check(ui, &mut y, "notes", "Botón de las notas en la barra lateral", &mut st.notes);
                        changed |= check(ui, &mut y, "runbtn", "Botón para ejecutar, compilar y depurar el fichero", &mut st.run_button);
                        y += 6.0;
                        label(ui, y, "Tareas");
                        changed |= check(ui, &mut y, "savetask", "Guardar los ficheros antes de una tarea", &mut st.save_before_task);
                        changed |= check(ui, &mut y, "notifytask", "Avisar en el escritorio cuando acaba una tarea larga (más de 10 s)", &mut st.notify_tasks);
                        y += 6.0;
                        }
                        if ed_k == 1 {
                        let st = &mut self.settings;
                        label(ui, y, "Al salir");
                        changed |= check(ui, &mut y, "session", "Recordar la sesión, también lo que no se ha guardado", &mut st.restore_session);
                        changed |= check(ui, &mut y, "history", "Guardar una copia de cada fichero al guardarlo (historial local)", &mut st.local_history);
                        changed |= check(ui, &mut y, "trust", "Preguntar si se confía en una carpeta antes de arrancar sus herramientas", &mut st.ask_trust);
                        }
                        if ed_k == 2 {
                        label(ui, y, "La terminal se abre");
                        let mut x = x_ctl;
                        for (in_file, name) in [(false, "En el proyecto"), (true, "En la carpeta del fichero")] {
                            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 30.0;
                            let on = self.settings.terminal_in_file_dir == in_file;
                            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), id.with(("termdir", in_file)), name, &lk, true, on).clicked() && !on {
                                self.settings.terminal_in_file_dir = in_file;
                                changed = true;
                            }
                            x += w + 10.0;
                        }
                        }
                    }
                    2 => {
                        label(ui, y, "Panel de agentes");
                        let st = &mut self.settings;
                        changed |= check(ui, &mut y, "agent", "Mostrar el botón del agente en la barra de abajo", &mut st.agent_panel);
                        changed |= check(ui, &mut y, "pdfmcp", "Darle al agente las herramientas de PDF de Cid (leer, anotar, rellenar, juntar…)", &mut st.agent_pdf_tools);
                        y += 6.0;
                        self.ai_settings(ui, &mut y, x_label, x_ctl, bh, row_h, &lk, id, &mut changed);
                    }
                    3 => {
                        self.remote_settings(ui, &mut y, rect, x_label, x_ctl, bh, row_h, &lk, id, &mut changed);
                    }
                    _ => {
                        ui.painter().text(
                            pos2(x_label, y + bh * 0.5),
                            Align2::LEFT_CENTER,
                            tr("Pulsa un atajo y luego la combinación nueva · Retroceso: ninguno · Esc: dejarlo"),
                            ui_font(s * 0.92),
                            t.muted,
                        );
                        y += row_h;
                        // En dos o tres columnas, según quepan: el nombre a la
                        // izquierda (recortado si no cabe) y su atajo a la derecha.
                        let avail = rect.right() - 30.0 - x_label;
                        let cols = if avail >= 1080.0 { 3 } else if avail >= 640.0 { 2 } else { 1 };
                        let cgap = 34.0;
                        let cw = (avail - cgap * (cols - 1) as f32) / cols as f32;
                        let kw = (cw * 0.42).clamp(120.0, 175.0);
                        for (i, c) in crate::keys::COMMANDS.iter().enumerate() {
                            let col = i % cols;
                            if col == 0 && i > 0 {
                                y += bh + 8.0;
                            }
                            let x0 = x_label + col as f32 * (cw + cgap);
                            lit(ui, y, c.name);
                            let custom = self.settings.keys.contains_key(c.name);
                            let reset_w = bh;
                            let kx = x0 + cw - reset_w - 6.0 - kw;
                            let mut job = egui::text::LayoutJob::simple_singleline(tr(c.name).into_owned(), ui_font(s), t.fg);
                            job.wrap.max_width = kx - x0 - 10.0;
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            let g = ui.painter().layout_job(job);
                            let gh = g.size().y;
                            let elided = g.elided;
                            let name_r = Rect::from_min_size(pos2(x0, y), vec2(kx - x0 - 10.0, bh));
                            ui.painter().galley(pos2(x0, y + (bh - gh) * 0.5), g, t.fg);
                            if elided {
                                ui.interact(name_r, id.with(("keyname", i)), Sense::hover()).on_hover_text(tr(c.name));
                            }
                            let cur = crate::keys::current(c.name, c.keys);
                            let capturing = self.key_capture == Some(c.name);
                            let shown = if capturing {
                                tr("Pulsa la combinación…").into_owned()
                            } else if cur.is_empty() {
                                tr("Ninguno").into_owned()
                            } else {
                                cur.clone()
                            };
                            let r = Rect::from_min_size(pos2(kx, y), vec2(kw, bh));
                            let resp = button(ui, r, id.with(("key", i)), &shown, &lk, true, capturing);
                            if resp.clicked() {
                                self.key_capture = if capturing { None } else { Some(c.name) };
                            }
                            // Si otro tiene el mismo atajo, una marca en el botón y el aviso al pasar.
                            if let Some(other) = (!cur.is_empty()).then(|| crate::keys::taken_by(&cur, c.name)).flatten() {
                                ui.painter().circle_filled(pos2(r.right() - 5.0, r.top() + 5.0), 3.5, t.warn);
                                resp.on_hover_text(format!("{} «{}»", tr("También es de"), tr(other)));
                            }
                            if custom {
                                let rr = Rect::from_min_size(pos2(r.right() + 6.0, y), vec2(reset_w, bh));
                                let tip = format!("{} ({})", tr("De fábrica"), c.keys);
                                if crate::widgets::icon_button(ui, rr, id.with(("keydef", i)), Icon::Undo, &lk, false, true).on_hover_text(tip).clicked() {
                                    self.settings.keys.remove(c.name);
                                    changed = true;
                                }
                            }
                        }
                        y += bh + 8.0;
                    }
                }
                }
                // Lo que mide la página y la rueda.
                let content = y + self.settings_scroll - top + row_h;
                let max = (content - area.height()).max(0.0);
                if let Some((_, _, jump)) = &mut self.settings_flash {
                    // Cuando ya se dibuja su página.
                    if let (true, Some(fy)) = (*jump, found_y.get()) {
                        *jump = false;
                        self.settings_scroll = (fy + self.settings_scroll - top - area.height() * 0.35).clamp(0.0, max);
                    }
                    ui.ctx().request_repaint();
                }
                if !self.theme_drop && ui.rect_contains_pointer(area) {
                    let d = ui.input(|i| i.smooth_scroll_delta.y);
                    self.settings_scroll -= d;
                }
                self.settings_scroll = self.settings_scroll.clamp(0.0, max);
                if max > 0.0 {
                    // Una barrita que dice por dónde se va.
                    let h = area.height() * area.height() / content;
                    let ty = area.top() + (area.height() - h) * (self.settings_scroll / max);
                    ui.painter().rect_filled(Rect::from_min_size(pos2(area.right() - 8.0, ty), vec2(4.0, h)), 2.0, alpha(t.fg, 0.25));
                }
                if changed {
                    self.settings.save();
                }
                ui.painter().text(
                    rect.left_bottom() + vec2(30.0, -24.0 - bh * 0.5),
                    Align2::LEFT_CENTER,
                    tr("Se guarda al momento · Esc: cerrar"),
                    ui_font(s),
                    t.muted,
                );
                let r = Rect::from_min_size(rect.right_bottom() - vec2(30.0 + 110.0, 24.0 + bh), vec2(110.0, bh));
                if outline_button(ui, r, id.with("close"), "Cerrar", &lk, true).clicked() {
                    close = true;
                }
            }
            Dialog::About => {
                let rect = dialog_frame(ui, full, vec2(560.0, 545.0f32.min(full.height() - 20.0)), &lk, id, "");
                let c = rect.center();
                draw_icon(ui.painter(), Rect::from_center_size(pos2(c.x, rect.top() + 86.0), vec2(110.0, 110.0)), Icon::Logo, t.accent, t.vnc);
                ui.painter().text(pos2(c.x, rect.top() + 170.0), Align2::CENTER_CENTER, format!("{APP_NAME}."), ui_bold(s * 1.5), t.fg);
                // «0.5.0» → «0.5», y su fecha.
                let ver = env!("CARGO_PKG_VERSION").trim_end_matches(".0");
                let lines: [(String, egui::FontId, egui::Color32); 4] = [
                    (format!("{} {ver} · {}", tr("Versión"), tr(RELEASE_DATE)), ui_font(s), t.muted),
                    (tr("Cid, un editor de texto IDE completo, ligero y libre.").into_owned(), ui_font(s), t.fg),
                    (format!("© 2026 Julio Albisua · {}", tr("hecho en Rust")), ui_font(s), t.fg),
                    (tr("Licencia Pública General de GNU, versión 3 (GPL v3)").into_owned(), ui_bold(s), t.fg),
                ];
                let mut y = rect.top() + 202.0;
                for (text, font, color) in lines {
                    ui.painter().text(pos2(c.x, y), Align2::CENTER_CENTER, text, font, color);
                    y += s * 1.7;
                }
                // El aviso de siempre: tal cual, sin garantía.
                let mut job = egui::text::LayoutJob::simple(tr(WARRANTY).into_owned(), ui_font(s * 0.85), t.muted, rect.width() - 80.0);
                job.halign = egui::Align::Center;
                let warranty = ui.painter().layout_job(job);
                let wh = warranty.size().y;
                ui.painter().galley(pos2(c.x, y - s * 0.4), warranty, t.muted);
                // El código y la licencia, en el navegador.
                let links = [("Código fuente", env!("CARGO_PKG_REPOSITORY").to_string()), ("Texto de la licencia", "https://www.gnu.org/licenses/gpl-3.0.html".to_string())];
                let ly = y - s * 0.4 + wh + s * 1.2;
                let widths: Vec<f32> = links.iter().map(|(l, _)| text_w(ui.painter(), &tr(l), ui_font(s))).collect();
                let mut lx = c.x - (widths.iter().sum::<f32>() + 30.0 * (links.len() - 1) as f32) * 0.5;
                for ((label, url), w) in links.iter().zip(widths) {
                    let lr = Rect::from_min_size(pos2(lx, ly - s * 0.7), vec2(w, s * 1.4));
                    let resp = ui.interact(lr, id.with(("about-link", label)), Sense::click());
                    let color = if resp.hovered() { t.fg } else { t.accent };
                    ui.painter().text(pos2(lx, ly), Align2::LEFT_CENTER, tr(label), ui_font(s), color);
                    ui.painter().hline(lx..=lx + w, ly + s * 0.65, Stroke::new(1.0, color));
                    if resp.clicked() {
                        let _ = crate::sys::open_url(url);
                    }
                    resp.on_hover_text(url);
                    lx += w + 30.0;
                }
                let r = Rect::from_center_size(pos2(c.x, rect.bottom() - 24.0 - bh * 0.5), vec2(110.0, bh));
                if outline_button(ui, r, id.with("close"), "Cerrar", &lk, true).clicked() || enter {
                    close = true;
                }
            }
            Dialog::Confirm { text, buttons } => {
                let font = ui_font(s * 1.05);
                let galley = ui.painter().layout(text.clone(), font, t.fg, (full.width() - 160.0).clamp(300.0, 760.0));
                // Que quepan los botones.
                let bw: f32 = buttons.iter().map(|(l, _, _)| text_w(ui.painter(), l, ui_bold(s)) + 44.0).sum::<f32>() + text_w(ui.painter(), &tr("Cancelar"), ui_bold(s)) + 44.0 + 60.0;
                let size = vec2((galley.size().x + 70.0).max(520.0).max(bw).min(full.width() - 20.0), galley.size().y + 150.0 - s);
                let rect = dialog_frame(ui, full, size, &lk, id, "");
                ui.painter().galley(rect.min + vec2(30.0, 32.0), galley, t.fg);
                let mut x = rect.right() - 30.0;
                let y = rect.bottom() - 26.0 - bh;
                let mut all: Vec<(String, Option<Action>, bool)> = vec![(if buttons.is_empty() { "Cerrar" } else { "Cancelar" }.into(), None, buttons.is_empty())];
                all.extend(buttons.iter().rev().map(|(l, a, p)| (l.clone(), Some(a.clone()), *p)));
                for (i, (label, action, primary)) in all.into_iter().enumerate() {
                    let w = text_w(ui.painter(), &label, ui_bold(s)) + 34.0;
                    let r = Rect::from_min_size(pos2(x - w, y), vec2(w, bh));
                    x -= w + 10.0;
                    let hit = outline_button(ui, r, id.with(("b", i)), &label, &lk, primary).clicked();
                    if hit || (primary && enter) {
                        if let Some(a) = action {
                            self.actions.push(a);
                        }
                        close = true;
                    }
                }
            }
            Dialog::Prompt { title, value, kind, first } => {
                let rect = dialog_frame(ui, full, vec2(480.0, 190.0), &lk, id, title);
                let fid = id.with("prompt-field");
                let fr = Rect::from_min_size(rect.min + vec2(26.0, 66.0), vec2(rect.width() - 52.0, (s * 2.5).round()));
                field(ui, fr, fid, value, "", &lk, false);
                if *first {
                    *first = false;
                    ui.memory_mut(|m| m.request_focus(fid));
                }
                let y = rect.bottom() - 24.0 - bh;
                let ok = Rect::from_min_size(pos2(rect.right() - 26.0 - 110.0, y), vec2(110.0, bh));
                let cancel = Rect::from_min_size(pos2(ok.left() - 120.0, y), vec2(110.0, bh));
                if outline_button(ui, cancel, id.with("cancel"), "Cancelar", &lk, false).clicked() {
                    close = true;
                }
                if outline_button(ui, ok, id.with("ok"), "Aceptar", &lk, true).clicked() || enter {
                    self.prompt_done(kind.clone(), value.clone());
                    close = true;
                }
            }
            Dialog::Picker { title, filter, items, sel, scroll, first, quick, cache } => {
                let wide = *quick || items.iter().any(|(l, _)| l.contains('\t'));
                let rect = dialog_frame(ui, full, vec2(if wide { 680.0f32 } else { 440.0 }.min(full.width() - 40.0), 560.0f32.min(full.height() - 40.0)), &lk, id, title);
                let fid = id.with("picker-field");
                let fr = Rect::from_min_size(rect.min + vec2(24.0, 60.0), vec2(rect.width() - 48.0, (s * 2.5).round()));
                let before = filter.clone();
                let hint = if *quick { "Nombre del fichero · :línea · #función" } else { "Filtrar…" };
                field(ui, fr, fid, filter, hint, &lk, false);
                if *first || !ui.memory(|m| m.has_focus(fid)) {
                    *first = false;
                    ui.memory_mut(|m| m.request_focus(fid));
                }
                if *filter != before {
                    *sel = 0;
                    *scroll = 0.0;
                }
                let needle = filter.trim().to_string();
                // `:N` en abrir rápido: ir a esa línea.
                let goto_line = if *quick { needle.strip_prefix(':').and_then(|n| n.trim().parse::<usize>().ok()) } else { None };
                if cache.as_ref().is_none_or(|(f, _)| *f != needle) {
                    // «#» busca símbolos solo en «Abrir rápido»; en las demás listas es una letra más.
                    let symbols = *quick && needle.starts_with('#');
                    let mut scored: Vec<(i32, usize, Vec<usize>)> = Vec::new();
                    for (i, (label, _)) in items.iter().enumerate() {
                        if *quick && label.starts_with('#') != symbols {
                            continue;
                        }
                        let (name, rest) = label.split_once('\t').unwrap_or((label.as_str(), ""));
                        let n = if symbols { needle.trim_start_matches('#') } else { needle.as_str() };
                        let hit = if symbols { crate::palette::fuzzy(n, name.strip_prefix('#').unwrap_or(name)).map(|(s, h)| (s, h.into_iter().map(|k| k + 1).collect())) } else { crate::palette::fuzzy(n, name) };
                        match hit {
                            Some((sc, h)) => scored.push((sc, i, h)),
                            // Si no casa el nombre, la ruta (y vale menos).
                            None => {
                                let by_path = !rest.is_empty() && !symbols && crate::palette::fuzzy(n, &format!("{rest}/{name}")).is_some();
                                if by_path {
                                    scored.push((-1000, i, vec![]));
                                }
                            }
                        }
                    }
                    if !needle.is_empty() {
                        scored.sort_by_key(|(sc, i, _)| (std::cmp::Reverse(*sc), *i));
                    }
                    scored.truncate(3000);
                    *cache = Some((needle.clone(), scored.into_iter().map(|(_, i, h)| (i, h)).collect()));
                }
                let matched: Vec<(usize, Vec<usize>)> = if goto_line.is_some() { vec![] } else { cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default() };
                let shown: Vec<usize> = matched.iter().map(|(i, _)| *i).collect();
                let list = Rect::from_min_max(pos2(rect.left() + 24.0, fr.bottom() + 10.0), rect.max - vec2(24.0, 22.0));
                let row_h = (s * 2.0).round();
                let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
                if down && *sel + 1 < shown.len() {
                    *sel += 1;
                }
                if up && *sel > 0 {
                    *sel -= 1;
                }
                *sel = (*sel).min(shown.len().saturating_sub(1));
                if up || down {
                    let y = *sel as f32 * row_h;
                    if y < *scroll {
                        *scroll = y;
                    } else if y + row_h > *scroll + list.height() {
                        *scroll = y + row_h - list.height();
                    }
                }
                if ui.rect_contains_pointer(list) {
                    *scroll -= ui.input(|i| i.smooth_scroll_delta().y);
                }
                *scroll = scroll.clamp(0.0, (shown.len() as f32 * row_h - list.height()).max(0.0));
                let p = ui.painter_at(list);
                let first_row = (*scroll / row_h) as usize;
                let mut chosen = None;
                for (k, &i) in shown.iter().enumerate().skip(first_row).take((list.height() / row_h) as usize + 2) {
                    let r = Rect::from_min_size(pos2(list.left(), list.top() + k as f32 * row_h - *scroll), vec2(list.width(), row_h));
                    let resp = ui.interact(r.intersect(list), id.with(("item", i)), Sense::click());
                    if k == *sel {
                        p.rect_filled(r, lk.radius.min(6.0), t.accent);
                    } else if resp.hovered() {
                        p.rect_filled(r, lk.radius.min(6.0), t.raised);
                    }
                    let on = k == *sel;
                    let (name, rest) = items[i].0.split_once('\t').unwrap_or((items[i].0.as_str(), ""));
                    let mut rw = 0.0;
                    if !rest.is_empty() {
                        let rest = elide(&p, rest, ui_font(s * 0.92), r.width() * 0.45);
                        rw = text_w(&p, &rest, ui_font(s * 0.92)) + 16.0;
                        p.text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, rest, ui_font(s * 0.92), if on { t.on_accent } else { t.muted });
                    }
                    // Las letras que casan, en otro color.
                    let mut job = egui::text::LayoutJob::default();
                    let hits = &matched[k].1;
                    for (ci, ch) in name.chars().enumerate() {
                        let hit = hits.contains(&ci);
                        let color = if on { t.on_accent } else if hit { t.accent } else { t.fg };
                        let font = if hit || on { ui_bold(s) } else { ui_font(s) };
                        job.append(&ch.to_string(), 0.0, egui::TextFormat::simple(font, color));
                    }
                    job.wrap.max_width = (r.width() - rw - 24.0).max(20.0);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let g = p.layout_job(job);
                    p.galley(pos2(r.left() + 12.0, r.center().y - g.size().y * 0.5), g, t.fg);
                    if resp.clicked() {
                        chosen = Some(i);
                    }
                }
                if let Some(n) = goto_line {
                    let label = format!("{} {n}", tr("Ir a la línea"));
                    p.text(pos2(list.left() + 12.0, list.top() + row_h * 0.5), Align2::LEFT_CENTER, label, ui_font(s), t.fg);
                    if enter {
                        self.actions.push(Action::GotoLineN(n.saturating_sub(1)));
                        close = true;
                    }
                } else if enter {
                    chosen = shown.get(*sel).copied();
                } else if shown.is_empty() && !needle.is_empty() {
                    p.text(pos2(list.left() + 12.0, list.top() + row_h * 0.5), Align2::LEFT_CENTER, tr("Nada coincide"), ui_font(s), t.muted);
                }
                if let Some(i) = chosen {
                    self.actions.push(items[i].1.clone());
                    close = true;
                }
            }
            Dialog::Event(f) => {
                if self.event_form_ui(ui, full, f, &lk, id, enter, bh) {
                    close = true;
                }
            }
            Dialog::Gallery(g) => {
                if self.gallery_ui(ui, full, g, &lk, id, enter, bh) {
                    // Si ha abierto otro (el del nombre del fichero), ese se queda.
                    if self.dialog.is_some() {
                        return;
                    }
                    close = true;
                }
            }
            Dialog::Print(pd) => {
                // Esc con una lista abierta solo cierra la lista.
                if esc && pd.list_open() {
                    close = false;
                    pd.close_list();
                }
                if self.print_ui(ui, full, pd, &lk, id, enter, bh) {
                    if self.dialog.is_some() {
                        return;
                    }
                    close = true;
                }
            }
            Dialog::Pdf(pd) => {
                if self.pdf_dlg_ui(ui, full, pd, &lk, id, enter, bh) {
                    if self.dialog.is_some() {
                        return;
                    }
                    close = true;
                } else if self.dialog.is_some() {
                    // Ha abierto otro (elegir el certificado).
                    return;
                }
            }
            Dialog::Merge(mv) => {
                if self.merge_ui(ui, full, mv, &lk, id, bh) {
                    close = true;
                }
            }
            Dialog::Procs(pv) => {
                if self.procs_ui(ui, full, pv, &lk, id, bh) {
                    close = true;
                }
            }
            Dialog::File(fd) => match self.file_dialog_ui(ui, full, fd, &lk, id, enter, bh) {
                crate::filedialog::Outcome::Stay => {}
                crate::filedialog::Outcome::Close => close = true,
                crate::filedialog::Outcome::Replaced => return,
            },
        }
        if !close {
            self.dialog = Some(dialog);
        } else {
            crate::app::release_focus(ui.ctx());
        }
        let _ = widgets::mono;
    }
}

pub fn expand_home(path: &str) -> String {
    match (path.strip_prefix('~'), crate::sys::home()) {
        (Some(rest), Some(home)) => format!("{}{rest}", home.display()),
        _ => path.to_string(),
    }
}

/// Las secciones de Apariencia.
const APPEARANCE_SECTIONS: [(&str, Icon); 4] = [("Tema y colores", Icon::Eye), ("Texto e idioma", Icon::Edit), ("Ventana y barras", Icon::Sidebar), ("Editor", Icon::Outline)];

/// Las secciones de «Ajustes del editor».
const EDITOR_SECTIONS: [(&str, Icon); 3] = [("Escritura", Icon::Edit), ("Ficheros y guardado", Icon::Save), ("Git y herramientas", Icon::Git)];

/// En qué sección de «Ajustes del editor» está una opción (por su grupo).
fn editor_section(group: &str) -> u8 {
    match group {
        "Líneas largas" | "Margen derecho" | "Teclado" | "Al escribir" | "Ortografía" => 0,
        "Ficheros nuevos" | "Al guardar" | "Al salir" => 1,
        _ => 2,
    }
}

/// En qué sección de Apariencia está una opción (por su grupo).
fn appearance_section(group: &str) -> u8 {
    match group {
        "Tema" | "Colores de las pestañas" => 0,
        "Tipografía del editor" | "Tipografía de la interfaz" | "Tamaño de letra del editor" | "Tamaño de letra de la interfaz" | "Idioma" => 1,
        "Se ve en el editor" => 3,
        _ => 2,
    }
}

const SETTINGS_PAGES: [&str; 5] = ["Apariencia", "Ajustes del editor", "Modelos de IA", "Sesiones remotas", "Atajos de teclado"];

/// Todas las opciones de Ajustes, para buscarlas: (página, grupo, texto).
/// Una prueba mira que no falte ninguna de las que se dibujan.
const SETTINGS_INDEX: &[(u8, &str, &str)] = &[
    (0, "Tema", "Tema"),
    (0, "Tipografía del editor", "Tipografía del editor"),
    (0, "Tipografía de la interfaz", "Tipografía de la interfaz"),
    (0, "Tamaño de letra del editor", "Tamaño de letra del editor"),
    (0, "Tamaño de letra de la interfaz", "Tamaño de letra de la interfaz"),
    (0, "Redondez de las esquinas", "Redondez de las esquinas"),
    (0, "Idioma", "Idioma"),
    (0, "Botones de la ventana", "Botones de la ventana"),
    (0, "Posición de los botones de la ventana", "Posición de los botones de la ventana"),
    (0, "Botones de arriba", "Botones de arriba"),
    (0, "Logo de Cid", "Logo de Cid"),
    (0, "Posición del menú de Cid", "Posición del menú de Cid"),
    (0, "Colores de las pestañas", "Colores de las pestañas"),
    (0, "Pantalla completa (F11)", "Pantalla completa (F11)"),
    (0, "Pantalla completa (F11)", "Con la barra del agente de IA"),
    (0, "Orden de los botones", "Orden de los botones"),
    (0, "Se ve en el editor", "Se ve en el editor"),
    (0, "Se ve en el editor", "Minimapa a la derecha del texto"),
    (0, "Se ve en el editor", "Archivos ocultos en el explorador"),
    (0, "Se ve en el editor", "Guías de sangría"),
    (0, "Se ve en el editor", "Cabecera fija con el bloque donde estás"),
    (0, "Se ve en el editor", "Ruta y símbolos sobre el editor"),
    (0, "Se ve en el editor", "Muestras de los colores (#hex, rgb)"),
    (0, "Se ve en el editor", "Cada pareja de paréntesis de un color"),
    (0, "Se ve en el editor", "La vista previa al lado sigue al cursor"),
    (0, "Se ve en el editor", "Tipos deducidos al final de la línea (servidor de lenguaje)"),
    (0, "Se ve en el editor", "Al depurar, los valores de las variables junto al código"),
    (0, "Se ve en el editor", "Marcar caracteres invisibles o que engañan"),
    (0, "Se ve en el editor", "Cuántas veces se usa cada función (servidor de lenguaje)"),
    (1, "Líneas largas", "Líneas largas"),
    (1, "Líneas largas", "Ajustarlas al ancho de la ventana"),
    (1, "Margen derecho", "Margen derecho"),
    (1, "Teclado", "Teclado"),
    (1, "Teclado", "Vim"),
    (1, "Al escribir", "Al escribir"),
    (1, "Al escribir", "Sugerir los esqueletos (if, switch, for…) al escribir"),
    (1, "Al escribir", "Cerrar solos los paréntesis y las comillas"),
    (1, "Al escribir", "Emmet con Tab en HTML y CSS"),
    (1, "Al escribir", "Cambiar a la vez la etiqueta de apertura y la de cierre (HTML, XML)"),
    (1, "Ortografía", "Ortografía"),
    (1, "Ortografía", "Corregir la ortografía (textos y comentarios, con hunspell)"),
    (1, "Al guardar", "Al guardar"),
    (1, "Al guardar", "Quitar los espacios del final de las líneas"),
    (1, "Al guardar", "Dar formato (rustfmt, clang-format, prettier…)"),
    (1, "Al guardar", "Guardar solo al dejar de escribir"),
    (1, "Git", "Git"),
    (1, "Git", "Marcas de cambios en el margen"),
    (1, "Git", "Autor del último cambio de la línea"),
    (1, "Notas", "Notas"),
    (1, "Notas", "Botón de las notas en la barra lateral"),
    (1, "Notas", "Botón para ejecutar, compilar y depurar el fichero"),
    (1, "Tareas", "Tareas"),
    (1, "Tareas", "Guardar los ficheros antes de una tarea"),
    (1, "Ficheros nuevos", "Ficheros nuevos"),
    (1, "Ficheros nuevos", "Con su plantilla (el main de C, la guarda de un .h…)"),
    (1, "Ficheros nuevos", "licencia de la cabecera (vacía: sin cabecera)"),
    (1, "Tareas", "Avisar en el escritorio cuando acaba una tarea larga (más de 10 s)"),
    (1, "Al salir", "Al salir"),
    (1, "Al salir", "Recordar la sesión, también lo que no se ha guardado"),
    (1, "Al salir", "Guardar una copia de cada fichero al guardarlo (historial local)"),
    (1, "Al salir", "Preguntar si se confía en una carpeta antes de arrancar sus herramientas"),
    (1, "La terminal se abre", "La terminal se abre"),
    (2, "Panel de agentes", "Panel de agentes"),
    (2, "Panel de agentes", "Mostrar el botón del agente en la barra de abajo"),
    (2, "Panel de agentes", "Darle al agente las herramientas de PDF de Cid (leer, anotar, rellenar, juntar…)"),
    (2, "Agente", "Agente"),
    (2, "Agente", "GitHub Copilot"),
    (2, "Agente", "OpenCode"),
    (2, "Agente", "Codex"),
    (2, "Agente", "Gemini"),
    (2, "Agente", "Antigravity"),
    (2, "Modelo", "Modelo"),
    (2, "Permisos del agente", "Permisos del agente"),
    (2, "Contexto", "Contexto"),
    (2, "Contexto", "Decirle qué fichero y líneas tienes abiertos"),
    (2, "Última instrucción", "Última instrucción"),
    (2, "Última instrucción", "Dejarla fija arriba mientras se lee la respuesta"),
    (2, "Última instrucción", "Líneas que se ven de ella"),
    (2, "Mensaje siguiente", "Mensaje siguiente"),
    (2, "Mensaje siguiente", "Que Claude proponga qué escribirle después (Tab lo pone)"),
    (2, "Al mandar un mensaje", "Al mandar un mensaje"),
    (2, "Al mandar un mensaje", "Guardar antes lo que tengas sin guardar"),
    (2, "Órdenes que solo miran", "Órdenes que solo miran"),
    (2, "Órdenes que solo miran", "Permitirlas sin preguntar (ls, grep, git status…)"),
    (2, "Avisos del agente", "Avisos del agente"),
    (2, "Avisos del agente", "Avisar en el escritorio cuando acaba o te necesita, si estás en otra ventana"),
    (2, "Cambios del agente", "Cambios del agente"),
    (2, "Cambios del agente", "Marcarlos en el editor, para conservarlos o deshacerlos uno a uno"),
    (2, "Puntos de control", "Puntos de control"),
    (2, "Puntos de control", "Guardar cómo estaba todo el proyecto en cada mensaje (con git, sin tocar la rama)"),
    (2, "Herramientas del editor", "Herramientas del editor"),
    (2, "Herramientas del editor", "Que el agente use lo que sabe Cid: errores, usos, renombrar, pruebas y depurar"),
    (2, "Herramientas del editor", "Y que use el programa que está haciendo: pulsar y escribir en él (pide permiso)"),
    (2, "Resumen del turno", "Resumen del turno"),
    (2, "Resumen del turno", "Al acabar el agente, una tarjeta con lo que ha cambiado, para comprobarlo y probarlo"),
    (2, "El plan del proyecto", "El plan del proyecto"),
    (2, "El plan del proyecto", "Guardar el plan que apruebes en .cid/plan.md y marcar cada objetivo cuando pase su prueba"),
    (2, "Memoria del proyecto", "Memoria del proyecto"),
    (2, "Memoria del proyecto", "Cuando le corriges algo, ofrecer apuntarlo en CLAUDE.md o AGENTS.md"),
    (2, "Este proyecto", "Este proyecto"),
    (2, "Este proyecto", "Comprobar solo cada turno y, si falla, devolvérselo (3 veces como mucho)"),
    (2, "Este proyecto", "Guardar cada turno que pase en una rama aparte (cid/…), sin tocar la tuya"),
    (2, "Este proyecto", "Al acabar cada turno, ejecutarlo sin que se vea y enseñar el antes y el después"),
    (2, "Este proyecto", "Cómo se comprueba"),
    (2, "Este proyecto", "Cómo se ejecuta"),
    (2, "Sugerencias al escribir", "Sugerencias al escribir"),
    (2, "Sugerencias al escribir", "Que la IA sugiera mientras escribes código"),
    (2, "Próxima edición", "Próxima edición"),
    (2, "Próxima edición", "Proponer también el cambio siguiente, aunque sea en otras líneas (con Claude)"),
    (2, "Preguntas sueltas", "Preguntas sueltas"),
    (2, "Programa", "Programa"),
    (2, "Otros agentes", "Otros agentes"),
    (3, "Sesiones remotas", "Sesiones remotas"),
    (3, "Sesiones remotas", "Máquina"),
    (3, "Sesiones remotas", "Puerto"),
    (3, "Sesiones remotas", "Clave privada"),
    (3, "Sesiones remotas", "Carpeta remota"),
];

/// Sin mayúsculas ni tildes.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            c => c,
        })
        .collect()
}

/// Las opciones que tienen todas las palabras buscadas (en lo que se ve o en español, o en su grupo).
fn settings_search(query: &str) -> Vec<(u8, &'static str, &'static str)> {
    let words: Vec<String> = fold(query).split_whitespace().map(String::from).collect();
    // Y cada orden de la página de atajos.
    let cmds = crate::keys::COMMANDS.iter().map(|c| (4u8, "Atajos de teclado", c.name));
    SETTINGS_INDEX
        .iter()
        .copied()
        .chain(cmds)
        .filter(|(_, group, text)| {
            let hay = fold(&format!("{text} {} {group} {}", tr(text), tr(group)));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn index_has_every_option() {
        let src = [include_str!("dialogs.rs"), include_str!("agent.rs")].concat();
        let re = regex::Regex::new(r#"(?:label\(ui, \*?y, |check\(ui, &mut y, "[a-z0-9]+", |checkbox\(ui, pos2\(x_ctl, \*?y\), bh, id\.with\("[a-z0-9-]+"\), )"([^"]+)""#).unwrap();
        let mut n = 0;
        for c in re.captures_iter(&src) {
            let text = &c[1];
            n += 1;
            assert!(SETTINGS_INDEX.iter().any(|e| e.2 == text), "falta en SETTINGS_INDEX: {text}");
        }
        assert!(n > 30);
        assert!(settings_search("parentesis color").iter().any(|e| e.2 == "Cada pareja de paréntesis de un color"));
        assert!(settings_search("TERMINAL").iter().any(|e| e.2 == "La terminal se abre"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submenus_do_not_cover_their_menu() {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 600.0));
        // Cabe a la derecha.
        assert_eq!(menu_left(300.0, 400.0, full, Some(100.0)), 300.0);
        // No cabe: a la izquierda, acabando donde empieza su menú.
        assert_eq!(menu_left(990.0, 400.0, full, Some(700.0)), 303.0);
        // A ningún lado: al borde con más sitio.
        assert_eq!(menu_left(700.0, 560.0, full, Some(450.0)), 4.0);
        assert_eq!(menu_left(500.0, 560.0, full, Some(200.0)), 436.0);
        // El menú principal solo se arrima al borde.
        assert_eq!(menu_left(900.0, 300.0, full, None), 696.0);
    }
}
