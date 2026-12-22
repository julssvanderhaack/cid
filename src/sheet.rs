//! Las hojas de cálculo (Excel `.xlsx`, `.xlsm`, `.xlsb`, `.xls` y
//! LibreOffice `.ods`), para leerlas: cada hoja como una tabla con sus
//! columnas A, B, C… y sus filas, la barra de arriba con lo que hay en la
//! celda (o su fórmula) y las hojas abajo. Se eligen celdas y se copian
//! (con tabuladores, para pegarlas en otra hoja). Las fórmulas no se
//! recalculan: se ve el resultado que guardó el programa que las hizo.
//!
//! Los CSV y TSV usan la misma vista con el ojo (como la vista previa de un
//! Markdown): el texto sigue siendo el fichero y se edita como siempre.

use crate::viewsel::ViewMenu;
use crate::widgets::{text_w, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Key, Rect, Sense, Stroke, Ui, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// Una hoja de cálculo que Cid sabe leer.
pub fn is_sheet(path: &Path) -> bool {
    path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "xlsx" | "xlsm" | "xlsb" | "xls" | "xla" | "xlam" | "ods"))
}

/// Un CSV o un TSV (por su nombre).
pub fn is_csv(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".csv") || n.ends_with(".tsv") || n.ends_with(".tab")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    /// Un número o una fecha: va a la derecha, como en las hojas de cálculo.
    pub num: bool,
}

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
    /// Las fórmulas, por (fila, columna): «=SUMA(A1:A3)».
    pub formulas: HashMap<(usize, usize), String>,
    pub cols: usize,
    /// El ancho de cada columna (con la letra al 100 %), medido al verla.
    widths: Vec<f32>,
}

impl Sheet {
    fn new(name: String, rows: Vec<Vec<Cell>>, formulas: HashMap<(usize, usize), String>) -> Self {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        Self { name, rows, formulas, cols, widths: vec![] }
    }

    fn cell(&self, r: usize, c: usize) -> Option<&Cell> {
        self.rows.get(r).and_then(|row| row.get(c))
    }
}

const MAX_ROWS: usize = 1_000_000;

/// A, B… Z, AA, AB…
pub fn col_name(mut c: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.iter().rev().collect()
}

