//! La vista del editor: números de línea con las marcas de cambio (naranja
//! sin guardar, verde guardado, como Notepad++), el texto coloreado, la
//! selección, lo encontrado por Buscar, el cursor y las barras de
//! desplazamiento. Solo se componen las líneas que se ven.

use crate::buffer::Mark;
use crate::doc::{disp_col, src_col, Doc, TAB_W};
use crate::search::Match;
use crate::syntax::{Class, Span, Syntaxes};
use crate::theme::{alpha, mix, Theme};
use egui::text::{ByteIndex, CCursor, LayoutJob, LayoutSection, TextFormat};
use egui::{pos2, vec2, Align2, FontFamily, FontId, Galley, Key, Pos2, Rect, Sense, Ui};
use std::sync::Arc;
use std::time::Duration;

pub const SB_W: f32 = 10.0;
const PAD_X: f32 = 8.0;

pub struct EdCx<'a> {
    pub theme: &'a Theme,
    pub syn: &'a Syntaxes,
    pub font_size: f32,
    pub focused: bool,
    pub matches: &'a [Match],
    pub current: Option<usize>,
    /// Con un menú o un diálogo encima, el ratón no es suyo.
    pub interactive: bool,
    /// Donde está la lista del autocompletado: ahí los clics no son suyos.
    pub block: Option<Rect>,
    /// Ajustar las líneas largas al ancho de la vista.
    pub wrap: bool,
    /// Los errores y avisos del servidor LSP sobre este fichero.
    pub diags: &'a [crate::lsp::Diag],
    /// La columna del margen derecho (0: ninguno).
    pub margin: u32,
    /// Guías de sangría, minimapa, cabecera fija y colores CSS.
    pub guides: bool,
    pub minimap: bool,
    pub sticky: bool,
    pub colors: bool,
    /// Las marcas de git en el margen.
    pub git: bool,
    /// El autor del último cambio de una línea: (línea, texto).
    pub blame: Option<(usize, &'a str)>,
    /// Las palabras mal escritas y qué se mira.
    pub spell: Option<(crate::spell::Scope, &'a std::collections::HashSet<String>)>,
    /// Los puntos de parada (si el fichero puede tenerlos) y dónde está parado el depurador.
    pub breakpoints: Option<Option<&'a crate::breakpoint::Lines>>,
    pub exec: Option<usize>,
    /// Los paréntesis de un color por pareja.
    pub rainbow: bool,
    /// Las pruebas: (línea, sin probar / corriendo / bien o mal).
    pub tests: &'a [(usize, Option<Option<bool>>)],
    /// La cobertura: (línea, marca de gnatcov), en orden.
    pub coverage: &'a [(usize, u8)],
    /// La línea con bombilla (hay arreglos del servidor).
    pub bulb: Option<usize>,
    /// Las pistas de tipos al final de cada línea: (línea, texto), en orden.
    pub hints: &'a [(usize, String)],
    /// Con el depurador parado, lo que valen las variables de cada línea, en orden.
    pub values: &'a [(usize, String)],
    /// Marcar los caracteres invisibles o engañosos.
    pub unicode: bool,
    /// El cursor como un bloque (el modo Normal de Vim).
    pub block_caret: bool,
    /// Lo que propone la IA detrás del cursor (en gris).
    pub ghost: Option<&'a str>,
    /// Las líneas de las que hay que decir dónde caen, y las franjas de color
    /// de la IA: (primera, cuántas, color); con 0, donde se ha borrado algo.
    pub anchors: &'a [usize],
    pub bands: &'a [(usize, usize, egui::Color32)],
}

#[derive(Default)]
pub struct EdOut {
    pub clicked: bool,
    pub context: Option<Pos2>,
    /// Dónde está el cursor en la pantalla (su esquina de abajo), si se ve.
    pub caret: Option<Pos2>,
    /// La posición del texto que hay bajo el ratón, y dónde está el ratón.
    pub hover: Option<(usize, Pos2)>,
    /// Ctrl+clic: ir a la definición de lo pulsado.
    pub ctrl_click: bool,
    /// Se ha pulsado una muestra de color: (desde, hasta, color, dónde).
    pub color: Option<(usize, usize, egui::Color32, Pos2)>,
    /// Se ha pulsado una marca de git: (cambio, dónde).
    pub hunk: Option<(usize, Pos2)>,
    /// Pulsado a la izquierda del número: poner o quitar un punto de parada.
    pub breakpoint: Option<usize>,
    /// Lo mismo con el botón derecho: escribir su condición.
    pub breakpoint_rule: Option<usize>,
    /// Un botón de un conflicto.
    pub conflict: Option<(usize, u8)>,
    /// Se ha pulsado la bombilla: dónde.
    pub bulb: Option<Pos2>,
    /// Se ha pulsado el ▶ de la prueba de esa línea.
    pub test: Option<usize>,
    /// Dónde han caído las líneas pedidas (`anchors`) que se ven.
    pub rows: Vec<(usize, Rect)>,
}

const MINI_W: f32 = 96.0;

/// Con el ajuste de línea, en qué fila de pantalla empieza cada línea. Vacío
/// sin ajuste: entonces cada línea es una fila, salvo las larguísimas.
#[derive(Default)]
pub struct WrapMap {
    key: (u64, usize, usize, u64),
    /// Si las filas tienen en cuenta el ajuste de línea (o solo los pliegues).
    wrapped: bool,
    starts: Vec<u32>,
    /// Sin `starts`: las líneas largas (línea, su primera fila, cuántas ocupa).
    longs: Vec<(usize, usize, usize)>,
    total: usize,
}

const WRAP_MAX_LINES: usize = 300_000;

/// En qué columnas se parte una línea larga, con `cols` a lo ancho, y en
/// cuántas filas; `None` si no lo es.
pub fn long_rows(buf: &crate::buffer::Buffer, line: usize, cols: usize) -> Option<(usize, usize)> {
    let n = buf.long_len(line)?;
    // Con letras de ancho doble (japonés, chino…) caben la mitad.
    let wide = buf.rope().line(line).len_bytes() > n * 2;
    let wc = if wide { cols / 2 } else { cols }.max(8);
    Some((wc, n.div_ceil(wc).max(1)))
}

impl WrapMap {
    fn update(&mut self, buf: &crate::buffer::Buffer, cols: Option<usize>, view_cols: usize, hidden: &[(usize, usize)]) {
        let n = buf.len_lines();
        let cols = cols.filter(|_| n <= WRAP_MAX_LINES);
        self.wrapped = cols.is_some();
        if cols.is_none() && hidden.is_empty() {
            self.starts.clear();
            self.longs.clear();
            self.key = (0, 0, 0, 0);
            let mut extra = 0;
            for &(line, _) in buf.longs() {
                let rows = long_rows(buf, line, view_cols).map_or(1, |r| r.1);
                self.longs.push((line, line + extra, rows));
                extra += rows - 1;
            }
            self.total = n + extra;
            return;
        }
        self.longs.clear();
        let hkey = hidden.iter().fold(1469598103934665603u64, |h, (a, b)| (h ^ (*a as u64 * 31 + *b as u64)).wrapping_mul(1099511628211));
        let key = (buf.version(), cols.unwrap_or(0), view_cols, hkey);
        if key == self.key && self.starts.len() == n {
            return;
        }
        self.key = key;
        self.starts.clear();
        self.starts.reserve(n);
        let mut row = 0u32;
        let mut h = 0;
        for line in 0..n {
            self.starts.push(row);
            while h < hidden.len() && hidden[h].1 < line {
                h += 1;
            }
            if h < hidden.len() && hidden[h].0 <= line {
                continue; // plegada: no ocupa filas
            }
            if let Some((_, rows)) = long_rows(buf, line, view_cols) {
                row += rows as u32;
                continue;
            }
            let Some(cols) = cols else {
                row += 1;
                continue;
            };
            let len = buf.line_len(line);
            row += if len * TAB_W <= cols {
                1
            } else {
                let text = buf.line_text(line);
                disp_col(&text, text.chars().count()).div_ceil(cols).max(1) as u32
            };
        }
        self.total = row as usize;
    }

    fn row_of(&self, line: usize) -> usize {
        if !self.starts.is_empty() {
            return self.starts.get(line).map(|r| *r as usize).unwrap_or(self.total);
        }
        // Tras la última larga de encima, una fila por línea.
        match self.longs.partition_point(|l| l.0 < line).checked_sub(1).map(|i| self.longs[i]) {
            Some((l, row, rows)) => row + rows + (line - l - 1),
            None => line,
        }
    }

    fn rows(&self, line: usize) -> usize {
        (self.row_of(line + 1).max(self.row_of(line) + 1)) - self.row_of(line)
    }

    fn line_at(&self, row: usize) -> usize {
        if !self.starts.is_empty() {
            return self.starts.partition_point(|s| (*s as usize) <= row).saturating_sub(1);
        }
        match self.longs.partition_point(|l| l.1 <= row).checked_sub(1).map(|i| self.longs[i]) {
            Some((l, first, rows)) if row < first + rows => l,
            Some((l, first, rows)) => l + 1 + (row - first - rows),
            None => row,
        }
    }
}

/// Lo que se dibuja de una línea: entera, o de una larga solo las filas que
/// se ven (preparar millones de letras para enseñar unas pocas la bloqueaba).
struct Piece {
    text: String,
    galley: Arc<Galley>,
    /// El primer carácter y la primera fila del trozo, dentro de su línea.
    c0: usize,
    k0: usize,
    rows: usize,
    long: bool,
    /// Llega hasta el final de la línea.
    ends: bool,
    /// Las columnas de cada fila (todas, si no se parte).
    wc: usize,
}

impl Piece {
    fn x(&self, dcol: usize) -> f32 {
        self.galley.pos_from_cursor(CCursor::new(dcol)).min.x
    }
    /// Dónde empieza la fila `k` del trozo, en el texto puesto de corrido.
    /// (Medido, no contado: las letras de otros alfabetos no miden lo mismo.)
    fn row_x(&self, k: usize) -> f32 {
        if k == 0 { 0.0 } else { self.x(k.saturating_mul(self.wc)) }
    }
}

struct Fonts {
    regular: FontId,
    bold: FontId,
    italic: FontId,
}

fn section(a: usize, b: usize, format: TextFormat) -> LayoutSection {
    LayoutSection { leading_space: 0.0, byte_range: ByteIndex(a)..ByteIndex(b), format, wrap_indent: 0.0 }
}

fn line_job(text: &str, spans: Option<&[Span]>, t: &Theme, f: &Fonts, depth: Option<u32>) -> LayoutJob {
    let mut job = LayoutJob::default();
    // Los tabuladores, como espacios hasta la siguiente columna de 4.
    let map: Option<Vec<u32>> = if text.contains('\t') {
        let mut disp = String::with_capacity(text.len() + 8);
        let mut map = Vec::with_capacity(text.len() + 1);
        let mut col = 0;
        for c in text.chars() {
            for _ in 0..c.len_utf8() {
                map.push(disp.len() as u32);
            }
            if c == '\t' {
                let w = TAB_W - col % TAB_W;
                disp.extend(std::iter::repeat_n(' ', w));
                col += w;
            } else {
                disp.push(c);
                col += 1;
            }
        }
        map.push(disp.len() as u32);
        job.text = disp;
        Some(map)
    } else {
        job.text = text.to_string();
        None
    };
    let len = job.text.len();
    let fmt = |cls: Class| {
        let font = if cls.bold() {
            f.bold.clone()
        } else if cls.italic() {
            f.italic.clone()
        } else {
            f.regular.clone()
        };
        TextFormat::simple(font, cls.color(t))
    };
    let at = |b: u32| -> usize {
        match &map {
            Some(m) => m.get(b as usize).copied().unwrap_or(len as u32) as usize,
            None => (b as usize).min(len),
        }
    };
    let mut pos = 0;
    let mut ok = true;
    if let Some(spans) = spans {
        for s in spans {
            let (a, b) = (at(s.start), at(s.end));
            if a < pos || b < a || !job.text.is_char_boundary(a) || !job.text.is_char_boundary(b) {
                ok = false;
                break;
            }
            if a > pos {
                job.sections.push(section(pos, a, fmt(Class::Text)));
            }
            if b > a {
                job.sections.push(section(a, b, fmt(s.cls)));
            }
            pos = b;
        }
    }
    if !ok {
        job.sections.clear();
        pos = 0;
    }
    if pos < len {
        job.sections.push(section(pos, len, fmt(Class::Text)));
    }
    // Los paréntesis, de un color por pareja (según lo hondo que estén).
    if let (Some(d), Some(spans)) = (depth, spans) {
        let colors = [t.warn, t.accent, t.blue];
        let marks = crate::syntax::brackets(text, spans, d).0;
        if !marks.is_empty() {
            let mut out: Vec<LayoutSection> = Vec::with_capacity(job.sections.len() + marks.len() * 2);
            let mut mi = 0;
            for sec in job.sections.drain(..) {
                let mut a = sec.byte_range.start.0;
                let end = sec.byte_range.end.0;
                while mi < marks.len() && at(marks[mi].0 as u32) < end {
                    let b = at(marks[mi].0 as u32);
                    if b >= a {
                        if b > a {
                            out.push(section(a, b, sec.format.clone()));
                        }
                        let mut f2 = sec.format.clone();
                        f2.color = colors[(marks[mi].1 as usize) % colors.len()];
                        out.push(section(b, b + 1, f2));
                        a = b + 1;
                    }
                    mi += 1;
                }
                if a < end {
                    out.push(section(a, end, sec.format));
                }
            }
            job.sections = out;
        }
    }
    job
}

/// Las teclas del editor. Devuelve true si se ha escrito texto (para el autocompletado).
pub fn handle_event(doc: &mut Doc, ev: &egui::Event, ctx: &egui::Context, page: usize) -> bool {
    match ev {
        egui::Event::Paste(text) => {
            doc.paste(text);
            return false;
        }
        egui::Event::Copy | egui::Event::Cut => {
            let text = if matches!(ev, egui::Event::Cut) { doc.cut() } else { doc.selected_all() };
            if let Some(text) = text {
                ctx.copy_text(text);
            }
            return false;
        }
        _ => {}
    }
    if doc.multi() {
        return handle_multi(doc, ev, ctx, page);
    }
    if let egui::Event::Key { key, pressed: true, modifiers: m, .. } = ev {
        // Ctrl+Alt+↑/↓ (o Mayús+Alt+↑/↓): otro cursor en la línea de al lado.
        if m.alt && (m.ctrl || m.shift) && matches!(key, Key::ArrowUp | Key::ArrowDown) {
            doc.add_cursor_v(*key == Key::ArrowDown);
            return false;
        }
    }
    match ev {
        egui::Event::Text(s) => {
            if !s.chars().any(|c| c.is_control()) {
                if doc.auto_pairs && doc.type_paired(s) {
                    return true;
                }
                doc.type_text(s);
                return true;
            }
        }
        egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
            let (ctrl, shift) = (m.ctrl || m.command, m.shift);
            match key {
                Key::ArrowLeft | Key::ArrowRight if ctrl && m.alt => doc.move_part(*key == Key::ArrowRight, shift),
                Key::ArrowLeft => doc.move_h(false, ctrl, shift),
                Key::ArrowRight => doc.move_h(true, ctrl, shift),
                Key::ArrowUp if !m.alt => doc.move_v(-1, shift),
                Key::ArrowDown if !m.alt => doc.move_v(1, shift),
                Key::PageUp => doc.move_v(-(page.max(1) as isize), shift),
                Key::PageDown => doc.move_v(page.max(1) as isize, shift),
                Key::Home if ctrl => doc.set_caret(0, shift),
                Key::End if ctrl => doc.set_caret(doc.buf.len_chars(), shift),
                Key::Home => doc.home(shift),
                Key::End => doc.end(shift),
                Key::Backspace => {
                    doc.backspace(ctrl);
                    return true;
                }
                Key::Delete => doc.delete_forward(ctrl),
                Key::Enter => doc.newline(),
                Key::A if ctrl => doc.select_all(),
                Key::Z if ctrl && shift => doc.redo(),
                Key::Z if ctrl => doc.undo(),
                Key::Y if ctrl => doc.redo(),
                Key::D if ctrl => {
                    // Duplica la línea (o lo elegido).
                    match doc.selected_text() {
                        Some(sel) => {
                            let (_, b) = doc.selection().unwrap();
                            doc.set_caret(b, false);
                            doc.insert_text(&sel);
                        }
                        None => {
                            let (line, col) = doc.buf.line_col(doc.caret);
                            let text = doc.buf.line_text(line);
                            let end = doc.buf.line_end(line);
                            doc.set_caret(end, false);
                            doc.insert_text(&format!("\n{text}"));
                            let ls = doc.buf.line_start(line + 1);
                            doc.set_caret(ls + col, false);
                        }
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    false
}

/// Las teclas con varios cursores: lo mismo en cada uno.
fn handle_multi(doc: &mut Doc, ev: &egui::Event, ctx: &egui::Context, page: usize) -> bool {
    match ev {
        egui::Event::Text(s) => {
            if !s.chars().any(|c| c.is_control()) {
                doc.each(|d| d.type_text(s));
            }
        }
        egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
            let (ctrl, shift) = (m.ctrl || m.command, m.shift);
            match key {
                Key::ArrowUp | Key::ArrowDown if m.alt && (ctrl || shift) => doc.add_cursor_v(*key == Key::ArrowDown),
                Key::Escape => {
                    doc.single_cursor();
                    doc.reveal = true;
                }
                Key::ArrowLeft | Key::ArrowRight if ctrl && m.alt => doc.each(|d| {
                    let p = d.part_target(d.caret, *key == Key::ArrowRight);
                    d.caret = p;
                    if !shift {
                        d.anchor = p;
                    }
                }),
                Key::ArrowLeft => doc.each(|d| d.move_h(false, ctrl, shift)),
                Key::ArrowRight => doc.each(|d| d.move_h(true, ctrl, shift)),
                Key::ArrowUp => doc.each(|d| d.move_v(-1, shift)),
                Key::ArrowDown => doc.each(|d| d.move_v(1, shift)),
                Key::Home if !ctrl => doc.each(|d| d.home(shift)),
                Key::End if !ctrl => doc.each(|d| d.end(shift)),
                Key::Backspace => doc.each(|d| d.backspace(ctrl)),
                Key::Delete => doc.each(|d| d.delete_forward(ctrl)),
                Key::Enter => doc.each(|d| d.newline()),
                // Los atajos y los saltos de página, con un solo cursor.
                _ if ctrl || matches!(key, Key::PageUp | Key::PageDown | Key::Home | Key::End) => {
                    doc.single_cursor();
                    return handle_event(doc, ev, ctx, page);
                }
                // Lo demás son las teclas de lo que llega como texto.
                _ => {}
            }
        }
        _ => {}
    }
    false
}

pub fn editor_ui(ui: &mut Ui, rect: Rect, doc: &mut Doc, cx: &EdCx) -> EdOut {
    let t = cx.theme;
    // Un documento grande va sin lo que cuesta según su tamaño.
    let big = doc.big();
    let slim;
    let cx = if big {
        doc.syn.forget();
        slim = EdCx { guides: false, sticky: false, colors: false, git: false, rainbow: false, spell: None, unicode: false, ..*cx };
        &slim
    } else {
        cx
    };
    let mut out = EdOut::default();
    let fonts = Fonts {
        regular: FontId::new(cx.font_size, FontFamily::Monospace),
        bold: FontId::new(cx.font_size, FontFamily::Name("mono-bold".into())),
        italic: FontId::new(cx.font_size, FontFamily::Name("mono-italic".into())),
    };
    let (cw, lh) = ui.fonts_mut(|f| (f.glyph_width(&fonts.regular, 'M'), f.row_height(&fonts.regular)));
    let lh = (lh * 1.18).round();
    let n_lines = doc.buf.len_lines();
    let digits = n_lines.to_string().len().max(3);
    let fold_w = (cw * 1.6).round();
    let gutter_w = (digits as f32 + 2.0) * cw + 4.0 + fold_w;
    let gutter = Rect::from_min_max(rect.min, pos2(rect.left() + gutter_w, rect.bottom()));
    let mini_w = if cx.minimap && rect.width() - gutter_w > 520.0 { MINI_W } else { 0.0 };
    let text_rect = Rect::from_min_max(pos2(gutter.right(), rect.top()), pos2(rect.right() - SB_W - mini_w, rect.bottom()));
    let mini = Rect::from_min_max(pos2(text_rect.right(), rect.top()), pos2(rect.right() - SB_W, rect.bottom()));
    let view_h = text_rect.height();
    let view_w = (text_rect.width() - PAD_X).max(1.0);
    let page = ((view_h / lh) as usize).max(1);
    let x0 = text_rect.left() + PAD_X;

    // ---- el ajuste de línea: cada fila de pantalla lleva `wc` columnas ----
    let view_cols = (((view_w - cw * 0.5) / cw).floor() as usize).max(8);
    let wrap_cols = cx.wrap.then_some(view_cols);
    doc.view_cols = view_cols;
    { let _t = crate::prof::t("ed:fold_refresh"); doc.fold_refresh(); }
    { let _t = crate::prof::t("ed:wrap"); doc.wrap.update(&doc.buf, wrap_cols, view_cols, &doc.folds.hidden); }
    let wrapping = cx.wrap && doc.wrap.wrapped && !doc.wrap.starts.is_empty();
    let wc = if wrapping { wrap_cols.unwrap_or(usize::MAX) } else { usize::MAX };
    doc.wrap_cols = wrapping.then_some(wc);
    if wrapping {
        doc.left = 0.0;
    }
    let total_rows = doc.wrap.total.max(1);
    // Las filas de pantalla, en píxeles: con f64, que con millones de líneas
    // un f32 no distingue una fila de la siguiente.
    let lh64 = lh as f64;

    // Una línea para dibujarla; de una larga, solo de la fila `ka` a la `kb`.
    let piece_of = |ui: &Ui, doc: &Doc, line: usize, ka: usize, kb: usize| -> Piece {
        let layout = |job: LayoutJob| ui.fonts_mut(|f| f.layout_job(job));
        if let Some((wc, rows)) = doc.long_rows(line) {
            let n = doc.buf.long_len(line).unwrap_or(0);
            let ka = ka.min(rows - 1);
            let kb = kb.clamp(ka, rows - 1);
            let (c0, c1) = (ka * wc, ((kb + 1) * wc).min(n));
            let ls = doc.buf.line_start(line);
            // Aquí un tabulador es una columna (ver Doc::long_rows).
            let text = doc.buf.slice(ls + c0, ls + c1).replace('\t', " ");
            let galley = layout(line_job(&text, None, t, &fonts, None));
            return Piece { text, galley, c0, k0: ka, rows: kb - ka + 1, long: true, ends: c1 == n, wc };
        }
        let text = doc.buf.line_text(line);
        let galley = layout(line_job(&text, doc.syn.spans(line), t, &fonts, if cx.rainbow { doc.syn.depth(line) } else { None }));
        Piece { text, galley, c0: 0, k0: 0, rows: doc.wrap.rows(line), long: false, ends: true, wc }
    };

    // ---- el ratón ----
    let id = ui.scope_id().with(("editor", doc.id));
    let resp = ui.interact(text_rect, id, Sense::click_and_drag());
    let gresp = ui.interact(gutter, id.with("gutter"), Sense::click_and_drag());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    // Dónde cae un punto: la línea, la posición en el texto y la columna de pantalla sin recortar.
    let hit = |ui: &Ui, doc: &Doc, p: Pos2| -> (usize, usize, usize) {
        let vrow = ((((p.y - text_rect.top()) as f64 + doc.top) / lh64).floor().max(0.0) as usize).min(total_rows - 1);
        let line = doc.wrap.line_at(vrow).min(n_lines - 1);
        let k = vrow - doc.wrap.row_of(line);
        let pc = piece_of(ui, doc, line, k, k);
        if wrapping || pc.long {
            let k = k - pc.k0;
            let (xa, xb) = (pc.row_x(k), pc.row_x(k + 1));
            let x = (p.x - x0).max(0.0);
            // Dentro de la fila; en la última puede quedar hueco detrás.
            let last = k + 1 >= pc.rows;
            let dc = pc.galley.cursor_from_pos(vec2(if last { xa + x } else { (xa + x).min(xb - 1.0) }, 0.0)).index.0;
            let raw = (pc.k0 + k) * pc.wc + ((x / cw).round() as usize).min(pc.wc);
            return (line, doc.buf.line_start(line) + pc.c0 + src_col(&pc.text, dc), raw);
        }
        let x = (p.x - x0 + doc.left).max(0.0);
        let dc = pc.galley.cursor_from_pos(vec2(x, 0.0)).index.0;
        let raw = (x / cw).round() as usize;
        (line, doc.buf.line_start(line) + src_col(&pc.text, dc), raw)
    };
    let (pressed, shift, alt, ctrl_down, pointer) =
        ui.input(|i| (i.pointer.primary_pressed(), i.modifiers.shift, i.modifiers.alt, i.modifiers.ctrl, i.pointer.interact_pos()));
    let pointer = pointer.filter(|p| cx.interactive && !cx.block.is_some_and(|b| b.contains(*p)));
    if let Some(p) = pointer {
        if resp.hovered() && !ui.input(|i| i.pointer.any_down()) {
            let (line, pos, raw) = hit(ui, doc, p);
            // Solo sobre el texto, no en el hueco de después.
            if raw <= doc.dcol_of(line, doc.buf.line_len(line)) {
                out.hover = Some((pos, p));
            }
        }
        let hot = if pressed && resp.contains_pointer() { doc.hot.iter().find(|(r, _)| r.contains(p)).map(|(_, h)| *h) } else { None };
        if let Some(h) = hot {
            match h {
                crate::decor::Hot::Fold(line) => doc.toggle_fold(line),
                crate::decor::Hot::Color(a, b, c) => out.color = Some((a, b, c, p)),
                crate::decor::Hot::Conflict(i, c) => out.conflict = Some((i, c)),
                crate::decor::Hot::Bulb => out.bulb = Some(p),
                crate::decor::Hot::Test(line) => out.test = Some(line),
                crate::decor::Hot::Sticky(line) => {
                    doc.set_caret(doc.buf.line_start(line), false);
                    doc.center = true;
                }
            }
            out.clicked = true;
        } else if pressed && resp.contains_pointer() {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            let (_, pos, _) = hit(ui, doc, start);
            if ctrl_down && !alt && !shift {
                doc.col_anchor = None;
                doc.set_caret(pos, false);
                out.ctrl_click = true;
            } else if alt {
                // Alt+clic: otro cursor ahí.
                doc.add_cursor_at(pos);
            } else {
                doc.col_anchor = None;
                doc.set_caret(pos, shift);
            }
            out.clicked = true;
        }
        if resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary) {
            let (line, pos, raw) = hit(ui, doc, p);
            if alt && doc.col_anchor.is_some() {
                // Alt+arrastrar: una selección en columna.
                doc.column_select(line, raw);
            } else {
                doc.caret = pos;
                doc.want_col = None;
            }
            // Arrastrar fuera de la vista la desplaza.
            if p.y < text_rect.top() {
                doc.top -= lh64;
            } else if p.y > text_rect.bottom() {
                doc.top += lh64;
            }
            if p.x > text_rect.right() {
                doc.left += cw * 2.0;
            } else if p.x < text_rect.left() {
                doc.left -= cw * 2.0;
            }
            ui.ctx().request_repaint();
        }
        if resp.triple_clicked() {
            let (_, pos, _) = hit(ui, doc, p);
            doc.select_line(pos);
        } else if resp.double_clicked() && !alt {
            let (_, pos, _) = hit(ui, doc, p);
            doc.select_word(pos);
        }
        if resp.secondary_clicked() {
            let (_, pos, _) = hit(ui, doc, p);
            doc.context_caret(pos);
            out.clicked = true;
            out.context = Some(p);
        }
        // En la columna de los pliegues: plegar o desplegar.
        let in_fold = p.x > gutter.right() - fold_w - 3.0;
        let in_git = p.x < gutter.left() + 9.0 && cx.git;
        let in_bp = cx.breakpoints.is_some() && p.x >= gutter.left() + 9.0 && p.x < gutter.left() + 22.0;
        if in_bp && gresp.contains_pointer() && ui.input(|i| i.pointer.secondary_clicked()) {
            let (line, _, _) = hit(ui, doc, p);
            out.breakpoint_rule = Some(line);
            out.clicked = true;
            out.context = None;
        }
        let git_hit = if pressed && gresp.contains_pointer() && in_git {
            let (line, _, _) = hit(ui, doc, p);
            doc.git.hunks.iter().position(|h| (line >= h.start && line < h.start + h.len) || (h.len == 0 && (h.start == line || h.start == line + 1)))
        } else {
            None
        };
        if let Some(i) = git_hit {
            out.hunk = Some((i, p));
            out.clicked = true;
        } else if pressed && gresp.contains_pointer() && in_bp {
            let (line, _, _) = hit(ui, doc, p);
            out.breakpoint = Some(line);
            out.clicked = true;
        } else if pressed && gresp.contains_pointer() && in_fold {
            let (line, _, _) = hit(ui, doc, p);
            doc.toggle_fold(line);
            out.clicked = true;
        } else if gresp.contains_pointer() && in_fold && gresp.dragged() {
            // nada: no elegir líneas desde la columna de pliegues
        } else if (pressed && gresp.contains_pointer()) || gresp.dragged_by(egui::PointerButton::Primary) {
            let (line, _, _) = hit(ui, doc, p);
            let start = doc.buf.line_start(line);
            if pressed {
                doc.select_line(start);
                out.clicked = true;
            } else {
                let anchor_line = doc.buf.line_of(doc.anchor);
                if line >= anchor_line {
                    doc.caret = if line + 1 < n_lines { doc.buf.line_start(line + 1) } else { doc.buf.line_end(line) };
                } else {
                    doc.caret = start;
                }
            }
        }
    }

    // ---- la rueda ----
    if cx.interactive && ui.rect_contains_pointer(rect) {
        let (delta, ctrl) = ui.input(|i| (i.smooth_scroll_delta(), i.modifiers.ctrl));
        if !ctrl {
            doc.top -= delta.y as f64;
            doc.left -= delta.x;
        }
    }

    // ---- desplazarse con el botón del medio: se pulsa y el texto corre
    // hacia donde se lleve el ratón, más deprisa cuanto más lejos ----
    if cx.interactive {
        let auto_id = id.with("autoscroll");
        let mut origin: Option<Pos2> = ui.data(|d| d.get_temp::<Option<Pos2>>(auto_id)).flatten();
        let (mid, other, key, pos, dt) = ui.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Middle),
                i.pointer.button_pressed(egui::PointerButton::Primary) || i.pointer.button_pressed(egui::PointerButton::Secondary),
                i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
                i.pointer.hover_pos(),
                i.stable_dt.min(0.05),
            )
        });
        if origin.is_some() && (mid || other || key) {
            origin = None;
        } else if mid && pos.is_some_and(|p| text_rect.contains(p)) {
            origin = pos;
        }
        if let (Some(o), Some(p)) = (origin, pos) {
            let speed = |d: f32| {
                let a = (d.abs() - 10.0).max(0.0);
                d.signum() * a.powf(1.3) * 1.6
            };
            doc.top += (speed(p.y - o.y) * dt) as f64;
            if !wrapping {
                doc.left += speed(p.x - o.x) * dt;
            }
            let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, auto_id));
            lp.circle(o, 13.0, t.raised, egui::Stroke::new(1.0, t.accent));
            for dir in [-1.0f32, 1.0] {
                let tip = o + vec2(0.0, dir * 8.0);
                lp.add(egui::Shape::convex_polygon(vec![tip, o + vec2(-4.0, dir * 3.0), o + vec2(4.0, dir * 3.0)], t.muted, egui::Stroke::NONE));
            }
            lp.circle_filled(o, 2.0, t.muted);
            ui.ctx().set_cursor_icon(egui::CursorIcon::AllScroll);
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(auto_id, origin));
    }

    // ---- llevar el cursor a la vista ----
    let (cline, ccol) = doc.buf.line_col(doc.caret.min(doc.buf.len_chars()));
    if doc.reveal || doc.center {
        let dcol = doc.dcol_of(cline, ccol);
        let long = doc.long_rows(cline);
        let k = match long {
            Some((wc, rows)) => (dcol / wc).min(rows - 1),
            None if wrapping => (dcol / wc).min(doc.wrap.rows(cline) - 1),
            None => 0,
        };
        let y = (doc.wrap.row_of(cline) + k) as f64 * lh64;
        let vh = view_h as f64;
        if doc.center {
            if y < doc.top + lh64 || y + lh64 * 2.0 > doc.top + vh {
                doc.top = y - (vh * 0.35).floor();
            }
        } else if y < doc.top {
            doc.top = y;
        } else if y + lh64 > doc.top + vh {
            doc.top = y + lh64 - vh;
        }
        doc.reveal = false;
        doc.center = false;
        if !wrapping && long.is_none() {
            let x = piece_of(ui, doc, cline, 0, 0).x(dcol);
            if x < doc.left + cw {
                doc.left = (x - cw * 4.0).max(0.0);
            } else if x > doc.left + view_w - cw * 2.0 {
                doc.left = x - view_w + cw * 4.0;
            }
        }
        doc.blink = ui.input(|i| i.time);
    }
    let max_top = ((total_rows as f64 - 1.0) * lh64).max(0.0);
    doc.top = doc.top.clamp(0.0, max_top).round();
    let max_left = if wrapping { 0.0 } else { (doc.max_w + cw * 4.0 - view_w).max(0.0) };
    doc.left = doc.left.clamp(0.0, max_left).round();

    let _t_hl = crate::prof::t("ed:coloreado+dibujo");
    // ---- el coloreado, hasta lo que se ve ----
    let first_row = (doc.top / lh64).floor() as usize;
    let last_row = (first_row + page + 1).min(total_rows - 1);
    let first = doc.wrap.line_at(first_row).min(n_lines - 1);
    let last = doc.wrap.line_at(last_row).min(n_lines - 1);
    let _t_c = crate::prof::t("ed:coloreado");
    if !big && !doc.syn.ensure(cx.syn, &doc.buf, last, Duration::from_millis(7)) {
        ui.ctx().request_repaint();
    }
    drop(_t_c);

    // ---- el dibujo ----
    let painter = ui.painter_at(text_rect);
    painter.rect_filled(text_rect, 0.0, t.surface);
    let gp = ui.painter_at(gutter);
    gp.rect_filled(gutter, 0.0, t.bg);
    if cx.margin > 0 && !wrapping {
        let x = x0 - doc.left + cx.margin as f32 * cw;
        painter.vline(x, text_rect.y_range(), egui::Stroke::new(1.0, mix(t.surface, t.border, 0.7)));
    }
    let pair = if cx.focused && !big { doc.bracket_pair() } else { None };
    let cursors = doc.cursors();
    // Dónde va lo que propone la IA: el cursor, el principio de su línea y el texto.
    let mut ghost_at: Option<(Pos2, f32, &str)> = None;
    let multi = cursors.len() > 1;
    let any_sel = cursors.iter().any(|(c, a)| c != a);
    let sel_bg = alpha(t.accent, if t.light { 0.30 } else { 0.26 });
    let match_bg = alpha(t.ssh, 0.38);
    let cur_bg = t.warn;
    let mut mi = cx.matches.partition_point(|m| m.line < first);
    let time = ui.input(|i| i.time);
    let blink_on = ((time - doc.blink) % 1.0) < 0.55;
    if cx.focused {
        ui.ctx().request_repaint_after(Duration::from_millis(280));
    }

    let show_folds = ui.rect_contains_pointer(gutter) && cx.interactive;
    let mut hot: Vec<(Rect, crate::decor::Hot)> = Vec::new();
    let step = if doc.indent == "\t" { TAB_W } else { doc.indent.len().max(1) };
    let guide_c = mix(t.surface, t.border, 0.6);
    let mut uni_tip: Option<String> = None;
    for line in first..=last {
        if !doc.folds.hidden.is_empty() && doc.is_hidden(line) {
            continue;
        }
        let row0 = doc.wrap.row_of(line);
        let pc = piece_of(ui, doc, line, first_row.saturating_sub(row0), last_row.saturating_sub(row0));
        let (text, rows, wc) = (&pc.text, pc.rows, pc.wc);
        // Esta línea va partida en filas (por el ajuste, o por larga).
        let wrapping = wrapping || pc.long;
        let sub_row = |dcol: usize, rows: usize| -> usize { if wrapping { (dcol / wc).min(rows - 1) } else { 0 } };
        let y = text_rect.top() + ((row0 + pc.k0) as f64 * lh64 - doc.top) as f32;
        let block = Rect::from_min_size(pos2(text_rect.left(), y), vec2(text_rect.width(), lh * rows as f32));
        if !wrapping {
            doc.max_w = doc.max_w.max(pc.galley.size().x);
        }
        // De aquí en adelante la «línea» es el trozo que se dibuja.
        let ls = doc.buf.line_start(line) + pc.c0;
        let n_chars = text.chars().count();
        let le = ls + n_chars;
        let ox = if wrapping { x0 } else { x0 - doc.left };
        // Rellena de la columna `da` a la `db`, en las filas que toque.
        let fill = |da: usize, db: usize, tail: bool, inset: f32, color: egui::Color32| {
            for k in 0..rows {
                let lo = k.saturating_mul(wc);
                let hi = if k + 1 == rows { usize::MAX } else { (k + 1).saturating_mul(wc) };
                let (a, b) = (da.max(lo), db.min(hi));
                if a > b || (a == b && !(tail && k + 1 == rows)) {
                    continue;
                }
                let shift = pc.row_x(k);
                let xa = ox + pc.x(a) - shift;
                let mut xb = ox + pc.x(b) - shift;
                if tail && k + 1 == rows {
                    xb += cw * 0.6; // el salto de línea también
                }
                if xb > xa {
                    let ry = y + k as f32 * lh;
                    painter.rect_filled(Rect::from_min_max(pos2(xa, ry + inset), pos2(xb, ry + lh - inset)), 2.0, color);
                }
            }
        };

        if line == cline && !any_sel {
            painter.rect_filled(block, 0.0, mix(t.surface, t.raised, 0.55));
        }
        if cx.anchors.contains(&line) {
            out.rows.push((line, Rect::from_min_max(pos2(x0, block.top()), pos2(text_rect.right(), block.bottom()))));
        }
        for (from, len, c) in cx.bands {
            if line >= *from && line < from + len {
                painter.rect_filled(block, 0.0, alpha(*c, 0.10));
                painter.rect_filled(Rect::from_min_max(block.min, pos2(block.left() + 3.0, block.bottom())), 0.0, alpha(*c, 0.8));
            } else if *len == 0 && line == *from {
                painter.hline(block.x_range(), block.top(), egui::Stroke::new(2.0, alpha(t.red, 0.7)));
            }
        }
        // Los conflictos: lo mío en verde, lo suyo en azul.
        let conflict = doc.git.conflicts.iter().position(|c| line >= c.start && line <= c.end);
        if let Some(ci) = conflict {
            let c = doc.git.conflicts[ci];
            let (color, strong) = if line == c.start {
                (t.green, true)
            } else if line < c.mid {
                (t.green, false)
            } else if line == c.mid {
                (t.border, true)
            } else if line < c.end {
                (t.blue, false)
            } else {
                (t.blue, true)
            };
            painter.rect_filled(block, 0.0, alpha(color, if strong { 0.28 } else { 0.12 }));
        }
        // Subraya de la columna `da` a la `db`.
        let under = |da: usize, db: usize, color: egui::Color32| {
            for k in 0..rows {
                let lo = k.saturating_mul(wc);
                let hi = if k + 1 == rows { usize::MAX } else { (k + 1).saturating_mul(wc) };
                let (a, b) = (da.max(lo), db.min(hi));
                if a >= b {
                    continue;
                }
                let shift = pc.row_x(k);
                let (xa, xb) = (ox + pc.x(a) - shift, (ox + pc.x(b) - shift).max(ox + pc.x(a) - shift + cw));
                let ry = y + (k + 1) as f32 * lh - 2.0;
                // Una línea ondulada.
                let mut pts = Vec::new();
                let mut x = xa;
                let mut up = true;
                while x < xb {
                    pts.push(pos2(x, ry + if up { -1.5 } else { 0.5 }));
                    up = !up;
                    x += 3.0;
                }
                pts.push(pos2(xb, ry + if up { -1.5 } else { 0.5 }));
                painter.line(pts, egui::Stroke::new(1.2, color));
            }
        };
        if let Some((scope, bad)) = cx.spell {
            for (a, b, w) in crate::spell::words(text, scope) {
                if bad.contains(&w) {
                    under(disp_col(text, a), disp_col(text, b), mix(t.red, t.fg, 0.25));
                }
            }
        }
        // Los caracteres invisibles o engañosos, en un recuadro.
        if cx.unicode {
            for (i, c, why) in crate::unimark::marks(text) {
                let d = disp_col(text, i);
                let k = sub_row(d, rows);
                let shift = pc.row_x(k);
                let mut xa = ox + pc.x(d) - shift;
                let mut xb = ox + pc.x(d + 1) - shift;
                if xb - xa < cw * 0.4 {
                    xa -= cw * 0.25;
                    xb = xa + cw * 0.5;
                }
                let ry = y + k as f32 * lh;
                let r = Rect::from_min_max(pos2(xa, ry + 2.0), pos2(xb, ry + lh - 2.0));
                let color = match why {
                    crate::unimark::Why::Bidi => t.red,
                    crate::unimark::Why::Confusable => t.warn,
                    _ => mix(t.warn, t.muted, 0.3),
                };
                painter.rect_filled(r, 2.0, alpha(color, 0.18));
                painter.rect_stroke(r, 2.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
                if ui.ctx().pointer_hover_pos().is_some_and(|p| r.expand(2.0).contains(p)) {
                    uni_tip = Some(crate::unimark::describe(c, why));
                }
            }
        }
        let mut worst = 0u8;
        for d in cx.diags.iter().filter(|d| d.line <= line && line <= d.end_line) {
            let n = text.chars().count();
            let a = if d.line == line { crate::code::col_chars(text, d.col16) } else { 0 };
            let b = if d.end_line == line { crate::code::col_chars(text, d.end_col16) } else { n };
            let color = match d.severity {
                1 => t.red,
                2 => t.warn,
                _ => t.blue,
            };
            if !pc.long {
                under(disp_col(text, a), disp_col(text, b.max(a + 1)).max(disp_col(text, a) + 1), color);
            }
            if worst == 0 || d.severity < worst {
                worst = d.severity;
            }
        }
        // Lo elegido, por cada cursor.
        for (c, a) in &cursors {
            let (a, b) = (*c.min(a), *c.max(a));
            if a != b && a <= le && b >= ls {
                fill(disp_col(text, a.max(ls) - ls), disp_col(text, b.min(le) - ls), b > le && pc.ends, 0.0, sel_bg);
            }
        }
        // El paréntesis pareja del que está junto al cursor.
        if let Some((a, b)) = pair {
            for p in [a, b] {
                if p >= ls && p < le {
                    let d = disp_col(text, p - ls);
                    fill(d, d + 1, false, 1.0, alpha(t.accent, 0.30));
                }
            }
        }
        // Lo encontrado.
        let mut current: Option<Match> = None;
        while mi < cx.matches.len() && cx.matches[mi].line == line {
            let mut m = cx.matches[mi];
            if pc.long {
                // Las que caen en el trozo, contadas desde donde empieza.
                if m.end <= pc.c0 || m.start >= pc.c0 + n_chars {
                    mi += 1;
                    continue;
                }
                m.start = m.start.saturating_sub(pc.c0);
                m.end = (m.end - pc.c0).min(n_chars);
            }
            if cx.current == Some(mi) {
                current = Some(m);
            } else {
                fill(disp_col(text, m.start), disp_col(text, m.end), false, 1.0, match_bg);
            }
            mi += 1;
        }
        // Las guías de sangría.
        if cx.guides && !pc.long {
            let ind = crate::decor::guide_indent(doc, line);
            let mut k = 0;
            while k < ind {
                let x = (ox + k as f32 * cw).round() + 0.5;
                if x > text_rect.left() + 1.0 {
                    painter.vline(x, block.y_range(), egui::Stroke::new(1.0, guide_c));
                }
                k += step;
            }
        }
        let galley = &pc.galley;
        let ty = y + (lh - galley.size().y) * 0.5;
        if wrapping {
            for k in 0..rows {
                let xa = pc.row_x(k);
                let w = if k + 1 < rows { pc.row_x(k + 1) - xa } else { f32::INFINITY };
                // Desde donde empieza la fila: en el margen asomaba la última letra de la de encima.
                let left = if k == 0 && pc.k0 == 0 { text_rect.left() } else { x0 };
                let clip = Rect::from_min_max(pos2(left, y + k as f32 * lh), pos2((x0 + w).min(text_rect.right()), y + (k + 1) as f32 * lh));
                painter
                    .with_clip_rect(clip.intersect(text_rect))
                    .galley(pos2(ox - xa, ty + k as f32 * lh), galley.clone(), t.fg);
            }
        } else {
            painter.galley(pos2(ox, ty), galley.clone(), t.fg);
        }
        // El resultado actual, encima: en el color de aviso y con su texto oscuro para que se lea.
        if let Some(m) = current {
            let (da, db) = (disp_col(text, m.start), disp_col(text, m.end));
            let (ka, kb) = (sub_row(da, rows), sub_row(db.saturating_sub(1), rows));
            if ka == kb {
                fill(da, db, false, 1.0, cur_bg);
                let found: String =
                    text.chars().skip(m.start).take(m.end - m.start).map(|c| if c == '\t' { ' ' } else { c }).collect();
                let at = pos2(ox + pc.x(da) - pc.row_x(ka), ty + ka as f32 * lh);
                painter.text(at, Align2::LEFT_TOP, found, fonts.regular.clone(), t.on_accent);
            } else {
                fill(da, db, false, 1.0, alpha(cur_bg, 0.55));
            }
        }

        // Tras el texto: el «⋯» de lo plegado y las muestras de color.
        let end_d = disp_col(text, n_chars);
        let ek = sub_row(end_d, rows);
        let mut ex = ox + pc.x(end_d) - pc.row_x(ek) + cw;
        let ey = y + ek as f32 * lh;
        if doc.folds.closed.contains(&line) {
            let hidden_n = doc.folds.hidden.iter().find(|(a, _)| *a == line + 1).map(|(a, b)| b + 1 - a).unwrap_or(0);
            let label = format!("⋯ {hidden_n}");
            let w = cw * (label.chars().count() as f32 + 1.0);
            let r = Rect::from_min_size(pos2(ex, ey + 2.0), vec2(w, lh - 4.0));
            painter.rect_filled(r, 4.0, alpha(t.accent, 0.22));
            painter.text(r.center(), Align2::CENTER_CENTER, label, fonts.regular.clone(), t.accent);
            hot.push((r, crate::decor::Hot::Fold(line)));
            ex += w + cw * 0.5;
        }
        if let Some(ci) = conflict.filter(|ci| doc.git.conflicts[*ci].start == line) {
            for (k, label) in ["Aceptar la mía", "Aceptar la suya", "Ambas", "Comparar", "Fusionar…"].into_iter().enumerate() {
                let label = crate::i18n::tr(label);
                let w = cw * (label.chars().count() as f32 + 2.0);
                let r = Rect::from_min_size(pos2(ex, ey + 2.0), vec2(w, lh - 4.0));
                let hov = cx.interactive && ui.rect_contains_pointer(r);
                painter.rect_filled(r, 4.0, if hov { alpha(t.accent, 0.35) } else { alpha(t.accent, 0.18) });
                painter.text(r.center(), Align2::CENTER_CENTER, label, fonts.regular.clone(), t.fg);
                hot.push((r, crate::decor::Hot::Conflict(ci, k as u8)));
                ex += w + cw * 0.5;
            }
        }
        if cx.colors && !pc.long && text.len() < 2000 && text.contains(['#', 'r', 'R']) {
            for (a, b, c) in crate::decor::find_colors(text) {
                let sz = (lh * 0.62).round();
                let r = Rect::from_min_size(pos2(ex, ey + (lh - sz) * 0.5), vec2(sz, sz));
                painter.rect_filled(r, 3.0, c);
                painter.rect_stroke(r, 3.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                hot.push((r, crate::decor::Hot::Color(ls + a, ls + b, c)));
                ex += sz + 5.0;
            }
        }

        if let Ok(k) = cx.tests.binary_search_by_key(&line, |(l, _)| *l) {
            // El ▶ de la prueba; luego, ✓ o ✗ (y ⋯ mientras corre).
            let r = Rect::from_min_size(pos2(ex + cw, ey + 1.0), vec2(lh - 2.0, lh - 2.0));
            let hov = cx.interactive && ui.rect_contains_pointer(r);
            if hov {
                painter.rect_filled(r, 4.0, alpha(t.accent, 0.2));
            }
            let c = r.center();
            let d = lh * 0.22;
            match cx.tests[k].1 {
                None => {
                    painter.add(egui::Shape::convex_polygon(vec![pos2(c.x - d * 0.8, c.y - d), pos2(c.x + d, c.y), pos2(c.x - d * 0.8, c.y + d)], t.accent, egui::Stroke::NONE));
                }
                Some(None) => {
                    for i in 0..3 {
                        painter.circle_filled(pos2(c.x + (i as f32 - 1.0) * d, c.y), 1.6, t.muted);
                    }
                }
                Some(Some(true)) => {
                    painter.line(vec![pos2(c.x - d, c.y), pos2(c.x - d * 0.2, c.y + d * 0.8), pos2(c.x + d, c.y - d * 0.8)], egui::Stroke::new(2.0, t.green));
                }
                Some(Some(false)) => {
                    let s = egui::Stroke::new(2.0, t.red);
                    painter.line_segment([pos2(c.x - d * 0.8, c.y - d * 0.8), pos2(c.x + d * 0.8, c.y + d * 0.8)], s);
                    painter.line_segment([pos2(c.x - d * 0.8, c.y + d * 0.8), pos2(c.x + d * 0.8, c.y - d * 0.8)], s);
                }
            }
            hot.push((r, crate::decor::Hot::Test(line)));
            ex += cw + lh + 2.0;
        }
        if cx.bulb == Some(line) {
            // Una bombilla: un círculo con su casquillo.
            let r = Rect::from_min_size(pos2(ex, ey + 1.0), vec2(lh - 2.0, lh - 2.0));
            let hov = cx.interactive && ui.rect_contains_pointer(r);
            if hov {
                painter.rect_filled(r, 4.0, alpha(t.warn, 0.2));
            }
            let c = pos2(r.center().x, r.center().y - lh * 0.08);
            let rad = (lh * 0.2).max(3.0);
            painter.circle_filled(c, rad, t.warn);
            let base = Rect::from_center_size(pos2(c.x, c.y + rad + lh * 0.07), vec2(rad * 1.1, lh * 0.12));
            painter.rect_filled(base, 1.0, alpha(t.fg, 0.7));
            hot.push((r, crate::decor::Hot::Bulb));
            ex += lh + 2.0;
        }
        if let Ok(k) = cx.hints.binary_search_by_key(&line, |(l, _)| *l) {
            let text = &cx.hints[k].1;
            let galley = painter.layout_no_wrap(text.clone(), fonts.italic.clone(), alpha(t.muted, 0.85));
            painter.galley(pos2(ex + cw, ey + (lh - galley.size().y) * 0.5), galley.clone(), t.muted);
            ex += cw + galley.size().x;
        }
        if let Ok(k) = cx.values.binary_search_by_key(&line, |(l, _)| *l) {
            let galley = painter.layout_no_wrap(cx.values[k].1.clone(), fonts.italic.clone(), t.accent);
            let at = pos2(ex + cw * 2.0, ey + (lh - galley.size().y) * 0.5);
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(cw * 0.5, 0.0)), 3.0, alpha(t.accent, 0.1));
            ex += cw * 2.5 + galley.size().x;
            painter.galley(at, galley, t.accent);
        }
        if let Some((bl, btext)) = cx.blame.filter(|(l, _)| *l == line) {
            let _ = bl;
            painter.text(pos2(ex + cw * 2.0, ey + lh * 0.5), Align2::LEFT_CENTER, btext, fonts.italic.clone(), alpha(t.muted, 0.75));
        }

        // Los cursores.
        for (i, (c, _)) in cursors.iter().enumerate() {
            // (al final de un trozo que sigue, el cursor es ya de la fila de debajo)
            if *c < ls || *c > le || (*c == le && !pc.ends) {
                continue;
            }
            let dcol = disp_col(text, c - ls);
            let k = sub_row(dcol, rows);
            let cx_ = ox + pc.x(dcol) - pc.row_x(k);
            let cy = y + k as f32 * lh;
            if i == 0 {
                out.caret = Some(pos2(cx_, cy + lh));
                if let Some(g) = cx.ghost.filter(|_| !multi) {
                    ghost_at = Some((pos2(cx_, cy), ox, g));
                }
            }
            if cx.focused && cx.block_caret && !multi {
                // Un bloque del ancho de la letra que hay debajo, sin parpadear.
                let w = if *c < le { (pc.x(dcol + 1) - pc.x(dcol)).max(cw * 0.5) } else { cw };
                painter.rect_filled(Rect::from_min_size(pos2(cx_, cy + 1.0), vec2(w, lh - 2.0)), 1.0, alpha(t.accent, 0.55));
            } else if cx.focused && blink_on {
                painter.rect_filled(Rect::from_min_size(pos2(cx_ - 1.0, cy + 1.0), vec2(2.0, lh - 2.0)), 0.0, if multi && i > 0 { t.fg } else { t.accent });
            }
        }

        // El marcador, el número y la marca de cambio.
        if doc.folds.marks.binary_search(&line).is_ok() {
            gp.rect_filled(Rect::from_min_max(pos2(gutter.left(), y), pos2(gutter.right(), y + lh)), 0.0, alpha(t.accent, 0.18));
            gp.rect_filled(Rect::from_min_max(pos2(gutter.left(), y + 2.0), pos2(gutter.left() + 3.0, y + lh - 2.0)), 1.0, t.accent);
        }
        // Los puntos de parada y la línea donde está parado el depurador.
        if let Some(Some(bps)) = cx.breakpoints {
            if let Some(r) = bps.get(&line) {
                let (c, rad) = (pos2(gutter.left() + 15.0, y + lh * 0.5), (lh * 0.26).min(6.0));
                if !r.log.is_empty() {
                    // No para: un rombo.
                    let d = rad * 1.15;
                    gp.add(egui::Shape::convex_polygon(vec![pos2(c.x, c.y - d), pos2(c.x + d, c.y), pos2(c.x, c.y + d), pos2(c.x - d, c.y)], t.red, egui::Stroke::NONE));
                } else {
                    gp.circle_filled(c, rad, t.red);
                }
                // Con condición: una raya dentro.
                if !r.plain() {
                    gp.hline(c.x - rad * 0.5..=c.x + rad * 0.5, c.y, egui::Stroke::new(1.5, t.bg));
                }
            }
        }
        // La cobertura: verde lo que pasan las pruebas, rojo lo que no, naranja a medias.
        if let Ok(k) = cx.coverage.binary_search_by_key(&line, |x| x.0) {
            let c = match cx.coverage[k].1 {
                b'+' => Some(t.green),
                b'-' => Some(t.red),
                b'!' => Some(t.warn),
                b'#' | b'*' => Some(t.blue),
                _ => None,
            };
            if let Some(c) = c {
                painter.rect_filled(Rect::from_min_max(pos2(gutter.right(), y), pos2(text_rect.right(), block.bottom())), 0.0, alpha(c, 0.09));
                gp.rect_filled(Rect::from_min_max(pos2(gutter.left(), y), pos2(gutter.left() + 3.0, block.bottom())), 0.0, alpha(c, 0.85));
            }
        }
        if cx.exec == Some(line) {
            let band = Rect::from_min_max(pos2(gutter.left(), y), pos2(rect.right(), y + lh));
            painter.rect_filled(band, 0.0, alpha(t.warn, 0.16));
            let x = gutter.left() + 10.0;
            let cy = y + lh * 0.5;
            gp.add(egui::Shape::convex_polygon(vec![pos2(x, cy - 5.0), pos2(x + 9.0, cy), pos2(x, cy + 5.0)], t.warn, egui::Stroke::NONE));
        }
        // Las marcas de git: verde lo nuevo, azul lo cambiado, rojo donde se borró.
        if cx.git && !doc.git.hunks.is_empty() {
            let hs = &doc.git.hunks;
            let k = hs.partition_point(|h| h.start + h.len.max(1) <= line);
            for h in hs.iter().skip(k.saturating_sub(1)).take(3) {
                use crate::gitline::HunkKind;
                if h.len > 0 && line >= h.start && line < h.start + h.len {
                    let c = if h.kind == HunkKind::Added { t.green } else { t.blue };
                    gp.rect_filled(Rect::from_min_max(pos2(gutter.left() + 4.0, y), pos2(gutter.left() + 7.0, block.bottom())), 0.0, c);
                } else if h.len == 0 && h.start == line {
                    let x = gutter.left() + 4.0;
                    gp.add(egui::Shape::convex_polygon(vec![pos2(x, y - 4.0), pos2(x + 6.0, y), pos2(x, y + 4.0)], t.red, egui::Stroke::NONE));
                }
            }
        }
        let closed = doc.folds.closed.contains(&line);
        if closed || (show_folds && doc.fold_end(line).is_some()) {
            let c = pos2(gutter.right() - fold_w * 0.5 - 3.0, y + lh * 0.5);
            let h = (cw * 0.32).max(3.0);
            let pts = if closed {
                vec![c + vec2(-h * 0.5, -h), c + vec2(h * 0.6, 0.0), c + vec2(-h * 0.5, h)]
            } else {
                vec![c + vec2(-h, -h * 0.5), c + vec2(0.0, h * 0.6), c + vec2(h, -h * 0.5)]
            };
            gp.add(egui::Shape::line(pts, egui::Stroke::new(1.5, if closed { t.accent } else { t.muted })));
        }
        gp.text(
            pos2(gutter.right() - fold_w - 4.0, y + lh * 0.5),
            Align2::RIGHT_CENTER,
            line + 1,
            fonts.regular.clone(),
            if line == cline { t.fg } else { t.muted },
        );
        if worst != 0 {
            let color = match worst {
                1 => t.red,
                2 => t.warn,
                _ => t.blue,
            };
            gp.circle_filled(pos2(gutter.left() + 12.0, y + lh * 0.5), 3.0, color);
        }
        let mark = match doc.buf.mark(line) {
            Mark::Same => None,
            Mark::Unsaved => Some(t.warn),
            Mark::Saved => Some(t.green),
        };
        if let Some(color) = mark {
            gp.rect_filled(Rect::from_min_max(pos2(gutter.right() - 4.0, y), pos2(gutter.right() - 1.0, block.bottom())), 0.0, color);
        }
    }
    if let Some(tip) = uni_tip {
        resp.clone().on_hover_text_at_pointer(tip);
    }

    // Lo que propone la IA: la primera línea detrás del cursor y las demás
    // debajo, sobre un fondo que tapa lo que haya (Tab lo pone).
    if let Some((at, ox, g)) = ghost_at {
        let col = alpha(t.muted, 0.95);
        // Lo que había detrás del cursor va dentro de lo propuesto: se tapa
        // (con el fondo de la línea del cursor) para no verlo dos veces.
        painter.rect_filled(Rect::from_min_max(pos2(at.x + 1.5, at.y), pos2(text_rect.right(), at.y + lh)), 0.0, mix(t.surface, t.raised, 0.55));
        let mut lines = g.split('\n');
        if let Some(first) = lines.next() {
            painter.text(pos2(at.x, at.y + lh * 0.5), Align2::LEFT_CENTER, first.replace('\t', "    "), fonts.italic.clone(), col);
        }
        let rest: Vec<String> = lines.map(|l| l.replace('\t', "    ")).collect();
        if !rest.is_empty() {
            let w = rest.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * cw + cw * 2.0;
            let r = Rect::from_min_size(pos2(ox - cw * 0.5, at.y + lh), vec2(w.max(cw * 8.0), rest.len() as f32 * lh + 4.0));
            painter.rect_filled(r, 4.0, alpha(t.surface, 0.94));
            painter.rect_stroke(r, 4.0, egui::Stroke::new(1.0, alpha(t.border, 0.8)), egui::StrokeKind::Inside);
            for (k, l) in rest.iter().enumerate() {
                painter.text(pos2(ox, at.y + lh * (k as f32 + 1.5) + 2.0), Align2::LEFT_CENTER, l, fonts.italic.clone(), col);
            }
        }
    }

    drop(_t_hl);
    let _t_st = crate::prof::t("ed:cabecera");
    // ---- la cabecera fija: las líneas que abren los bloques de arriba ----
    if cx.sticky && doc.top > 0.0 {
        // Como mucho, un tercio de lo que se ve.
        let limit = ((view_h / lh) as usize / 3).max(3);
        let heads = crate::decor::sticky_header(doc, first_row, limit, |r| doc.wrap.line_at(r).min(n_lines - 1));
        if !heads.is_empty() {
            let h = heads.len() as f32 * lh;
            let band = Rect::from_min_max(rect.min, pos2(text_rect.right(), rect.top() + h));
            let fp = ui.painter_at(band);
            fp.rect_filled(band, 0.0, mix(t.surface, t.raised, 0.8));
            for (i, l) in heads.iter().enumerate() {
                let y = rect.top() + i as f32 * lh;
                let galley = piece_of(ui, doc, *l, 0, 0).galley;
                ui.painter_at(Rect::from_min_max(pos2(text_rect.left(), y), pos2(text_rect.right(), y + lh)))
                    .galley(pos2(x0 - doc.left, y + (lh - galley.size().y) * 0.5), galley, t.fg);
                fp.text(pos2(gutter.right() - fold_w - 4.0, y + lh * 0.5), Align2::RIGHT_CENTER, l + 1, fonts.regular.clone(), t.muted);
                let r = Rect::from_min_max(pos2(text_rect.left(), y), pos2(text_rect.right(), y + lh));
                hot.push((r, crate::decor::Hot::Sticky(*l)));
                if cx.interactive && ui.rect_contains_pointer(r) {
                    fp.rect_filled(r, 0.0, alpha(t.accent, 0.08));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
            fp.hline(band.x_range(), band.bottom() - 0.5, egui::Stroke::new(1.0, t.border));
        }
    }
    doc.hot = hot;

    drop(_t_st);
    let _t_mm = crate::prof::t("ed:minimapa");
    // ---- el minimapa ----
    if mini_w > 0.0 {
        minimap(ui, mini, doc, cx, lh, view_h, total_rows, id);
    }

    drop(_t_mm);
    // ---- las barras de desplazamiento ----
    let track = Rect::from_min_max(pos2(rect.right() - SB_W, rect.top()), rect.max);
    let sp = ui.painter_at(track);
    sp.rect_filled(track, 0.0, t.surface);
    let content_h = max_top + view_h as f64;
    if max_top > 0.0 {
        let content_h = content_h as f32;
        let th = (view_h * view_h / content_h).max(28.0).min(view_h);
        let span = (view_h - th).max(1.0);
        let ty = track.top() + span * (doc.top / max_top) as f32;
        let thumb = Rect::from_min_size(pos2(track.left() + 2.0, ty), vec2(SB_W - 4.0, th));
        let r = ui.interact(track, id.with("vsb"), Sense::click_and_drag());
        if r.dragged() {
            doc.top = (doc.top + r.drag_delta().y as f64 * max_top / span as f64).clamp(0.0, max_top);
        } else if r.clicked() {
            if let Some(p) = r.interact_pointer_pos() {
                doc.top = (((p.y - track.top() - th * 0.5) / span) as f64 * max_top).clamp(0.0, max_top);
            }
        }
        let c = if r.dragged() || r.hovered() { t.muted } else { t.border };
        sp.rect_filled(thumb, 3.0, c);
        // Los marcadores, en la barra.
        for m in &doc.folds.marks {
            let y = track.top() + view_h * (doc.wrap.row_of(*m) as f32 * lh) / content_h;
            sp.rect_filled(Rect::from_min_size(pos2(track.left() + 1.0, y), vec2(SB_W - 2.0, 2.0)), 0.0, t.accent);
        }
        // Lo encontrado, en la barra.
        for (i, m) in cx.matches.iter().enumerate().take(2000) {
            let y = track.top() + view_h * (doc.wrap.row_of(m.line) as f32 * lh) / content_h;
            let c = if cx.current == Some(i) { t.warn } else { alpha(t.ssh, 0.8) };
            sp.rect_filled(Rect::from_min_size(pos2(track.right() - 3.0, y), vec2(3.0, 2.0)), 0.0, c);
        }
    }
    if max_left > 0.0 {
        let htrack = Rect::from_min_max(pos2(text_rect.left(), rect.bottom() - SB_W), pos2(text_rect.right(), rect.bottom()));
        let total = doc.max_w + cw * 4.0;
        let tw = (htrack.width() * view_w / total).max(28.0).min(htrack.width());
        let span = (htrack.width() - tw).max(1.0);
        let r = ui.interact(htrack, id.with("hsb"), Sense::click_and_drag());
        if r.dragged() {
            doc.left = (doc.left + r.drag_delta().x * max_left / span).clamp(0.0, max_left);
        }
        let tx = htrack.left() + span * doc.left / max_left;
        let c = if r.dragged() || r.hovered() { t.muted } else { t.border };
        ui.painter_at(htrack)
            .rect_filled(Rect::from_min_size(pos2(tx, htrack.top() + 2.0), vec2(tw, SB_W - 4.0)), 3.0, c);
    }
    out
}

/// El minimapa: cada línea como trazos de 2 px en el color de su sintaxis,
/// con la parte que se ve resaltada. Pulsar o arrastrar desplaza.
fn minimap(ui: &mut Ui, mini: Rect, doc: &mut Doc, cx: &EdCx, lh: f32, view_h: f32, total_rows: usize, id: egui::Id) {
    let t = cx.theme;
    let p = ui.painter_at(mini);
    p.rect_filled(mini, 0.0, mix(t.surface, t.bg, 0.5));
    p.vline(mini.left() + 0.5, mini.y_range(), egui::Stroke::new(1.0, mix(t.surface, t.border, 0.6)));
    const RH: f32 = 2.0;
    const CW: f32 = 1.0;
    let count = (mini.height() / RH) as usize;
    let view_rows = view_h / lh;
    let max_top = ((total_rows as f64 - 1.0) * lh as f64).max(0.0);
    let mtop = if total_rows <= count || max_top <= 0.0 { 0 } else { ((doc.top / max_top) * (total_rows - count) as f64) as usize };
    let n_lines = doc.buf.len_lines();
    let x0 = mini.left() + 6.0;
    let max_cols = ((mini.width() - 8.0) / CW) as usize;
    for r in mtop..(mtop + count).min(total_rows) {
        let line = doc.wrap.line_at(r).min(n_lines - 1);
        if doc.wrap.row_of(line) != r {
            continue;
        }
        // (de una línea larga, solo lo que cabe)
        let text = if doc.buf.long_len(line).is_some() { doc.buf.line_head(line, max_cols) } else { doc.buf.line_text(line) };
        if text.trim().is_empty() {
            continue;
        }
        let spans = doc.syn.spans(line);
        let y = mini.top() + (r - mtop) as f32 * RH;
        let color_at = |b: usize| -> egui::Color32 {
            spans
                .and_then(|sp| sp.iter().find(|s| (s.start as usize) <= b && b < s.end as usize))
                .map(|s| s.cls.color(t))
                .unwrap_or(t.fg)
        };
        let mut col = 0usize;
        let mut run: Option<(usize, egui::Color32)> = None;
        let flush = |run: &mut Option<(usize, egui::Color32)>, end: usize| {
            if let Some((a, c)) = run.take() {
                let r = Rect::from_min_max(pos2(x0 + a as f32 * CW, y), pos2(x0 + end as f32 * CW, y + RH - 0.5));
                p.rect_filled(r, 0.0, alpha(c, 0.85));
            }
        };
        for (b, ch) in text.char_indices() {
            if col >= max_cols {
                break;
            }
            let w = if ch == '\t' { TAB_W - col % TAB_W } else { 1 };
            if ch.is_whitespace() {
                flush(&mut run, col);
            } else {
                let c = color_at(b);
                if run.is_some_and(|(_, rc)| rc != c) {
                    flush(&mut run, col);
                }
                if run.is_none() {
                    run = Some((col, c));
                }
            }
            col += w;
        }
        flush(&mut run, col.min(max_cols));
    }
    // La parte que se ve.
    let first = doc.top / lh as f64;
    let vr = Rect::from_min_size(pos2(mini.left() + 1.0, mini.top() + (first - mtop as f64) as f32 * RH), vec2(mini.width() - 1.0, view_rows * RH));
    let resp = ui.interact(mini, id.with("minimap"), Sense::click_and_drag());
    let on = resp.hovered() || resp.dragged();
    p.rect_filled(vr, 0.0, alpha(t.fg, if on { 0.10 } else { 0.06 }));
    if (resp.clicked() || resp.dragged()) && cx.interactive {
        if let Some(pt) = resp.interact_pointer_pos() {
            let row = mtop as f64 + ((pt.y - mini.top()) / RH - view_rows * 0.5) as f64;
            doc.top = (row * lh as f64).clamp(0.0, max_top);
            ui.ctx().request_repaint();
        }
    }
}