/// Un número como lo enseña una hoja: sin «.0» de más y, en español, con coma.
fn fmt_num(f: f64) -> String {
    let s = if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else if f != 0.0 && (f.abs() >= 1e15 || f.abs() < 1e-6) {
        format!("{f:e}")
    } else {
        let s = format!("{f:.10}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if crate::i18n::english() {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Días desde 1970 → (año, mes, día).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe as i64 + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Una fecha de Excel (días desde el 30-12-1899, con la hora en la parte decimal).
fn fmt_date(serial: f64) -> String {
    let days = serial.floor() as i64;
    let secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let time = if s != 0 { format!("{h:02}:{mi:02}:{s:02}") } else { format!("{h:02}:{mi:02}") };
    if days == 0 {
        return time;
    }
    let (y, m, d) = civil(days - 25_569);
    let date = if crate::i18n::english() { format!("{y}-{m:02}-{d:02}") } else { format!("{d:02}/{m:02}/{y}") };
    if secs == 0 {
        date
    } else {
        format!("{date} {time}")
    }
}

/// Una fecha ISO («2026-12-01», «2026-12-01T18:30:00») como las de Excel.
fn fmt_iso(s: &str) -> String {
    let (date, time) = s.split_once('T').unwrap_or((s, ""));
    let p: Vec<&str> = date.split('-').collect();
    let (Some(y), Some(m), Some(d)) = (p.first(), p.get(1), p.get(2)) else { return s.to_string() };
    if y.len() != 4 || crate::i18n::english() {
        return s.replace('T', " ");
    }
    let time = time.trim_end_matches(":00").trim_end_matches(".000");
    let time = if time == "00:00" || time.is_empty() { String::new() } else { format!(" {}", time.get(..5).unwrap_or(time)) };
    format!("{d}/{m}/{y}{time}")
}

fn fmt_duration(days: f64) -> String {
    let secs = (days * 86_400.0).round() as i64;
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn to_cell(d: &calamine::Data) -> Cell {
    use calamine::Data;
    match d {
        Data::Int(i) => Cell { text: i.to_string(), num: true },
        Data::Float(f) => Cell { text: fmt_num(*f), num: true },
        Data::String(s) => Cell { text: s.clone(), num: false },
        Data::Bool(b) => Cell { text: crate::i18n::tr(if *b { "VERDADERO" } else { "FALSO" }).into_owned(), num: false },
        Data::DateTime(dt) => Cell { text: if dt.is_duration() { fmt_duration(dt.as_f64()) } else { fmt_date(dt.as_f64()) }, num: true },
        Data::DateTimeIso(s) => Cell { text: fmt_iso(s), num: true },
        Data::DurationIso(s) => Cell { text: s.clone(), num: true },
        Data::Error(e) => Cell { text: e.to_string(), num: false },
        Data::Empty => Cell::default(),
    }
}

/// Lee todas las hojas de un libro.
pub fn load_book(path: &Path) -> Result<Vec<Sheet>, String> {
    use calamine::Reader;
    let mut wb = calamine::open_workbook_auto(path).map_err(|e| format!("{}: {e}", crate::i18n::tr("no es una hoja de cálculo que se pueda leer")))?;
    let mut out = Vec::new();
    for name in wb.sheet_names() {
        let Ok(range) = wb.worksheet_range(&name) else { continue };
        let (r0, c0) = range.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
        let mut rows: Vec<Vec<Cell>> = vec![vec![]; r0.min(MAX_ROWS)];
        for row in range.rows().take(MAX_ROWS.saturating_sub(r0)) {
            let mut v: Vec<Cell> = vec![Cell::default(); c0];
            v.extend(row.iter().map(to_cell));
            while v.last().is_some_and(|c| c.text.is_empty()) {
                v.pop();
            }
            rows.push(v);
        }
        while rows.last().is_some_and(|r| r.is_empty()) {
            rows.pop();
        }
        let mut formulas = HashMap::new();
        if let Ok(fr) = wb.worksheet_formula(&name) {
            let (fr0, fc0) = fr.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
            for (r, row) in fr.rows().enumerate() {
                for (c, f) in row.iter().enumerate() {
                    if !f.is_empty() {
                        formulas.insert((fr0 + r, fc0 + c), format!("={f}"));
                    }
                }
            }
        }
        out.push(Sheet::new(name, rows, formulas));
    }
    if out.is_empty() {
        return Err(crate::i18n::tr("el libro no tiene hojas que se puedan leer").into_owned());
    }
    Ok(out)
}

/// El separador de un CSV: el que más sale (fuera de comillas) en sus primeras líneas.
fn delimiter(text: &str) -> char {
    let head: String = text.lines().take(20).collect::<Vec<_>>().join("\n");
    let count = |d: char| {
        let mut q = false;
        head.chars().filter(|&c| {
            if c == '"' {
                q = !q;
            }
            !q && c == d
        })
        .count()
    };
    [',', ';', '\t', '|'].into_iter().max_by_key(|&d| count(d)).filter(|&d| count(d) > 0).unwrap_or(',')
}

/// Un CSV (con comillas, comillas dobladas y saltos dentro de las comillas).
pub fn parse_csv(text: &str, tab: bool) -> Vec<Vec<Cell>> {
    let d = if tab { '\t' } else { delimiter(text) };
    let num = |s: &str| {
        let t = s.trim();
        !t.is_empty() && (t.parse::<f64>().is_ok() || t.replacen(',', ".", 1).parse::<f64>().is_ok() && t.matches(',').count() == 1)
    };
    let mut rows = Vec::new();
    let mut row: Vec<Cell> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let push = |row: &mut Vec<Cell>, field: &mut String| {
        let f = std::mem::take(field);
        row.push(Cell { num: num(&f), text: f });
    };
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == d {
            push(&mut row, &mut field);
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            push(&mut row, &mut field);
            rows.push(std::mem::take(&mut row));
            if rows.len() >= MAX_ROWS {
                return rows;
            }
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        push(&mut row, &mut field);
        rows.push(row);
    }
    rows
}

pub struct SheetView {
    pub path: PathBuf,
    /// Un CSV visto como tabla (el fichero se sigue editando como texto).
    pub csv: bool,
    /// La versión del texto del CSV con la que se hizo la tabla.
    pub version: u64,
    sheets: Vec<Sheet>,
    pub cur: usize,
    pub error: Option<String>,
    rx: Option<Receiver<Result<Vec<Sheet>, String>>>,
    pub zoom: f32,
    scroll: Vec2,
    /// Lo elegido: de `anchor` a `cursor` (fila, columna).
    anchor: (usize, usize),
    cursor: (usize, usize),
    dragging: Option<u8>, // 0 celdas, 1 columnas, 2 filas
    reveal: bool,
    pub want_all: bool,
    pub context: Option<ViewMenu>,
    tabs_scroll: f32,
}

impl SheetView {
    fn empty(path: &Path, csv: bool) -> Self {
        Self {
            path: path.to_path_buf(),
            csv,
            version: 0,
            sheets: vec![],
            cur: 0,
            error: None,
            rx: None,
            zoom: 1.0,
            scroll: Vec2::ZERO,
            anchor: (0, 0),
            cursor: (0, 0),
            dragging: None,
            reveal: false,
            want_all: false,
            context: None,
            tabs_scroll: 0.0,
        }
    }

    /// Un libro: se lee en otro hilo.
    pub fn open(path: &Path, ctx: &egui::Context) -> Self {
        let mut v = Self::empty(path, false);
        let (tx, rx) = channel();
        let (p, c) = (path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| load_book(&p)).unwrap_or_else(|_| Err(crate::i18n::tr("no es una hoja de cálculo que se pueda leer").into_owned()));
            let _ = tx.send(r);
            c.request_repaint();
        });
        v.rx = Some(rx);
        v
    }

    /// Un CSV, con el texto de ahora.
    pub fn from_csv(path: &Path, text: &str, version: u64) -> Self {
        let mut v = Self::empty(path, true);
        v.set_csv(text, version);
        v
    }

    pub fn set_csv(&mut self, text: &str, version: u64) {
        let tab = self.path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "tsv" | "tab"));
        let name = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.sheets = vec![Sheet::new(name, parse_csv(text, tab), HashMap::new())];
        self.cur = 0;
        self.version = version;
        let (r, c) = self.size();
        self.anchor = (self.anchor.0.min(r.saturating_sub(1)), self.anchor.1.min(c.saturating_sub(1)));
        self.cursor = (self.cursor.0.min(r.saturating_sub(1)), self.cursor.1.min(c.saturating_sub(1)));
    }

    /// La hoja que se ve, para imprimirla: su nombre y sus filas.
    pub fn current(&self) -> Option<(String, Vec<Vec<Cell>>)> {
        self.sheets.get(self.cur).map(|s| (s.name.clone(), s.rows.clone()))
    }

    pub fn step_zoom(&mut self, d: i32) {
        self.zoom = if d == 0 { 1.0 } else { (self.zoom * 1.1f32.powi(d)).clamp(0.4, 4.0) };
    }

    /// Filas y columnas de la hoja que se ve.
    fn size(&self) -> (usize, usize) {
        self.sheets.get(self.cur).map(|s| (s.rows.len(), s.cols)).unwrap_or((0, 0))
    }

    fn range(&self) -> ((usize, usize), (usize, usize)) {
        let (a, b) = (self.anchor, self.cursor);
        ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
    }

    /// Lo elegido, con tabuladores entre celdas y un salto entre filas.
    pub fn selection_text(&self) -> String {
        let Some(sh) = self.sheets.get(self.cur) else { return String::new() };
        let ((r0, c0), (r1, c1)) = self.range();
        let mut out = String::new();
        for r in r0..=r1.min(sh.rows.len().saturating_sub(1)) {
            if r > r0 {
                out.push('\n');
            }
            let row: Vec<&str> = (c0..=c1).map(|c| sh.cell(r, c).map_or("", |x| x.text.as_str())).collect();
            out.push_str(&row.join("\t"));
        }
        out
    }

    /// Dibuja la hoja. Devuelve si se ha pulsado en ella.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, keys: bool) -> bool {
        let t = lk.t.clone();
        if let Some(rx) = &self.rx {
            if let Ok(r) = rx.try_recv() {
                self.rx = None;
                match r {
                    Ok(s) => self.sheets = s,
                    Err(e) => self.error = Some(e),
                }
            }
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.bg);
        let s = lk.size;
        if self.rx.is_some() || self.error.is_some() || self.sheets.is_empty() {
            let (msg, col) = match &self.error {
                Some(e) => (e.clone(), t.red),
                None if self.rx.is_some() => (crate::i18n::tr("Leyendo…").into_owned(), t.muted),
                None => (crate::i18n::tr("Vacío").into_owned(), t.muted),
            };
            p.text(rect.center(), Align2::CENTER_CENTER, msg, ui_font(s), col);
            return false;
        }
        let font = ui_font(s * 0.95 * self.zoom);
        let bold = ui_bold(s * 0.9 * self.zoom);
        let rh = (s * 0.95 * self.zoom * 1.75).round().max(10.0);
        // Los anchos de las columnas (una vez por hoja).
        {
            let base = ui_font(s * 0.95);
            let sh = &mut self.sheets[self.cur];
            if sh.widths.len() != sh.cols.max(1) {
                let mut w = vec![0.0f32; sh.cols.max(1)];
                for row in sh.rows.iter().take(400) {
                    for (c, cell) in row.iter().enumerate() {
                        if !cell.text.is_empty() {
                            let first = cell.text.lines().next().unwrap_or("");
                            let tw = if first.len() > 60 { 320.0 } else { text_w(&p, first, base.clone()) };
                            w[c] = w[c].max(tw);
                        }
                    }
                }
                sh.widths = w.into_iter().map(|x| (x + 16.0).clamp(56.0, 320.0)).collect();
            }
        }
        let multi = !self.csv || self.sheets.len() > 1;
        let bar_h = (s * 2.1).round();
        let tabs_h = if multi { (s * 2.1).round() } else { 0.0 };
        // Arriba: la celda y lo que tiene (o su fórmula).
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), bar_h));
        let tabs = Rect::from_min_max(pos2(rect.left(), rect.bottom() - tabs_h), rect.max);
        let (nrows, ncols) = self.size();
        let row_head = (text_w(&p, &format!("{}", nrows.max(1) * 10), font.clone()) + 14.0).max(36.0 * self.zoom);
        let grid = Rect::from_min_max(pos2(rect.left(), bar.bottom()), pos2(rect.right(), tabs.top()));
        let cells = Rect::from_min_max(pos2(grid.left() + row_head, grid.top() + rh), grid.max);
        let widths: Vec<f32> = self.sheets[self.cur].widths.iter().map(|w| (w * self.zoom).round()).collect();
        let mut xs = Vec::with_capacity(widths.len() + 1);
        xs.push(0.0f32);
        for w in &widths {
            xs.push(xs.last().copied().unwrap_or(0.0) + w);
        }
        let total_w = *xs.last().unwrap_or(&0.0);
        let total_h = nrows as f32 * rh;
        // Desplazarse: la rueda y el touchpad (Mayús + rueda, de lado).
        let resp = ui.interact(grid, ui.scope_id().with(("sheet", self.path.as_path())), Sense::click_and_drag());
        if interactive && ui.rect_contains_pointer(grid) {
            let (d, shift, zd) = ui.input(|i| (i.smooth_scroll_delta(), i.modifiers.shift, i.zoom_delta()));
            if (zd - 1.0).abs() > 0.0005 {
                self.zoom = (self.zoom * zd).clamp(0.4, 4.0);
            } else if shift && d.x == 0.0 {
                self.scroll.x -= d.y;
            } else {
                self.scroll -= d;
            }
        }
        let max = vec2((total_w - cells.width() + 40.0).max(0.0), (total_h - cells.height() + rh * 2.0).max(0.0));
        // Llevar a la vista la celda del cursor (tras moverlo con el teclado).
        if self.reveal {
            self.reveal = false;
            let (r, c) = self.cursor;
            let (x0, x1) = (xs.get(c).copied().unwrap_or(0.0), xs.get(c + 1).copied().unwrap_or(0.0));
            let (y0, y1) = (r as f32 * rh, (r + 1) as f32 * rh);
            if x0 < self.scroll.x {
                self.scroll.x = x0;
            } else if x1 > self.scroll.x + cells.width() {
                self.scroll.x = x1 - cells.width();
            }
            if y0 < self.scroll.y {
                self.scroll.y = y0;
            } else if y1 > self.scroll.y + cells.height() {
                self.scroll.y = y1 - cells.height();
            }
        }
        self.scroll = vec2(self.scroll.x.clamp(0.0, max.x), self.scroll.y.clamp(0.0, max.y));
        let scroll = self.scroll;
        // Qué celda hay en un punto (o la más cercana).
        let col_at = |x: f32| -> usize {
            let gx = x - cells.left() + scroll.x;
            xs.partition_point(|&v| v <= gx).saturating_sub(1).min(ncols.saturating_sub(1))
        };
        let row_at = |y: f32| -> usize { (((y - cells.top() + scroll.y) / rh).max(0.0) as usize).min(nrows.saturating_sub(1)) };
        let mut clicked = false;
        if interactive && nrows > 0 && ncols > 0 {
            let (pos, shift) = ui.input(|i| (i.pointer.interact_pos(), i.modifiers.shift));
            // Debajo o a la derecha de la tabla no hay celdas que elegir.
            let outside = pos.is_some_and(|m| m.y > cells.top() + total_h - scroll.y || m.x > cells.left() + total_w - scroll.x);
            // El inicio del arrastre llega después de la pulsación. No
            // reiniciar el ancla al cruzar el umbral ni con el clic derecho.
            let primary = egui::PointerButton::Primary;
            let start = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
            if (start || resp.clicked_by(primary)) && !outside {
                if let Some(m) = ui.input(|i| i.pointer.press_origin()).or(pos) {
                    clicked = true;
                    let (kind, cell) = if m.y < cells.top() && m.x < cells.left() {
                        (3, (0, 0))
                    } else if m.y < cells.top() {
                        (1, (0, col_at(m.x)))
                    } else if m.x < cells.left() {
                        (2, (row_at(m.y), 0))
                    } else {
                        (0, (row_at(m.y), col_at(m.x)))
                    };
                    match kind {
                        3 => self.want_all = true,
                        1 => {
                            if !shift {
                                self.anchor = (0, cell.1);
                            }
                            self.cursor = (nrows - 1, cell.1);
                        }
                        2 => {
                            if !shift {
                                self.anchor = (cell.0, 0);
                            }
                            self.cursor = (cell.0, ncols - 1);
                        }
                        _ => {
                            if !shift {
                                self.anchor = cell;
                            }
                            self.cursor = cell;
                        }
                    }
                    self.dragging = Some(kind.min(2) as u8);
                }
            }
            if resp.dragged_by(primary) || resp.drag_stopped_by(primary) {
                if let (Some(m), Some(kind)) = (pos, self.dragging) {
                    match kind {
                        1 => self.cursor = (nrows - 1, col_at(m.x)),
                        2 => self.cursor = (row_at(m.y), ncols - 1),
                        _ => self.cursor = (row_at(m.y), col_at(m.x)),
                    }
                    // Al salirse por un borde, la hoja se desplaza.
                    let edge = 24.0;
                    if m.y > cells.bottom() - edge {
                        self.scroll.y += rh * 0.5;
                    } else if m.y < cells.top() + edge && kind != 1 {
                        self.scroll.y -= rh * 0.5;
                    }
                    if m.x > cells.right() - edge {
                        self.scroll.x += 12.0;
                    } else if m.x < cells.left() + edge && kind != 2 {
                        self.scroll.x -= 12.0;
                    }
                    ui.ctx().request_repaint();
                }
            }
            if !resp.is_pointer_button_down_on() {
                self.dragging = None;
            }
            if resp.secondary_clicked() {
                clicked = true;
                if let Some(m) = pos {
                    // Fuera de lo elegido, el clic derecho elige esa celda.
                    if m.x >= cells.left() && m.y >= cells.top() {
                        let cell = (row_at(m.y), col_at(m.x));
                        let ((r0, c0), (r1, c1)) = self.range();
                        if !(r0..=r1).contains(&cell.0) || !(c0..=c1).contains(&cell.1) {
                            self.anchor = cell;
                            self.cursor = cell;
                        }
                    }
                    self.context = Some(ViewMenu { at: m, copy: Some(self.selection_text()), ..Default::default() });
                }
            }
        }
        if self.want_all {
            self.want_all = false;
            self.anchor = (0, 0);
            self.cursor = (nrows.saturating_sub(1), ncols.saturating_sub(1));
        }
        // El teclado: flechas (con Mayús, se amplía), páginas, inicio y fin, copiar.
        if keys && interactive && nrows > 0 && ncols > 0 {
            let page = ((cells.height() / rh) as usize).saturating_sub(1).max(1);
            let evs = ui.input(|i| i.events.clone());
            let mut moved = None;
            for e in &evs {
                match e {
                    egui::Event::Copy => ui.ctx().copy_text(self.selection_text()),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        let (r, c) = self.cursor;
                        let to = match key {
                            Key::ArrowUp if modifiers.command => Some((0, c)),
                            Key::ArrowDown if modifiers.command => Some((nrows - 1, c)),
                            Key::ArrowLeft if modifiers.command => Some((r, 0)),
                            Key::ArrowRight if modifiers.command => Some((r, ncols - 1)),
                            Key::ArrowUp => Some((r.saturating_sub(1), c)),
                            Key::ArrowDown | Key::Enter => Some(((r + 1).min(nrows - 1), c)),
                            Key::ArrowLeft => Some((r, c.saturating_sub(1))),
                            Key::ArrowRight | Key::Tab => Some((r, (c + 1).min(ncols - 1))),
                            Key::PageUp => Some((r.saturating_sub(page), c)),
                            Key::PageDown => Some(((r + page).min(nrows - 1), c)),
                            Key::Home if modifiers.command => Some((0, 0)),
                            Key::End if modifiers.command => Some((nrows - 1, ncols - 1)),
                            Key::Home => Some((r, 0)),
                            Key::End => Some((r, ncols - 1)),
                            Key::A if modifiers.command => {
                                self.want_all = true;
                                None
                            }
                            _ => None,
                        };
                        if let Some(to) = to {
                            moved = Some((to, modifiers.shift && !matches!(key, Key::Enter | Key::Tab)));
                        }
                    }
                    _ => {}
                }
            }
            if let Some((to, extend)) = moved {
                self.cursor = to;
                if !extend {
                    self.anchor = to;
                }
                self.reveal = true;
                ui.ctx().request_repaint();
            }
        }
        let ((sr0, sc0), (sr1, sc1)) = self.range();
        // La barra de arriba.
        p.rect_filled(bar, 0.0, t.surface);
        p.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, t.border));
        let sh = &self.sheets[self.cur];
        let cref = if (sr0, sc0) == (sr1, sc1) { format!("{}{}", col_name(sc0), sr0 + 1) } else { format!("{}{}:{}{}", col_name(sc0), sr0 + 1, col_name(sc1), sr1 + 1) };
        let ref_w = text_w(&p, &cref, ui_bold(s * 0.9)).max(text_w(&p, "AA000", ui_font(s * 0.9))) + 20.0;
        p.text(pos2(bar.left() + 10.0, bar.center().y), Align2::LEFT_CENTER, &cref, ui_bold(s * 0.9), t.fg);
        p.vline(bar.left() + ref_w, bar.y_range().shrink(5.0), Stroke::new(1.0, t.border));
        let content = sh.formulas.get(&self.cursor).cloned().or_else(|| sh.cell(self.cursor.0, self.cursor.1).map(|c| c.text.replace('\n', " ⏎ "))).unwrap_or_default();
        let fx = sh.formulas.contains_key(&self.cursor);
        let cr = Rect::from_min_max(pos2(bar.left() + ref_w + 10.0, bar.top()), pos2(bar.right() - 8.0, bar.bottom()));
        let shown = crate::widgets::elide(&p, &content, ui_font(s * 0.9), cr.width());
        p.with_clip_rect(cr).text(pos2(cr.left(), cr.center().y), Align2::LEFT_CENTER, shown, if fx { egui::FontId::new(s * 0.9, egui::FontFamily::Monospace) } else { ui_font(s * 0.9) }, if fx { t.accent } else { t.fg });
        // La tabla: solo lo que se ve.
        let pc = p.with_clip_rect(cells);
        let first_r = (scroll.y / rh) as usize;
        let last_r = (((scroll.y + cells.height()) / rh) as usize + 1).min(nrows);
        let first_c = xs.partition_point(|&v| v <= scroll.x).saturating_sub(1);
        let last_c = xs.partition_point(|&v| v < scroll.x + cells.width()).min(ncols);
        let sel_fill = crate::theme::alpha(t.accent, 0.16);
        let grid_col = crate::theme::mix(t.border, t.bg, 0.35);
        for r in first_r..last_r {
            let y = cells.top() + r as f32 * rh - scroll.y;
            for c in first_c..last_c {
                let x = cells.left() + xs[c] - scroll.x;
                let cr = Rect::from_min_size(pos2(x, y), vec2(widths[c], rh));
                if (sr0..=sr1).contains(&r) && (sc0..=sc1).contains(&c) {
                    pc.rect_filled(cr, 0.0, sel_fill);
                }
                if let Some(cell) = sh.cell(r, c).filter(|c| !c.text.is_empty()) {
                    let first = cell.text.lines().next().unwrap_or("");
                    let inner = cr.shrink2(vec2(6.0, 0.0));
                    let (pos, al) = if cell.num { (pos2(inner.right(), inner.center().y), Align2::RIGHT_CENTER) } else { (pos2(inner.left(), inner.center().y), Align2::LEFT_CENTER) };
                    let col = if sh.formulas.contains_key(&(r, c)) { t.fg } else { crate::theme::mix(t.fg, t.muted, 0.15) };
                    pc.with_clip_rect(inner.intersect(cells)).text(pos, al, first, font.clone(), col);
                }
            }
        }
        // Las líneas de la rejilla.
        for r in first_r..=last_r {
            let y = cells.top() + r as f32 * rh - scroll.y;
            pc.hline(cells.left()..=(cells.left() + total_w - scroll.x).min(cells.right()), y, Stroke::new(1.0, grid_col));
        }
        for c in first_c..=last_c {
            let x = cells.left() + xs[c] - scroll.x;
            pc.vline(x, cells.top()..=(cells.top() + total_h - scroll.y).min(cells.bottom()), Stroke::new(1.0, grid_col));
        }
        // El cursor.
        if sr0 < nrows && sc0 < ncols {
            let (r, c) = self.cursor;
            if c < xs.len() - 1 {
                let cr = Rect::from_min_size(pos2(cells.left() + xs[c] - scroll.x, cells.top() + r as f32 * rh - scroll.y), vec2(widths[c], rh));
                pc.rect_stroke(cr, 0.0, Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
            }
        }
        // Las cabeceras: letras arriba y números a la izquierda.
        let head_bg = t.surface;
        let top = Rect::from_min_max(pos2(cells.left(), grid.top()), pos2(cells.right(), cells.top()));
        let left = Rect::from_min_max(pos2(grid.left(), cells.top()), pos2(cells.left(), cells.bottom()));
        p.rect_filled(top, 0.0, head_bg);
        p.rect_filled(left, 0.0, head_bg);
        p.rect_filled(Rect::from_min_max(grid.min, pos2(cells.left(), cells.top())), 0.0, head_bg);
        let ph = p.with_clip_rect(top);
        for c in first_c..last_c {
            let x = cells.left() + xs[c] - scroll.x;
            let hr = Rect::from_min_size(pos2(x, top.top()), vec2(widths[c], rh));
            let on = (sc0..=sc1).contains(&c);
            if on {
                ph.rect_filled(hr, 0.0, crate::theme::alpha(t.accent, 0.22));
            }
            ph.vline(x, hr.y_range(), Stroke::new(1.0, t.border));
            ph.text(hr.center(), Align2::CENTER_CENTER, col_name(c), bold.clone(), if on { t.fg } else { t.muted });
        }
        let pl = p.with_clip_rect(left);
        for r in first_r..last_r {
            let y = cells.top() + r as f32 * rh - scroll.y;
            let hr = Rect::from_min_size(pos2(left.left(), y), vec2(row_head, rh));
            let on = (sr0..=sr1).contains(&r);
            if on {
                pl.rect_filled(hr, 0.0, crate::theme::alpha(t.accent, 0.22));
            }
            pl.hline(hr.x_range(), y, Stroke::new(1.0, t.border));
            pl.text(pos2(hr.right() - 7.0, hr.center().y), Align2::RIGHT_CENTER, r + 1, font.clone(), if on { t.fg } else { t.muted });
        }
        p.hline(grid.x_range(), cells.top() - 0.5, Stroke::new(1.0, t.border));
        p.vline(cells.left() - 0.5, grid.y_range(), Stroke::new(1.0, t.border));
        // Las barras de desplazamiento (finas, solo si hace falta).
        let sbc = crate::theme::alpha(t.muted, 0.45);
        if max.y > 0.0 {
            let h = (cells.height() * cells.height() / (total_h + rh * 2.0)).max(24.0);
            let y = cells.top() + (cells.height() - h) * (scroll.y / max.y);
            p.rect_filled(Rect::from_min_size(pos2(cells.right() - 6.0, y), vec2(4.0, h)), 2.0, sbc);
        }
        if max.x > 0.0 {
            let w = (cells.width() * cells.width() / (total_w + 40.0)).max(24.0);
            let x = cells.left() + (cells.width() - w) * (scroll.x / max.x);
            p.rect_filled(Rect::from_min_size(pos2(x, cells.bottom() - 6.0), vec2(w, 4.0)), 2.0, sbc);
        }
        // Abajo, las hojas.
        if multi {
            p.rect_filled(tabs, 0.0, t.surface);
            p.hline(tabs.x_range(), tabs.top() + 0.5, Stroke::new(1.0, t.border));
            if interactive && ui.rect_contains_pointer(tabs) {
                let d = ui.input(|i| i.smooth_scroll_delta());
                self.tabs_scroll = (self.tabs_scroll - d.x - d.y).max(0.0);
            }
            let pt = p.with_clip_rect(tabs);
            let mut x = tabs.left() + 8.0 - self.tabs_scroll;
            let mut pick = None;
            for (i, sh) in self.sheets.iter().enumerate() {
                let w = text_w(&p, &sh.name, ui_font(s * 0.9)) + 24.0;
                let r = Rect::from_min_size(pos2(x, tabs.top() + 3.0), vec2(w, tabs_h - 6.0));
                let on = i == self.cur;
                let tr = ui.interact(r.intersect(tabs), ui.scope_id().with(("sheet-tab", i)), Sense::click());
                if on {
                    pt.rect_filled(r, 5.0, t.raised);
                    pt.hline(r.shrink2(vec2(6.0, 0.0)).x_range(), r.bottom() - 1.0, Stroke::new(2.0, t.accent));
                } else if tr.hovered() {
                    pt.rect_filled(r, 5.0, crate::theme::mix(t.surface, t.raised, 0.5));
                }
                pt.text(r.center(), Align2::CENTER_CENTER, &sh.name, if on { ui_bold(s * 0.9) } else { ui_font(s * 0.9) }, if on { t.fg } else { t.muted });
                if tr.clicked() {
                    pick = Some(i);
                }
                x += w + 4.0;
            }
            let room = (x + self.tabs_scroll - tabs.left() - tabs.width()).max(0.0);
            self.tabs_scroll = self.tabs_scroll.min(room);
            if let Some(i) = pick {
                clicked = true;
                if i != self.cur {
                    self.cur = i;
                    self.scroll = Vec2::ZERO;
                    self.anchor = (0, 0);
                    self.cursor = (0, 0);
                }
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrastrar_y_abrir_menu_conserva_las_filas() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
        let mut sheet = SheetView::from_csv(Path::new("tabla.tsv"), "uno\ta\ndos\tb\ntres\tc", 0);
        let mut frame = |events| {
            ctx.run_ui(egui::RawInput { screen_rect: Some(rect), events, ..Default::default() }, |ui| {
                sheet.ui(ui, rect, &lk, true, true);
            }).textures_delta.clear();
        };
        let button = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let (a, b) = (pos2(55.0, 63.0), pos2(55.0, 108.0));
        frame(vec![Event::PointerMoved(a)]);
        frame(vec![button(a, PointerButton::Primary, true)]);
        frame(vec![Event::PointerMoved(b)]);
        frame(vec![button(b, PointerButton::Primary, false)]);
        frame(vec![button(b, PointerButton::Secondary, true)]);
        frame(vec![button(b, PointerButton::Secondary, false)]);
        assert_eq!(sheet.selection_text(), "uno\ndos\ntres");
        assert_eq!(sheet.context.unwrap().copy.as_deref(), Some("uno\ndos\ntres"));
    }

    #[test]
    fn columnas_fechas_y_csv() {
        assert_eq!([0, 25, 26, 27, 701, 702].map(col_name), ["A", "Z", "AA", "AB", "ZZ", "AAA"]);
        // 45000 = 15-03-2023; con la hora, las 18:00.
        assert!(fmt_date(45000.0).contains("2023") && fmt_date(45000.0).contains("15"));
        assert!(fmt_date(45000.75).ends_with("18:00"));
        assert_eq!(fmt_duration(1.5), "36:00:00");
        assert_eq!(fmt_iso("2026-12-01"), "01/12/2026");
        assert_eq!(fmt_iso("2026-12-01T18:30:00"), "01/12/2026 18:30");
        let rows = parse_csv("pieza;precio\n\"Tornillo; M4\";0,05\n\"dice \"\"hola\"\"\nadiós\";3\n", false);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][0].text, "Tornillo; M4");
        assert!(rows[1][1].num && !rows[1][0].num);
        assert_eq!(rows[2][0].text, "dice \"hola\"\nadiós");
        let tsv = parse_csv("a\tb\n1\t2", true);
        assert_eq!((tsv.len(), tsv[1][1].text.as_str()), (2, "2"));
    }

    #[test]
    fn lee_un_xlsx() {
        let Ok(p) = std::env::var("CID_XLSX") else { return };
        let book = load_book(Path::new(&p)).unwrap();
        for sh in &book {
            println!("== {} ({} filas, {} columnas, {} fórmulas)", sh.name, sh.rows.len(), sh.cols, sh.formulas.len());
            for row in sh.rows.iter().take(8) {
                println!("{}", row.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" | "));
            }
            let mut f: Vec<_> = sh.formulas.iter().collect();
            f.sort();
            for (k, v) in f.iter().take(5) {
                println!("{}{} {v}", col_name(k.1), k.0 + 1);
            }
        }
    }
}
