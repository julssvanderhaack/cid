//! La vista previa de un Markdown o de un HTML: el texto se pasa a bloques
//! (títulos, párrafos, listas, citas, código, tablas, imágenes) y se dibuja
//! con el tema. El Markdown lo lee pulldown-cmark; el HTML, un lector propio
//! y tolerante que se queda con la estructura y el texto (sin CSS ni
//! JavaScript: para eso está el navegador).

use crate::i18n::tr;
use crate::media::Picture;
use crate::theme::{alpha, mix};
use crate::viewsel::{Piece, TPos, TextSel};
use crate::widgets::{mono, ui_bold, ui_font, Look};
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, FontFamily, FontId, Galley, Key, Painter, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    link: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Run {
    text: String,
    style: Style,
    /// Dónde empieza en el fuente: su línea (`NO_LINE` si no se sabe) y su
    /// columna (en caracteres); y el byte donde acaba allí, si es tal cual.
    line: usize,
    col: usize,
    end: usize,
}

/// Un texto sin línea (o sin byte) conocido en el fuente.
const NO_LINE: usize = usize::MAX;

/// En la vista previa, el documento empieza esto más abajo de lo alto de la vista.
const PAD_TOP: f32 = 22.0;
/// Y lo que se deja por debajo.
const PAD_END: f32 = 60.0;

/// Los tamaños de la vista previa al acercar o alejar paso a paso (Ctrl++,
/// Ctrl+-, los botones), como en un navegador; con la rueda, cualquiera entre
/// el primero y el último.
const ZOOM_STEPS: [f32; 13] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
pub const ZOOM_MIN: f32 = ZOOM_STEPS[0];
pub const ZOOM_MAX: f32 = ZOOM_STEPS[ZOOM_STEPS.len() - 1];

/// Un zoom que vale: entre el mínimo y el máximo (uno que no es un número, el normal).
pub fn clamp_zoom(z: f32) -> f32 {
    if z.is_finite() {
        z.clamp(ZOOM_MIN, ZOOM_MAX)
    } else {
        1.0
    }
}

/// El tamaño de un paso más grande (`d` > 0), más pequeño (`d` < 0) o el
/// normal (0) desde `z` (también para las notas).
pub fn zoom_step(z: f32, d: i32) -> f32 {
    match d.signum() {
        0 => 1.0,
        1 => ZOOM_STEPS.iter().copied().find(|&s| s > z + 0.005).unwrap_or(ZOOM_MAX),
        _ => ZOOM_STEPS.iter().rev().copied().find(|&s| s < z - 0.005).unwrap_or(ZOOM_MIN),
    }
}

/// Convierte en enlaces lo que lo es y no viene marcado (ver `links::find`).
pub fn linkify(blocks: &mut [Block], known: &dyn Fn(&str) -> bool) {
    let runs = |v: &mut Vec<Run>| {
        let mut out = Vec::with_capacity(v.len());
        for r in v.drain(..) {
            let found = if r.style.link.is_some() { vec![] } else { crate::links::find(&r.text, r.style.code, known) };
            if found.is_empty() {
                out.push(r);
                continue;
            }
            let chars: Vec<char> = r.text.chars().collect();
            let mut cut = |a: usize, b: usize, link: Option<String>| {
                if a < b {
                    // La vista previa no lo usa: sin su sitio en el fuente.
                    out.push(Run { text: chars[a..b].iter().collect(), style: Style { link, ..r.style.clone() }, line: r.line, col: r.col + a, end: NO_LINE });
                }
            };
            let mut at = 0;
            for (a, b, url) in found {
                cut(at, a, None);
                cut(a, b, Some(url));
                at = b;
            }
            cut(at, chars.len(), None);
        }
        *v = out;
    };
    for b in blocks {
        match b {
            Block::Heading(_, v) | Block::Para(v) => runs(v),
            Block::List { items, .. } => items.iter_mut().for_each(|i| linkify(i, known)),
            Block::Quote(q) => linkify(q, known),
            Block::Table { rows, .. } => rows.iter_mut().flatten().for_each(runs),
            Block::Code(..) | Block::Rule | Block::Image { .. } | Block::Anchor(_) => {}
        }
    }
}

/// Un texto con sus direcciones web como enlaces: lo que se dibuja y dónde
/// está cada una (en caracteres).
pub fn web_job(text: &str, font: FontId, color: egui::Color32, link: egui::Color32, width: f32) -> (LayoutJob, Vec<(usize, usize, String)>) {
    let mut found = Vec::new();
    let mut n = 0;
    if text.contains("http") {
        for l in text.split_inclusive('\n') {
            found.extend(crate::tasks::url_refs(l).into_iter().map(|(a, b, u)| (n + a, n + b, u)));
            n += l.chars().count();
        }
    }
    if found.is_empty() {
        return (LayoutJob::simple(text.to_string(), font, color, width), found);
    }
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |x| x.0);
    let mut at = 0;
    for (a, b, _) in &found {
        let (a, b) = (byte(*a), byte(*b));
        job.append(&text[at..a], 0.0, TextFormat::simple(font.clone(), color));
        let mut f = TextFormat::simple(font.clone(), link);
        f.underline = Stroke::new(1.0, link);
        job.append(&text[a..b], 0.0, f);
        at = b;
    }
    job.append(&text[at..], 0.0, TextFormat::simple(font, color));
    (job, found)
}

type Cell = Vec<Run>;

#[derive(Clone, Debug)]
pub enum Block {
    Heading(u8, Vec<Run>),
    Para(Vec<Run>),
    /// El código y la línea del fuente donde empieza.
    Code(String, usize),
    List { ordered: bool, start: u64, items: Vec<Vec<Block>> },
    Quote(Vec<Block>),
    Rule,
    Image { src: String, alt: String },
    Table { rows: Vec<Vec<Cell>>, header: bool },
    /// Un destino de enlace (`id` en HTML, `{#id}` en Markdown): no se ve.
    Anchor(String),
}

enum Frame {
    Blocks(Vec<Block>, bool), // true: una cita; false: la raíz o un elemento de lista
    List { ordered: bool, start: u64, items: Vec<Vec<Block>> },
    Table { rows: Vec<Vec<Cell>>, row: Vec<Cell>, header: bool },
}

struct Builder {
    stack: Vec<Frame>,
    runs: Vec<Run>,
    bold: u32,
    italic: u32,
    code: u32,
    strike: u32,
    links: Vec<String>,
    /// Dónde está en el fuente el texto que llega: línea, columna y byte
    /// (este, `NO_LINE` si el texto no está allí tal cual).
    line: usize,
    col: usize,
    at: usize,
}

impl Builder {
    fn new() -> Self {
        Self { stack: vec![Frame::Blocks(vec![], false)], runs: vec![], bold: 0, italic: 0, code: 0, strike: 0, links: vec![], line: NO_LINE, col: 0, at: NO_LINE }
    }

    fn style(&self) -> Style {
        Style {
            bold: self.bold > 0,
            italic: self.italic > 0,
            code: self.code > 0,
            strike: self.strike > 0,
            link: self.links.last().filter(|l| !l.is_empty()).cloned(),
        }
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let style = self.style();
        let end = if self.at == NO_LINE { NO_LINE } else { self.at + text.len() };
        // Se junta con el de antes solo si sigue justo detrás en el fuente: así
        // se sabe de qué línea y columna sale cada letra de lo que se ve.
        match self.runs.last_mut() {
            Some(r) if r.style == style && r.line == self.line && r.end != NO_LINE && r.end == self.at => {
                r.text.push_str(text);
                r.end = end;
            }
            _ => self.runs.push(Run { text: text.to_string(), style, line: self.line, col: self.col, end }),
        }
    }

    /// Texto de HTML: los espacios seguidos y los saltos son un solo espacio.
    fn text_html(&mut self, text: &str) {
        let mut out = String::with_capacity(text.len());
        let mut space = match self.runs.last() {
            Some(r) => r.text.ends_with([' ', '\n']),
            None => true,
        };
        for c in text.chars() {
            if c.is_whitespace() {
                if !space {
                    out.push(' ');
                }
                space = true;
            } else {
                out.push(c);
                space = false;
            }
        }
        self.text(&out);
    }

    fn take_runs(&mut self) -> Vec<Run> {
        let mut runs = std::mem::take(&mut self.runs);
        if let Some(last) = runs.last_mut() {
            let n = last.text.trim_end().len();
            last.text.truncate(n);
        }
        runs.retain(|r| !r.text.is_empty());
        runs
    }

    fn push_block(&mut self, b: Block) {
        if matches!(self.stack.last(), Some(Frame::List { .. })) {
            self.stack.push(Frame::Blocks(vec![], false)); // un elemento sin abrir
        }
        if let Some(Frame::Blocks(v, _)) = self.stack.last_mut() {
            v.push(b);
        }
    }

    fn flush(&mut self) {
        let runs = self.take_runs();
        if runs.iter().any(|r| !r.text.trim().is_empty()) {
            self.push_block(Block::Para(runs));
        }
    }

    /// Un destino de enlace donde se está (sin cortar el párrafo).
    fn anchor(&mut self, id: &str) {
        if !id.is_empty() {
            self.push_block(Block::Anchor(id.to_string()));
        }
    }

    fn heading(&mut self, level: u8) {
        let runs = self.take_runs();
        if !runs.is_empty() {
            self.push_block(Block::Heading(level, runs));
        }
    }

    fn open_quote(&mut self) {
        self.flush();
        self.stack.push(Frame::Blocks(vec![], true));
    }

    fn close_quote(&mut self) {
        self.flush();
        if let Some(i) = self.stack.iter().rposition(|f| matches!(f, Frame::Blocks(_, true))) {
            self.unwind_to(i + 1);
            if let Some(Frame::Blocks(v, true)) = self.stack.pop() {
                self.push_block(Block::Quote(v));
            }
        }
    }

    fn open_list(&mut self, ordered: bool, start: u64) {
        self.flush();
        self.stack.push(Frame::List { ordered, start, items: vec![] });
    }

    fn open_item(&mut self) {
        self.flush();
        // Un elemento sin cerrar se cierra al abrir el siguiente.
        if matches!(self.stack.last(), Some(Frame::Blocks(_, false))) && self.stack.len() > 1 {
            self.close_item();
        }
        if matches!(self.stack.last(), Some(Frame::List { .. })) {
            self.stack.push(Frame::Blocks(vec![], false));
        }
    }

    fn close_item(&mut self) {
        self.flush();
        let n = self.stack.len();
        if n >= 2 && matches!(self.stack[n - 1], Frame::Blocks(_, false)) && matches!(self.stack[n - 2], Frame::List { .. }) {
            if let Some(Frame::Blocks(v, _)) = self.stack.pop() {
                if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                    items.push(v);
                }
            }
        }
    }

    fn close_list(&mut self) {
        self.flush();
        if let Some(i) = self.stack.iter().rposition(|f| matches!(f, Frame::List { .. })) {
            self.unwind_to(i + 1);
            if let Some(Frame::List { ordered, start, items }) = self.stack.pop() {
                if !items.is_empty() {
                    self.push_block(Block::List { ordered, start, items });
                }
            }
        }
    }

    fn open_table(&mut self) {
        self.flush();
        self.stack.push(Frame::Table { rows: vec![], row: vec![], header: false });
    }

    fn cell(&mut self, header: bool) {
        let runs = self.take_runs();
        if let Some(Frame::Table { row, header: h, rows }) = self.stack.last_mut() {
            row.push(runs);
            if header && rows.is_empty() {
                *h = true;
            }
        }
    }

    fn row(&mut self) {
        if !self.runs.is_empty() {
            self.cell(false);
        }
        if let Some(Frame::Table { rows, row, .. }) = self.stack.last_mut() {
            if !row.is_empty() {
                rows.push(std::mem::take(row));
            }
        }
    }

    fn close_table(&mut self) {
        if let Some(i) = self.stack.iter().rposition(|f| matches!(f, Frame::Table { .. })) {
            self.unwind_to(i + 1);
            self.row();
            if let Some(Frame::Table { rows, header, .. }) = self.stack.pop() {
                if !rows.is_empty() {
                    self.push_block(Block::Table { rows, header });
                }
            }
        }
    }

    /// Cierra lo que quede abierto por encima de `len` marcos.
    fn unwind_to(&mut self, len: usize) {
        while self.stack.len() > len.max(1) {
            self.flush();
            match self.stack.pop() {
                Some(Frame::Blocks(v, true)) => self.push_block(Block::Quote(v)),
                Some(Frame::Blocks(v, false)) => {
                    if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                        items.push(v);
                    } else if let Some(Frame::Blocks(top, _)) = self.stack.last_mut() {
                        top.extend(v);
                    }
                }
                Some(Frame::List { ordered, start, items }) => {
                    if !items.is_empty() {
                        self.push_block(Block::List { ordered, start, items });
                    }
                }
                Some(Frame::Table { mut rows, row, header }) => {
                    if !row.is_empty() {
                        rows.push(row);
                    }
                    if !rows.is_empty() {
                        self.push_block(Block::Table { rows, header });
                    }
                }
                None => break,
            }
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        self.unwind_to(1);
        match self.stack.pop() {
            Some(Frame::Blocks(v, _)) => v,
            _ => vec![],
        }
    }
}

// ---- Markdown -----------------------------------------------------------------

pub fn markdown_blocks(src: &str) -> Vec<Block> {
    use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_HEADING_ATTRIBUTES;
    let mut b = Builder::new();
    let mut code: Option<String> = None;
    let mut code_line = NO_LINE;
    let mut image: Option<(String, String)> = None;
    let mut places = Places::new(src);
    for (ev, range) in Parser::new_ext(src, opts).into_offset_iter() {
        // Dónde está en el fuente lo que trae texto (van hacia delante).
        if matches!(ev, Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::HardBreak | Event::TaskListMarker(_) | Event::InlineHtml(_) | Event::Html(_)) {
            (b.line, b.col) = places.of(range.start);
            b.at = range.start;
        }
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => b.flush(),
                Tag::Heading { id, .. } => {
                    b.flush();
                    if let Some(id) = id {
                        b.anchor(&id);
                    }
                }
                Tag::BlockQuote(_) => b.open_quote(),
                Tag::CodeBlock(_) => {
                    b.flush();
                    code = Some(String::new());
                    code_line = NO_LINE;
                }
                Tag::List(start) => b.open_list(start.is_some(), start.unwrap_or(1)),
                Tag::Item => b.open_item(),
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => b.links.push(dest_url.to_string()),
                Tag::Image { dest_url, .. } => image = Some((dest_url.to_string(), String::new())),
                Tag::Table(_) => b.open_table(),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => b.flush(),
                TagEnd::Heading(level) => b.heading(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                }),
                TagEnd::BlockQuote(_) => b.close_quote(),
                TagEnd::CodeBlock => {
                    if let Some(c) = code.take() {
                        b.push_block(Block::Code(c.trim_end_matches('\n').to_string(), code_line));
                    }
                }
                TagEnd::List(_) => b.close_list(),
                TagEnd::Item => b.close_item(),
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.strike = b.strike.saturating_sub(1),
                TagEnd::Link => {
                    b.links.pop();
                }
                TagEnd::Image => {
                    if let Some((src, alt)) = image.take() {
                        b.flush();
                        b.push_block(Block::Image { src, alt });
                    }
                }
                TagEnd::TableCell => b.cell(false),
                TagEnd::TableHead => {
                    if let Some(Frame::Table { header, .. }) = b.stack.last_mut() {
                        *header = true;
                    }
                    b.row();
                }
                TagEnd::TableRow => b.row(),
                TagEnd::Table => b.close_table(),
                _ => {}
            },
            Event::Text(t) => {
                if let Some(c) = code.as_mut() {
                    if code_line == NO_LINE {
                        code_line = b.line;
                    }
                    c.push_str(&t);
                } else if let Some((_, alt)) = image.as_mut() {
                    alt.push_str(&t);
                } else {
                    // Si no está tal cual («&amp;», «\*»...), no se junta con lo que siga.
                    if src.get(range.clone()) != Some(&*t) {
                        b.at = NO_LINE;
                    }
                    b.text(&t);
                }
            }
            Event::Code(t) => {
                // Entre las comillas: dónde empieza de verdad.
                match src.get(range.clone()).and_then(|s| s.find(&*t)) {
                    Some(off) => {
                        b.at = range.start + off;
                        b.col += src[range.start..b.at].chars().count();
                    }
                    None => b.at = NO_LINE,
                }
                b.code += 1;
                b.text(&t);
                b.code -= 1;
            }
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush();
                b.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                b.code += 1;
                b.text(if done { "[x]" } else { "[ ]" });
                b.code -= 1;
                b.text(" ");
            }
            Event::InlineHtml(t) | Event::Html(t) if t.to_ascii_lowercase().starts_with("<br") => b.text("\n"),
            _ => {}
        }
    }
    b.finish()
}

/// Dónde empieza cada línea del texto (en bytes).
fn line_starts(src: &str) -> Vec<usize> {
    std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

/// La línea en la que cae el byte `at`.
fn line_at(starts: &[usize], at: usize) -> usize {
    starts.partition_point(|&s| s <= at).saturating_sub(1)
}

/// La línea y la columna (en caracteres) de un byte del fuente. Se cuenta
/// desde el anterior que se pidió, si está antes en la misma línea: así una
/// línea muy larga (un HTML sin saltos) no se vuelve a contar entera cada vez.
struct Places<'a> {
    src: &'a str,
    starts: Vec<usize>,
    /// El último que se pidió: su byte, su línea y su columna.
    last: (usize, usize, usize),
}

impl<'a> Places<'a> {
    fn new(src: &'a str) -> Self {
        Places { src, starts: line_starts(src), last: (0, 0, 0) }
    }

    fn of(&mut self, at: usize) -> (usize, usize) {
        let line = line_at(&self.starts, at);
        let (lb, ll, lc) = self.last;
        let count = |a: usize, b: usize| self.src.get(a..b).map_or(0, |s| s.chars().count());
        let col = if ll == line && lb <= at { lc + count(lb, at) } else { count(self.starts.get(line).copied().unwrap_or(0).min(at), at) };
        self.last = (at, line, col);
        (line, col)
    }
}

// ---- HTML ---------------------------------------------------------------------

pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|e| e + 1).unwrap_or(rest.len());
        let name = &rest[1..end];
        let has_semi = rest[end..].starts_with(';');
        let ch: Option<String> = if let Some(num) = name.strip_prefix('#') {
            let code = match num.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => num.parse().ok(),
            };
            code.and_then(char::from_u32).map(|c| c.to_string())
        } else {
            let c = match name {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => "\u{a0}",
                "copy" => "©",
                "reg" => "®",
                "trade" => "™",
                "mdash" => "—",
                "ndash" => "–",
                "hellip" => "…",
                "laquo" => "«",
                "raquo" => "»",
                "ldquo" => "“",
                "rdquo" => "”",
                "lsquo" => "‘",
                "rsquo" => "’",
                "euro" => "€",
                "deg" => "°",
                "middot" => "·",
                "bull" => "•",
                "rarr" => "→",
                "larr" => "←",
                "times" => "×",
                "aacute" => "á",
                "eacute" => "é",
                "iacute" => "í",
                "oacute" => "ó",
                "uacute" => "ú",
                "Aacute" => "Á",
                "Eacute" => "É",
                "Iacute" => "Í",
                "Oacute" => "Ó",
                "Uacute" => "Ú",
                "ntilde" => "ñ",
                "Ntilde" => "Ñ",
                "uuml" => "ü",
                "Uuml" => "Ü",
                "iquest" => "¿",
                "iexcl" => "¡",
                "ccedil" => "ç",
                _ => "",
            };
            (!c.is_empty()).then(|| c.to_string())
        };
        match ch {
            Some(c) if !name.is_empty() => {
                out.push_str(&c);
                rest = &rest[end + has_semi as usize..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// El valor del atributo `name` de una etiqueta (lo que va tras su nombre).
fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = attrs[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let v = rest[1..].trim_start();
        let val = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        };
        return Some(decode_entities(val));
    }
    None
}

/// El texto entre etiquetas (de `from` a `to`): al `<pre>` abierto o, línea a
/// línea del fuente, al párrafo que se está leyendo.
fn html_text(b: &mut Builder, pre: &mut Option<(String, usize)>, places: &mut Places, from: usize, to: usize) {
    let raw = &places.src[from..to];
    if let Some((p, line)) = pre.as_mut() {
        if *line == NO_LINE && !raw.trim_matches('\n').is_empty() {
            *line = line_at(&places.starts, from + (raw.len() - raw.trim_start_matches('\n').len()));
        }
        p.push_str(&decode_entities(raw));
        return;
    }
    // Sin juntar trozos (los espacios de más se quitan: ya no está tal cual).
    b.at = NO_LINE;
    let mut at = from;
    for seg in raw.split_inclusive('\n') {
        (b.line, b.col) = places.of(at);
        b.text_html(&decode_entities(seg));
        at += seg.len();
    }
}

pub fn html_blocks(src: &str) -> Vec<Block> {
    let mut b = Builder::new();
    // Dentro de un <pre>: lo que lleva y la línea del fuente donde empieza.
    let mut pre: Option<(String, usize)> = None;
    let mut skip: Option<String> = None; // dentro de <script>, <style>...: hasta su cierre
    let mut places = Places::new(src);
    let mut i = 0;
    while i < src.len() {
        let Some(lt) = src[i..].find('<') else {
            if skip.is_none() {
                html_text(&mut b, &mut pre, &mut places, i, src.len());
            }
            break;
        };
        if lt > 0 && skip.is_none() {
            html_text(&mut b, &mut pre, &mut places, i, i + lt);
        }
        i += lt;
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map(|e| e + 3).unwrap_or(rest.len());
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let inner = &rest[1..gt];
        i += gt + 1;
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let closing = inner.starts_with('/');
        let body = inner.trim_start_matches('/').trim_end_matches('/');
        let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let name = body[..name_end].to_ascii_lowercase();
        let attrs = &body[name_end..];
        if let Some(s) = &skip {
            if closing && *s == name {
                skip = None;
            }
            continue;
        }
        if let Some(p) = pre.as_mut().filter(|_| !(closing && name == "pre")) {
            if name == "br" {
                p.0.push('\n');
            }
            continue;
        }
        // Cualquier elemento con `id` (o un `<a name>`) es un destino de enlace.
        if !closing {
            if let Some(id) = attr(attrs, "id").or_else(|| if name == "a" { attr(attrs, "name") } else { None }) {
                if name.len() == 2 && name.starts_with('h') {
                    b.flush();
                }
                b.anchor(&id);
            }
        }
        match (name.as_str(), closing) {
            ("script" | "style" | "head" | "template" | "svg" | "noscript" | "iframe" | "select" | "textarea", false) => {
                if !inner.ends_with('/') {
                    skip = Some(name);
                }
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => b.flush(),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => b.heading(name.as_bytes()[1] - b'0'),
            ("br", _) => b.text("\n"),
            ("hr", _) => {
                b.flush();
                b.push_block(Block::Rule);
            }
            ("b" | "strong", false) => b.bold += 1,
            ("b" | "strong", true) => b.bold = b.bold.saturating_sub(1),
            ("i" | "em" | "cite" | "var" | "dfn", false) => b.italic += 1,
            ("i" | "em" | "cite" | "var" | "dfn", true) => b.italic = b.italic.saturating_sub(1),
            ("code" | "kbd" | "tt" | "samp", false) => b.code += 1,
            ("code" | "kbd" | "tt" | "samp", true) => b.code = b.code.saturating_sub(1),
            ("s" | "del" | "strike", false) => b.strike += 1,
            ("s" | "del" | "strike", true) => b.strike = b.strike.saturating_sub(1),
            ("a", false) => b.links.push(attr(attrs, "href").unwrap_or_default()),
            ("a", true) => {
                b.links.pop();
            }
            ("pre", false) => {
                b.flush();
                pre = Some((String::new(), NO_LINE));
            }
            ("pre", true) => {
                if let Some((p, line)) = pre.take() {
                    b.push_block(Block::Code(p.trim_matches('\n').to_string(), line));
                }
            }
            ("ul", false) => b.open_list(false, 1),
            ("ol", false) => b.open_list(true, attr(attrs, "start").and_then(|s| s.parse().ok()).unwrap_or(1)),
            ("ul" | "ol", true) => b.close_list(),
            ("li", false) => b.open_item(),
            ("li", true) => b.close_item(),
            ("blockquote", false) => b.open_quote(),
            ("blockquote", true) => b.close_quote(),
            ("img", _) => {
                if let Some(src) = attr(attrs, "src") {
                    b.flush();
                    b.push_block(Block::Image { src, alt: attr(attrs, "alt").unwrap_or_default() });
                }
            }
            ("table", false) => b.open_table(),
            ("table", true) => b.close_table(),
            ("tr", _) => b.row(),
            ("td", true) => b.cell(false),
            ("th", true) => b.cell(true),
            ("td" | "th", false) => {
                if !b.runs.is_empty() {
                    b.cell(false);
                }
            }
            (
                "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" | "figure" | "figcaption"
                | "form" | "address" | "dl" | "dt" | "dd" | "center" | "body" | "html" | "details" | "summary" | "caption"
                | "thead" | "tbody",
                _,
            ) if !matches!(b.stack.last(), Some(Frame::Table { .. })) => b.flush(),
            _ => {}
        }
    }
    b.finish()
}

// ---- el dibujo ----------------------------------------------------------------

/// Dibuja unos bloques ya leídos donde va el siguiente elemento de `ui`, a
/// todo su ancho y apretados (para el panel del agente). El enlace
/// pulsado queda en `links::take_hot`. Sus textos se añaden a `pieces` (los de toda la
/// conversación, para elegirlos con el ratón) y `sel` es lo elegido de ellos.
pub fn draw_compact(ui: &mut Ui, blocks: &[Block], lk: &Look, size: f32, base: &Path, pictures: &mut HashMap<String, Option<Picture>>, pieces: &mut Vec<Piece>, sel: Option<(TPos, TPos)>) {
    let w = ui.available_width();
    let at = ui.cursor().min;
    let clip = ui.clip_rect();
    let p = ui.painter().with_clip_rect(clip);
    let first = pieces.len();
    let sep = if first == 0 { "" } else { "\n\n" };
    let mut cx = Cx { p, lk, size, zoom: 1.0, clip, base, ctx: ui.ctx().clone(), links: vec![], pictures, origin: at.y, anchors: vec![], compact: true, find: None, hits: vec![], cur: None, marks: vec![], pieces: std::mem::take(pieces), sel, sep, lead: String::new(), nest: 0 };
    let end = cx.blocks(blocks, at.x, w, at.y, false);
    let links = std::mem::take(&mut cx.links);
    *pieces = std::mem::take(&mut cx.pieces);
    // El último bloque deja aire debajo: aquí sobra.
    let h = (end - at.y - size * 0.6).max(0.0);
    let (_, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let mut over = None;
    if let Some(mouse) = resp.hover_pos() {
        // Sobre un texto, el cursor de elegirlo.
        if pieces[first..].iter().any(|pc| Rect::from_min_size(pc.at, pc.galley.size()).contains(mouse)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        for (pos, galley, ranges) in &links {
            if Rect::from_min_size(*pos, galley.size()).contains(mouse) {
                let idx = galley.cursor_from_pos(mouse - *pos).index.0;
                if let Some((_, _, url)) = ranges.iter().find(|(a, b, _)| idx >= *a && idx < *b) {
                    over = Some(url.clone());
                }
            }
        }
    }
    if let Some(url) = &over {
        crate::links::over(ui, resp, url);
    }
}

pub struct PreviewState {
    pub html: bool,
    blocks: Vec<Block>,
    version: Option<u64>,
    pub scroll: f32,
    /// La inercia de los dos dedos y los bordes que ceden, como en un PDF.
    glide: crate::momentum::Glide,
    pictures: HashMap<String, Option<Picture>>,
    /// Los destinos de los enlaces internos y su altura en el documento.
    anchors: Vec<(String, f32)>,
    /// Un destino al que ir en cuanto se sepa dónde está («otro.md#algo»).
    pub jump: Option<String>,
    /// Lo que se busca (del panel de Buscar), sin distinguir mayúsculas o sí.
    pub find: String,
    pub find_ignore_case: bool,
    /// F3 / Mayús+F3: ir al siguiente o al anterior.
    pub step: Option<bool>,
    /// Ir a una coincidencia elegida en la lista de Buscar: su línea y su
    /// columna (en caracteres) en el fuente.
    pub seek: Option<(usize, usize)>,
    /// La coincidencia a la que se acaba de ir con `step`, igual que en `seek`
    /// (para que la lista de Buscar marque la misma).
    pub picked: Option<(usize, usize)>,
    /// Cada coincidencia, en su orden; la actual (su número) y lo buscado con lo que se contó.
    hits: Vec<Hit>,
    cur: Option<usize>,
    counted: (String, bool, Option<u64>),
    /// El tamaño de lo que se ve (1: el normal): Ctrl++ / Ctrl+- / Ctrl+0,
    /// Ctrl+rueda, el pellizco o los botones de abajo a la derecha.
    zoom: f32,
    /// Lo que se estaba viendo al cambiar el tamaño, para seguir ahí.
    zoom_spot: Option<Spot>,
    /// Dónde se dibujó la última vez, y el alto de todo el documento.
    view: Rect,
    height: f32,
    /// La línea del cursor en el código, para ir a esa parte (vista al lado).
    pub follow: Option<usize>,
    followed: Option<usize>,
    /// Lo de `follow` va arriba del todo (al ir a un título desde Navegar).
    follow_top: bool,
    /// Cuántas líneas tiene el fuente, y la altura de cada texto según su línea.
    src_lines: usize,
    marks: Vec<(usize, f32)>,
    /// Lo elegido con el ratón.
    pub sel: TextSel,
    /// Se ha pulsado con el botón derecho: el menú que toca.
    pub context: Option<crate::viewsel::ViewMenu>,
}

/// De qué línea y columna del fuente sale cada coincidencia (en orden) del
/// texto de esos trozos; se cuenta desde la anterior, no desde el principio.
fn run_places(runs: &[Run], ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(ranges.len());
    // El trozo en el que se va, dónde empieza, y hasta dónde se ha contado (byte y columna).
    let (mut i, mut start, mut byte, mut col) = (0, 0, 0, runs.first().map_or(0, |r| r.col));
    for &(a, _) in ranges {
        while i + 1 < runs.len() && a >= start + runs[i].text.len() {
            start += runs[i].text.len();
            i += 1;
            byte = start;
            col = runs[i].col;
        }
        let Some(r) = runs.get(i) else {
            out.push((NO_LINE, 0));
            continue;
        };
        let a = a.clamp(byte, start + r.text.len());
        col += r.text.get(byte - start..a - start).map_or(0, |s| s.chars().count());
        byte = a;
        out.push((r.line, col));
    }
    out
}

/// Lo mismo en un bloque de código que empieza en la línea `line` del fuente.
fn code_places(code: &str, line: usize, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let (mut byte, mut l, mut col) = (0, line, 0);
    ranges
        .iter()
        .map(|&(a, _)| {
            for ch in code.get(byte..a).unwrap_or("").chars() {
                if ch == '\n' {
                    l = l.saturating_add(1);
                    col = 0;
                } else {
                    col += 1;
                }
            }
            byte = a.max(byte);
            (if line == NO_LINE { NO_LINE } else { l }, col)
        })
        .collect()
}

/// La primera línea conocida del fuente de esos trozos.
fn first_line(runs: &[Run]) -> Option<usize> {
    runs.iter().map(|r| r.line).find(|l| *l != NO_LINE)
}

/// Una coincidencia de lo buscado: su altura en el documento, y la línea
/// (`NO_LINE` si no se sabe) y la columna del fuente de donde sale.
#[derive(Clone, Copy, Debug)]
struct Hit {
    y: f32,
    line: usize,
    col: usize,
}

/// Un sitio del documento que no depende del tamaño de la letra: un tramo
/// (entre la altura de un texto apuntado en `marks` y la del siguiente) y
/// cuánto de él; y a qué altura de la vista estaba.
#[derive(Clone, Copy, Debug)]
struct Spot {
    seg: usize,
    t: f32,
    /// Cuántos límites de tramo había: si ya no son los mismos, el texto ha
    /// cambiado y vale la proporción de todo el documento (`frac`).
    bounds: usize,
    frac: f32,
    off: f32,
}

impl PreviewState {
    /// Ir a la parte de la línea `line` del código (desde el panel Navegar).
    /// Volver a leer el texto en el próximo fotograma (el fichero ha cambiado).
    pub fn refresh(&mut self) {
        self.version = None;
    }

    pub fn goto_line(&mut self, line: usize) {
        self.follow = Some(line);
        self.followed = None;
        self.follow_top = true;
    }

    /// El tamaño de lo que se ve (1: el normal).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Con ese tamaño para empezar (el último elegido).
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = clamp_zoom(zoom);
        self
    }

    /// Cambia el tamaño sin perder el sitio: lo que está bajo `at` (en
    /// pantalla; si no, en el centro de la vista) sigue ahí después.
    pub fn set_zoom(&mut self, zoom: f32, at: Option<Pos2>) {
        if !zoom.is_finite() {
            return;
        }
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        if (zoom - self.zoom).abs() < 0.0005 {
            return;
        }
        // Varios cambios antes de volver a dibujar: el sitio es el del primero.
        if self.zoom_spot.is_none() && self.version.is_some() {
            let off = at.filter(|p| self.view.contains(*p)).map_or(self.view.height() * 0.5, |p| p.y - self.view.top());
            self.zoom_spot = Some(self.spot((self.scroll - PAD_TOP + off).max(0.0), off));
        }
        self.zoom = zoom;
    }

    /// Un paso más grande (`d` > 0), más pequeño (`d` < 0) o el normal (0).
    pub fn step_zoom(&mut self, d: i32) {
        self.set_zoom(zoom_step(self.zoom, d), None);
    }

    /// Los límites de los tramos del documento: el principio, la altura de
    /// cada texto apuntado y el final.
    fn bounds(&self) -> Vec<f32> {
        std::iter::once(0.0).chain(self.marks.iter().map(|m| m.1)).chain(std::iter::once(self.height)).collect()
    }

    /// El sitio de la altura `y` del documento, que está a `off` de lo alto de la vista.
    fn spot(&self, y: f32, off: f32) -> Spot {
        let b = self.bounds();
        let seg = (0..b.len() - 1).find(|&i| b[i] <= y && y < b[i + 1]).unwrap_or(b.len() - 2);
        let span = b[seg + 1] - b[seg];
        let t = if span > 0.0 { ((y - b[seg]) / span).clamp(0.0, 1.0) } else { 0.0 };
        let frac = if self.height > 0.0 { y / self.height } else { 0.0 };
        Spot { seg, t, bounds: b.len(), frac, off }
    }

    /// La altura de ese sitio en el documento tal y como se ha dibujado ahora.
    fn spot_y(&self, s: &Spot) -> f32 {
        let b = self.bounds();
        if b.len() == s.bounds {
            b[s.seg] + s.t * (b[s.seg + 1] - b[s.seg])
        } else {
            s.frac * self.height
        }
    }

    /// La altura en el documento de la línea `l` del fuente: la de su texto,
    /// o entre el de antes y el de después. `height`: el alto de todo.
    fn line_y(&self, l: usize, height: f32) -> f32 {
        let k = self.marks.partition_point(|&(ml, _)| ml <= l);
        let (l0, y0) = if k == 0 { (0, 0.0) } else { self.marks[k - 1] };
        let (l1, y1) = self.marks.get(k).copied().unwrap_or((self.src_lines, height));
        if l1 <= l0 {
            return y0;
        }
        y0 + (y1 - y0) * (l.saturating_sub(l0)) as f32 / (l1 - l0) as f32
    }

    /// Que se vea la coincidencia `k`: si no está a la vista, a un tercio de arriba.
    fn show_hit(&mut self, k: usize, view_h: f32) {
        let Some(h) = self.hits.get(k) else { return };
        // En pantalla, el documento empieza `PAD_TOP` más abajo.
        let on_screen = h.y + PAD_TOP - self.scroll;
        if !(10.0..=view_h - 50.0).contains(&on_screen) {
            self.scroll = (h.y - view_h * 0.3).max(0.0);
        }
    }

    /// La coincidencia que sale de la línea `line` del fuente, en la columna
    /// `col` o en la más cercana; ninguna si de esa línea no se ve nada.
    fn hit_for(&self, line: usize, col: usize) -> Option<usize> {
        (0..self.hits.len()).filter(|&k| self.hits[k].line == line).min_by_key(|&k| self.hits[k].col.abs_diff(col))
    }

    /// De qué línea y columna del fuente sale la coincidencia `k`.
    fn hit_place(&self, k: usize) -> Option<(usize, usize)> {
        let h = self.hits.get(k)?;
        (h.line != NO_LINE).then_some((h.line, h.col))
    }
}

/// Dónde está `needle` en `hay`, en bytes de `hay`.
fn find_ranges(hay: &str, needle: &str, ignore_case: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return vec![];
    }
    let fold = |c: char| if ignore_case { c.to_lowercase().next().unwrap_or(c) } else { c };
    let h: Vec<(usize, char)> = hay.char_indices().map(|(b, c)| (b, fold(c))).collect();
    let n: Vec<char> = needle.chars().map(fold).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()].iter().map(|x| x.1).eq(n.iter().copied()) {
            let end = h.get(i + n.len()).map(|x| x.0).unwrap_or(hay.len());
            out.push((h[i].0, end));
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Pone un fondo a esos trozos del texto (en orden y sin pisarse).
fn highlight(job: &mut LayoutJob, ranges: &[(usize, usize)], bg: egui::Color32) {
    if ranges.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(job.sections.len() + ranges.len() * 2);
    // Los trozos que pueden tocar la sección que se mira: se avanza a la vez.
    let mut first = 0;
    for sec in job.sections.drain(..) {
        let (a, b) = (sec.byte_range.start.0, sec.byte_range.end.0);
        while first < ranges.len() && ranges[first].1 <= a {
            first += 1;
        }
        let touch = &ranges[first..first + ranges[first..].iter().take_while(|r| r.0 < b).count()];
        let mut cuts = vec![a, b];
        for &(x, y) in touch {
            for c in [x, y] {
                if c > a && c < b {
                    cuts.push(c);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let mut s = sec.clone();
            s.byte_range = egui::text::ByteIndex(w[0])..egui::text::ByteIndex(w[1]);
            if touch.iter().any(|&(x, y)| w[0] >= x && w[1] <= y) {
                s.format.background = bg;
            }
            out.push(s);
        }
    }
    job.sections = out;
}

/// El nombre de destino de un título, como GitHub: en minúsculas, sin
/// signos, y los espacios como guiones.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { Some(c) } else if c == ' ' { Some('-') } else { None })
        .collect()
}

/// «%C3%B1» → «ñ» (en los enlaces a una sección).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl PreviewState {
    /// La altura de un destino («#instalar», «instalar», «Instalar»).
    fn anchor_y(&self, target: &str) -> Option<f32> {
        let t = percent_decode(target.trim_start_matches('#'));
        let s = slug(&t);
        self.anchors.iter().find(|(a, _)| *a == t).or_else(|| self.anchors.iter().find(|(a, _)| *a == s || a.to_lowercase() == t.to_lowercase())).map(|(_, y)| *y)
    }
}

struct Cx<'a> {
    p: Painter,
    lk: &'a Look,
    size: f32,
    /// El tamaño de la vista previa (las imágenes crecen con la letra).
    zoom: f32,
    clip: Rect,
    base: &'a Path,
    ctx: egui::Context,
    links: Vec<(Pos2, Arc<Galley>, Vec<(usize, usize, String)>)>,
    pictures: &'a mut HashMap<String, Option<Picture>>,
    /// Dónde empieza el documento (para guardar la altura de los destinos).
    origin: f32,
    anchors: Vec<(String, f32)>,
    /// Más apretado (el panel de Claude): títulos más pequeños, menos aire
    /// y el código partido en líneas en vez de cortado.
    compact: bool,
    /// Lo que se busca, dónde se ha encontrado y cuál es la actual (su número).
    find: Option<(String, bool)>,
    hits: Vec<Hit>,
    cur: Option<usize>,
    /// La altura de cada texto, con la línea del fuente de donde sale.
    marks: Vec<(usize, f32)>,
    /// Los textos, en su orden, según se colocan; y lo elegido de ellos.
    pieces: Vec<Piece>,
    sel: Option<(TPos, TPos)>,
    /// Lo que separa el texto siguiente del anterior, y la marca que lleva delante.
    sep: &'static str,
    lead: String,
    /// Cuántas listas hay abiertas.
    nest: u32,
}

impl Cx<'_> {
    /// Apunta un texto colocado (para elegirlo con el ratón) y pinta lo que
    /// esté elegido de él. Va antes de dibujar el texto.
    fn piece(&mut self, p: &Painter, at: Pos2, galley: &Arc<Galley>, visible: bool) {
        if visible {
            crate::viewsel::paint_piece(p, self.sel, self.pieces.len(), at, galley, alpha(self.lk.t.accent, 0.3));
        }
        self.pieces.push(Piece { at, galley: galley.clone(), sep: std::mem::replace(&mut self.sep, "\n\n"), lead: std::mem::take(&mut self.lead) });
    }

    fn job(&self, runs: &[Run], size: f32, heading: bool, color: egui::Color32, width: f32) -> (LayoutJob, Vec<(usize, usize, String)>) {
        let t = &self.lk.t;
        let mut job = LayoutJob::default();
        job.wrap.max_width = width.max(40.0);
        let mut links = Vec::new();
        let mut chars = 0;
        for r in runs {
            let bold = r.style.bold || heading;
            let font = match (r.style.code, bold) {
                (true, true) => FontId::new(size * 0.94, FontFamily::Name("mono-bold".into())),
                (true, false) => mono(size * 0.94),
                (false, true) => ui_bold(size),
                (false, false) => ui_font(size),
            };
            let mut fmt = TextFormat::simple(font, color);
            fmt.italics = r.style.italic;
            if r.style.code {
                fmt.background = t.raised;
            }
            if r.style.strike {
                fmt.strikethrough = Stroke::new(1.0, color);
            }
            let n = r.text.chars().count();
            if let Some(url) = &r.style.link {
                fmt.color = t.blue;
                fmt.underline = Stroke::new(1.0, t.blue);
                links.push((chars, chars + n, url.clone()));
            }
            job.append(&r.text, 0.0, fmt);
            chars += n;
        }
        (job, links)
    }

    /// Marca lo buscado en un texto (la actual, más fuerte); devuelve dónde
    /// está, en bytes del texto. Luego, con el texto colocado, va `found`.
    fn mark(&mut self, job: &mut LayoutJob) -> Vec<(usize, usize)> {
        let Some((q, ic)) = &self.find else { return vec![] };
        let ranges = find_ranges(&job.text, q, *ic);
        let here = self.cur.and_then(|c| c.checked_sub(self.hits.len())).and_then(|k| ranges.get(k).copied());
        let others: Vec<(usize, usize)> = ranges.iter().copied().filter(|r| Some(*r) != here).collect();
        let t = &self.lk.t;
        highlight(job, &others, alpha(t.warn, 0.35));
        highlight(job, &here.into_iter().collect::<Vec<_>>(), alpha(t.warn, 0.8));
        ranges
    }

    /// Apunta las coincidencias de un texto ya colocado en `at`: dónde ha
    /// quedado cada una y de qué línea y columna del fuente sale (`places`).
    fn found(&mut self, ranges: &[(usize, usize)], galley: &Galley, at: Pos2, places: &[(usize, usize)]) {
        // El carácter de cada una, contando desde la anterior.
        let (mut byte, mut ci) = (0, 0);
        for (&(a, _), &(line, col)) in ranges.iter().zip(places) {
            ci += galley.job.text.get(byte..a).map_or(0, |s| s.chars().count());
            byte = a.max(byte);
            let r = galley.pos_from_cursor(egui::text::CCursor::new(ci));
            self.hits.push(Hit { y: at.y + r.min.y - self.origin, line, col });
        }
    }

    /// Apunta la altura `y` de un texto que sale de la línea `line` del fuente.
    fn line_mark(&mut self, line: Option<usize>, y: f32) {
        if let Some(l) = line.filter(|l| *l != NO_LINE) {
            self.marks.push((l, y - self.origin));
        }
    }

    /// Dibuja un texto con sus enlaces; devuelve su alto.
    fn text(&mut self, runs: &[Run], size: f32, heading: bool, color: egui::Color32, x: f32, y: f32, w: f32) -> f32 {
        let (mut job, links) = self.job(runs, size, heading, color, w);
        let ranges = self.mark(&mut job);
        let galley = self.p.layout_job(job);
        self.found(&ranges, &galley, pos2(x, y), &run_places(runs, &ranges));
        let h = galley.size().y;
        let visible = y + h >= self.clip.top() && y <= self.clip.bottom();
        let p = self.p.clone();
        self.piece(&p, pos2(x, y), &galley, visible);
        if visible {
            self.p.galley(pos2(x, y), galley.clone(), color);
            if !links.is_empty() {
                self.links.push((pos2(x, y), galley, links));
            }
        }
        h
    }

    fn blocks(&mut self, blocks: &[Block], x: f32, w: f32, mut y: f32, muted: bool) -> f32 {
        let t = self.lk.t.clone();
        let size = self.size;
        let color = if muted { t.muted } else { t.fg };
        for b in blocks {
            match b {
                Block::Anchor(id) => self.anchors.push((id.clone(), y - self.origin)),
                Block::Heading(level, runs) => {
                    let scales = if self.compact { [1.3, 1.18, 1.08, 1.0, 1.0, 0.92] } else { [2.0, 1.55, 1.3, 1.12, 1.0, 0.92] };
                    let scale = scales[(*level as usize).clamp(1, 6) - 1];
                    // Su destino, como en GitHub: «Instalar en Linux» → #instalar-en-linux.
                    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                    let mut id = slug(&text);
                    let n = self.anchors.iter().filter(|(a, _)| *a == id || a.strip_prefix(&format!("{id}-")).is_some_and(|k| k.parse::<u32>().is_ok())).count();
                    if n > 0 {
                        id = format!("{id}-{n}");
                    }
                    self.anchors.push((id, y - self.origin));
                    self.line_mark(first_line(runs), y);
                    y += size * if self.compact { 0.3 } else if *level <= 2 { 0.9 } else { 0.6 };
                    let h = self.text(runs, size * scale, true, t.fg, x, y, w);
                    y += h;
                    if *level <= 2 && !self.compact {
                        y += size * 0.35;
                        self.p.hline(x..=x + w, y, Stroke::new(1.0, t.border));
                    }
                    y += size * if self.compact { 0.45 } else { 0.7 };
                }
                Block::Para(runs) => {
                    self.line_mark(first_line(runs), y);
                    y += self.text(runs, size, false, color, x, y, w) + size * if self.compact { 0.6 } else { 0.85 };
                }
                Block::Code(code, line) => {
                    let (mut job, links) = if self.compact {
                        web_job(code, mono(size * 0.9), t.fg, t.blue, (w - size * 1.8).max(40.0))
                    } else {
                        (LayoutJob::simple(code.clone(), mono(size * 0.94), t.fg, f32::INFINITY), vec![])
                    };
                    let ranges = self.mark(&mut job);
                    let galley = self.p.layout_job(job);
                    let h = galley.size().y + size * 1.4;
                    let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
                    let visible = r.intersects(self.clip);
                    if visible {
                        self.p.rect_filled(r, self.lk.radius, mix(t.surface, t.raised, 0.8));
                    }
                    let cp = self.p.with_clip_rect(r.shrink(4.0));
                    let at = pos2(x + size * 0.9, y + size * 0.7);
                    // Cada línea del código es una del fuente.
                    self.found(&ranges, &galley, at, &code_places(code, *line, &ranges));
                    self.line_mark(Some(*line), at.y);
                    self.piece(&cp, at, &galley, visible);
                    if !links.is_empty() {
                        self.links.push((at, galley.clone(), links));
                    }
                    if visible {
                        cp.galley(at, galley, t.fg);
                    }
                    y += h + size * 0.9;
                }
                Block::List { ordered, start, items } => {
                    let pad = size * 1.9;
                    self.nest += 1;
                    for (i, item) in items.iter().enumerate() {
                        let mark = if *ordered { format!("{}.", start + i as u64) } else { "•".to_string() };
                        // Al copiar: cada elemento en su línea, con su marca.
                        if i > 0 || self.nest > 1 {
                            self.sep = "\n";
                        }
                        self.lead = format!("{}{mark} ", "  ".repeat(self.nest as usize - 1));
                        if y + size * 2.0 >= self.clip.top() && y <= self.clip.bottom() {
                            self.p.text(pos2(x + pad - size * 0.55, y), Align2::RIGHT_TOP, mark, ui_font(size), t.muted);
                        }
                        let end = self.blocks(item, x + pad, w - pad, y, muted);
                        self.lead.clear();
                        // Dentro de una lista, los párrafos van más juntos.
                        y = (end - size * 0.5).max(y + size * 1.3);
                    }
                    self.nest -= 1;
                    self.sep = if self.nest > 0 { "\n" } else { "\n\n" };
                    y += size * 0.5;
                }
                Block::Quote(inner) => {
                    let top = y;
                    let end = self.blocks(inner, x + size * 1.2, w - size * 1.2, y + size * 0.2, true);
                    y = end - size * 0.4;
                    self.p.rect_filled(Rect::from_min_max(pos2(x, top), pos2(x + 3.0, y)), 1.5, t.border);
                    y += size * 0.9;
                }
                Block::Rule => {
                    y += size * 0.4;
                    self.p.hline(x..=x + w, y, Stroke::new(1.5, t.border));
                    y += size * 1.2;
                }
                Block::Image { src, alt } => {
                    y += self.image(src, alt, x, y, w) + size * 0.85;
                }
                Block::Table { rows, header } => {
                    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                    let cw = w / cols as f32;
                    let pad = size * 0.55;
                    let top = y;
                    for (ri, row) in rows.iter().enumerate() {
                        let head = *header && ri == 0;
                        let mut galleys: Vec<(Arc<Galley>, Vec<(usize, usize, String)>)> = Vec::with_capacity(row.len());
                        for (ci, cell) in row.iter().enumerate() {
                            let (mut job, links) = self.job(cell, size, head, color, cw - pad * 2.0);
                            // Lo buscado también se marca en las celdas.
                            let ranges = self.mark(&mut job);
                            let g = self.p.layout_job(job);
                            self.found(&ranges, &g, pos2(x + ci as f32 * cw + pad, y + pad), &run_places(cell, &ranges));
                            galleys.push((g, links));
                        }
                        self.line_mark(row.iter().find_map(|c| first_line(c)), y);
                        let h = galleys.iter().map(|g| g.0.size().y).fold(size * 1.2, f32::max) + pad * 2.0;
                        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
                        let visible = r.intersects(self.clip);
                        if visible && head {
                            self.p.rect_filled(r, 0.0, mix(t.surface, t.raised, 0.8));
                        }
                        for (ci, (g, links)) in galleys.into_iter().enumerate() {
                            let at = pos2(x + ci as f32 * cw + pad, y + pad);
                            // Al copiar: las celdas, con tabuladores; las filas, cada una en su línea.
                            if ci > 0 {
                                self.sep = "\t";
                            } else if ri > 0 {
                                self.sep = "\n";
                            }
                            let p = self.p.clone();
                            self.piece(&p, at, &g, visible);
                            if visible {
                                self.p.galley(at, g.clone(), color);
                                if !links.is_empty() {
                                    self.links.push((at, g, links));
                                }
                            }
                        }
                        y += h;
                        self.p.hline(x..=x + w, y, Stroke::new(1.0, t.border));
                    }
                    self.p.hline(x..=x + w, top, Stroke::new(1.0, t.border));
                    for c in 0..=cols {
                        self.p.vline(x + c as f32 * cw, top..=y, Stroke::new(1.0, t.border));
                    }
                    y += size * 0.9;
                }
            }
        }
        y
    }

    fn image(&mut self, src: &str, alt: &str, x: f32, y: f32, w: f32) -> f32 {
        let t = &self.lk.t;
        let size = self.size;
        let remote = src.contains("://") || src.starts_with("data:");
        if !remote {
            let entry = self.pictures.entry(src.to_string()).or_insert_with(|| {
                let path = self.base.join(src.split(['#', '?']).next().unwrap_or(src));
                path.is_file().then(|| Picture::open(&path, &self.ctx))
            });
            if let Some(pic) = entry {
                if let Some((tex, dims)) = pic.get(&self.ctx) {
                    let (iw, ih) = (dims[0] as f32, dims[1] as f32);
                    let scale = (w / iw).min(self.zoom / self.ctx.pixels_per_point().max(1.0));
                    let r = Rect::from_min_size(pos2(x, y), vec2(iw * scale, ih * scale));
                    if r.intersects(self.clip) {
                        self.p.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    return r.height();
                }
                self.p.text(pos2(x, y), Align2::LEFT_TOP, tr("Cargando imagen…"), ui_font(size), t.muted);
                return size * 1.4;
            }
        }
        let label = if alt.is_empty() { format!("[{}: {src}]", crate::i18n::tr("imagen")) } else { format!("[{}: {alt}]", crate::i18n::tr("imagen")) };
        self.p.text(pos2(x, y), Align2::LEFT_TOP, label, ui_font(size), t.muted);
        size * 1.4
    }
}

impl PreviewState {
    pub fn new(html: bool) -> Self {
        Self {
            html,
            blocks: vec![],
            version: None,
            scroll: 0.0,
            glide: Default::default(),
            pictures: HashMap::new(),
            anchors: vec![],
            jump: None,
            find: String::new(),
            find_ignore_case: true,
            step: None,
            seek: None,
            picked: None,
            hits: vec![],
            cur: None,
            counted: (String::new(), true, None),
            zoom: 1.0,
            zoom_spot: None,
            view: Rect::ZERO,
            height: 0.0,
            follow: None,
            followed: None,
            follow_top: false,
            src_lines: 0,
            marks: vec![],
            sel: TextSel::default(),
            context: None,
        }
    }

    /// Dibuja la vista previa. Devuelve si se ha hecho clic en ella y el
    /// enlace pulsado, si lo hay.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        version: u64,
        source: impl FnOnce() -> String,
        base: &Path,
        lk: &Look,
        interactive: bool,
        keys: bool,
    ) -> (bool, Option<String>) {
        if self.version != Some(version) {
            let src = source();
            self.blocks = if self.html { html_blocks(&src) } else { markdown_blocks(&src) };
            self.src_lines = src.lines().count().max(1);
            // Lo elegido era de otro texto.
            if self.version.is_some() {
                self.sel.clear();
            }
            self.version = Some(version);
        }
        self.view = rect;
        // Ctrl+rueda: el tamaño, hacia donde está el ratón.
        if interactive && ui.rect_contains_pointer(rect) {
            let (zd, at) = ui.input(|i| (i.zoom_delta(), i.pointer.hover_pos()));
            if (zd - 1.0).abs() > 0.0005 {
                self.set_zoom(self.zoom * zd, at);
            }
        }
        let t = &lk.t;
        let resp = ui.interact(rect, ui.scope_id().with("preview"), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        let size = lk.size * 1.08 * self.zoom;
        let sb = 10.0;
        let w = (rect.width() - sb - 64.0).clamp(120.0, 900.0 * self.zoom.max(1.0));
        let x = rect.left() + ((rect.width() - sb - w) * 0.5).clamp(16.0, 60.0);
        let scroll_before = self.scroll;
        if interactive && ui.rect_contains_pointer(rect) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
            self.glide.fingers(ui);
        }
        self.scroll -= self.glide.coast(ui).y;
        if keys {
            let unkeyed = self.scroll;
            let page = rect.height() * 0.9;
            ui.input(|i| {
                for ev in &i.events {
                    // Ctrl+C y Ctrl+A: copiar lo elegido y elegirlo todo.
                    if matches!(ev, egui::Event::Copy | egui::Event::Cut) {
                        self.sel.want_copy = true;
                    }
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                        if *key == Key::A && modifiers.command && !modifiers.shift && !modifiers.alt {
                            self.sel.want_all = true;
                        }
                        if modifiers.ctrl || modifiers.alt {
                            continue;
                        }
                        match key {
                            Key::ArrowDown => self.scroll += 50.0,
                            Key::ArrowUp => self.scroll -= 50.0,
                            Key::PageDown | Key::Space => self.scroll += page,
                            Key::PageUp => self.scroll -= page,
                            Key::Home => self.scroll = 0.0,
                            Key::End => self.scroll = f32::MAX,
                            _ => {}
                        }
                    }
                }
            });
            if self.scroll != unkeyed {
                self.glide.stop();
            }
        }
        // El final se mira antes de dibujar (con el alto de la vez anterior):
        // si no, se veía un momento pasado de largo y temblaba.
        let known_max = (self.height > 0.0).then(|| (self.height + PAD_END - rect.height()).max(0.0));
        self.scroll = match known_max {
            Some(max) => self.glide.edge(ui, scroll_before, self.scroll, max, rect.height()),
            None => self.scroll.max(0.0),
        };
        let drawn = self.scroll;
        let blocks = std::mem::take(&mut self.blocks);
        let top = rect.top() + PAD_TOP - self.scroll;
        // Si cambia lo buscado o el texto, la coincidencia actual ya no es la misma.
        let counted = (self.find.clone(), self.find_ignore_case, self.version);
        if counted != self.counted {
            self.counted = counted;
            self.cur = None;
        }
        let find = (!self.find.is_empty()).then(|| (self.find.clone(), self.find_ignore_case));
        let sel = self.sel.range();
        let mut cx = Cx { p: p.clone(), lk, size, zoom: self.zoom, clip: rect, base, ctx: ui.ctx().clone(), links: vec![], pictures: &mut self.pictures, origin: top, anchors: vec![], compact: false, find, hits: vec![], cur: self.cur, marks: vec![], pieces: vec![], sel, sep: "", lead: String::new(), nest: 0 };
        let end = cx.blocks(&blocks, x, w, top, false);
        let links = std::mem::take(&mut cx.links);
        let pieces = std::mem::take(&mut cx.pieces);
        self.anchors = std::mem::take(&mut cx.anchors);
        self.hits = std::mem::take(&mut cx.hits);
        self.marks = std::mem::take(&mut cx.marks);
        self.marks.sort_by_key(|m| m.0);
        let height = end - top;
        self.height = height;
        let view_h = rect.height();
        // Con otro tamaño, lo que se estaba viendo sigue a la misma altura.
        if let Some(s) = self.zoom_spot.take() {
            self.scroll = (self.spot_y(&s) + PAD_TOP - s.off).max(0.0);
            ui.ctx().request_repaint();
        }
        // Ir a la parte del cursor: la altura de su línea en lo que se ve.
        if self.follow.is_some() && self.follow != self.followed {
            let l = self.follow.unwrap_or(0);
            self.followed = self.follow;
            let target = self.line_y(l, height);
            let above = if std::mem::take(&mut self.follow_top) { 8.0 } else { view_h * 0.3 };
            self.scroll = (target - above).max(0.0);
            ui.ctx().request_repaint();
        }
        // A la coincidencia elegida en la lista de Buscar (después de seguir
        // al cursor, que también se ha movido ahí, para que mande esta).
        if let Some((line, col)) = self.seek.take() {
            match self.hit_for(line, col) {
                Some(k) => {
                    self.cur = Some(k);
                    self.show_hit(k, view_h);
                }
                // Aquí no se ve (en la dirección de un enlace...): a su parte, al menos.
                None => {
                    self.cur = None;
                    self.scroll = (self.line_y(line, height) - view_h * 0.3).max(0.0);
                }
            }
            ui.ctx().request_repaint();
        }
        // F3: a la siguiente coincidencia (o la anterior), dando la vuelta;
        // sin ninguna elegida, desde lo que se ve.
        if let Some(fwd) = self.step.take() {
            let n = self.hits.len();
            if n > 0 {
                let k = match self.cur.filter(|&c| c < n) {
                    Some(c) if fwd => (c + 1) % n,
                    Some(c) => (c + n - 1) % n,
                    None if fwd => self.hits.iter().position(|h| h.y >= self.scroll - 1.0).unwrap_or(0),
                    None => self.hits.iter().rposition(|h| h.y <= self.scroll + view_h - 60.0).unwrap_or(n - 1),
                };
                self.cur = Some(k);
                self.picked = self.hit_place(k);
                self.show_hit(k, view_h);
            }
            ui.ctx().request_repaint();
        }
        if self.find.is_empty() {
            self.cur = None;
        }
        // Ir a un destino pedido desde otro fichero, ahora que se sabe dónde está.
        if let Some(target) = self.jump.take() {
            if let Some(ay) = self.anchor_y(&target) {
                self.scroll = (ay - 8.0).max(0.0);
            }
            ui.ctx().request_repaint();
        }
        self.blocks = blocks;
        let total = height + PAD_END;
        let max_scroll = (total - view_h).max(0.0);
        // El alto se mide restando y baila unas milésimas: eso no es un cambio.
        let max_scroll = known_max.filter(|m| (m - max_scroll).abs() < 0.1).unwrap_or(max_scroll);
        // Lo que está estirado el borde, si no se ha ido a otro sitio.
        let (mut above, mut below) = (0.0, 0.0);
        if self.scroll == drawn {
            above = drawn.min(0.0);
            below = known_max.map_or(0.0, |m| (drawn - m).max(0.0));
        } else {
            self.glide.stop();
        }
        let settled = self.scroll.clamp(above, max_scroll + below);
        if settled != self.scroll {
            self.scroll = settled;
            ui.ctx().request_repaint();
        }
        if blocks_empty(&self.blocks) {
            p.text(rect.center(), Align2::CENTER_CENTER, tr("Nada que mostrar"), ui_font(lk.size), t.muted);
        }
        // Los enlaces: la mano al pasar y abrirlos al pulsar.
        let mut clicked_link = None;
        let mut over_link = None;
        if interactive {
            if let Some(mouse) = resp.hover_pos() {
                // Sobre un texto, el cursor de elegirlo.
                if !self.sel.dragging() && pieces.iter().any(|pc| Rect::from_min_size(pc.at, pc.galley.size()).contains(mouse)) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                for (at, galley, ranges) in &links {
                    let r = Rect::from_min_size(*at, galley.size());
                    if r.contains(mouse) {
                        let idx = galley.cursor_from_pos(mouse - *at).index.0;
                        if let Some((_, _, url)) = ranges.iter().find(|(a, b, _)| idx >= *a && idx < *b) {
                            if !self.sel.dragging() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            over_link = Some(url.clone());
                            if resp.clicked() {
                                clicked_link = Some(url.clone());
                            }
                        }
                    }
                }
            }
        }
        // Elegir texto con el ratón (no en la barra de desplazamiento).
        let area = Rect::from_min_max(rect.min, pos2(rect.right() - sb, rect.bottom()));
        let out = self.sel.interact(ui, area, interactive && resp.contains_pointer() , &pieces);
        if out.scroll != 0.0 {
            self.glide.stop();
            self.scroll = (self.scroll + out.scroll).clamp(0.0, max_scroll);
        }
        let started = out.started;
        if let Some(at) = out.menu {
            self.context = Some(crate::viewsel::ViewMenu { at, copy: out.chosen, link: over_link, image: None, pdf: false });
        }
        // La barra de desplazamiento.
        if max_scroll > 0.0 {
            let track = Rect::from_min_max(pos2(rect.right() - sb, rect.top()), rect.max);
            let th = (rect.height() * rect.height() / total).max(28.0);
            let span = (rect.height() - th).max(1.0);
            let r = ui.interact(track, ui.scope_id().with("preview-sb"), Sense::click_and_drag());
            if r.dragged() {
                self.scroll = (self.scroll + r.drag_delta().y * max_scroll / span).clamp(0.0, max_scroll);
            }
            let thumb = Rect::from_min_size(pos2(track.left() + 2.0, track.top() + span * self.scroll.clamp(0.0, max_scroll) / max_scroll), vec2(sb - 4.0, th));
            ui.painter_at(track).rect_filled(thumb, 3.0, if r.hovered() || r.dragged() { t.muted } else { t.border });
        }
        // Un enlace a otra parte de este documento no sale de aquí.
        if let Some(url) = clicked_link.as_deref().filter(|u| u.starts_with('#')) {
            // (si no está, se queda: lo avisa quien lo recibe)
            if let Some(ay) = self.anchor_y(url) {
                self.scroll = (ay - 8.0).clamp(0.0, max_scroll);
                self.glide.stop();
                ui.ctx().request_repaint();
                clicked_link = None;
            }
        }
        (resp.clicked() || started, clicked_link)
    }
}

fn blocks_empty(b: &[Block]) -> bool {
    b.is_empty()
}

/// Lo que cabe en pasos de un acumulado (en logaritmo), quitándolo de él.
pub fn steps_of(acc: &mut f32) -> i32 {
    const STEP: f32 = 0.113; // ln(1.12)
    let mut n = 0;
    while *acc >= STEP {
        *acc -= STEP;
        n += 1;
    }
    while *acc <= -STEP {
        *acc += STEP;
        n -= 1;
    }
    n
}

/// Repetir un paso de zoom `n` veces (con su signo).
pub fn repeat_steps(n: i32, mut f: impl FnMut(i32)) {
    for _ in 0..n.unsigned_abs() {
        f(n.signum());
    }
}


// ---- Para imprimir --------------------------------------------------------------

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn runs_html(runs: &[Run], out: &mut String) {
    for r in runs {
        let mut open = String::new();
        let mut close = String::new();
        if let Some(url) = &r.style.link {
            open.push_str(&format!("<a href=\"{}\">", html_esc(url)));
            close.insert_str(0, "</a>");
        }
        for (on, tag) in [(r.style.bold, "strong"), (r.style.italic, "em"), (r.style.strike, "del"), (r.style.code, "code")] {
            if on {
                open.push_str(&format!("<{tag}>"));
                close.insert_str(0, &format!("</{tag}>"));
            }
        }
        out.push_str(&open);
        out.push_str(&html_esc(&r.text));
        out.push_str(&close);
    }
}

/// Los bloques de la vista previa, en HTML (para imprimirlos como se ven,
/// con los colores que ponga la hoja de estilo). Las imágenes con su ruta
/// entera, desde `base`.
pub fn blocks_html(blocks: &[Block], base: &Path) -> String {
    let mut out = String::new();
    for b in blocks {
        match b {
            Block::Anchor(id) => out.push_str(&format!("<a id=\"{}\"></a>", html_esc(id))),
            Block::Heading(level, runs) => {
                let l = (*level).clamp(1, 6);
                out.push_str(&format!("<h{l}>"));
                runs_html(runs, &mut out);
                out.push_str(&format!("</h{l}>\n"));
            }
            Block::Para(runs) => {
                out.push_str("<p>");
                runs_html(runs, &mut out);
                out.push_str("</p>\n");
            }
            Block::Code(code, _) => out.push_str(&format!("<pre>{}</pre>\n", html_esc(code.trim_end_matches('\n')))),
            Block::List { ordered, start, items } => {
                out.push_str(&if *ordered { format!("<ol start=\"{start}\">") } else { "<ul>".into() });
                for it in items {
                    out.push_str("<li>");
                    out.push_str(&blocks_html(it, base));
                    out.push_str("</li>");
                }
                out.push_str(if *ordered { "</ol>\n" } else { "</ul>\n" });
            }
            Block::Quote(inner) => out.push_str(&format!("<blockquote>{}</blockquote>\n", blocks_html(inner, base))),
            Block::Rule => out.push_str("<hr>\n"),
            Block::Image { src, alt } => {
                let url = if src.contains("://") || src.starts_with("data:") { src.clone() } else { crate::sys::file_url(&base.join(src)) };
                out.push_str(&format!("<p><img src=\"{}\" alt=\"{}\"></p>\n", html_esc(&url), html_esc(alt)));
            }
            Block::Table { rows, header } => {
                out.push_str("<table>");
                for (i, row) in rows.iter().enumerate() {
                    out.push_str("<tr>");
                    let tag = if *header && i == 0 { "th" } else { "td" };
                    for cell in row {
                        out.push_str(&format!("<{tag}>"));
                        runs_html(cell, &mut out);
                        out.push_str(&format!("</{tag}>"));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</table>\n");
            }
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_and_slugs() {
        assert_eq!(slug("Instalar en Linux"), "instalar-en-linux");
        assert_eq!(slug("¿Qué tiene? (v0.5)"), "qué-tiene-v05");
        assert_eq!(percent_decode("qu%C3%A9-tiene"), "qué-tiene");
        // `{#id}` en Markdown y `id` en HTML son destinos.
        assert!(markdown_blocks("## Hola {#saludo}\n").iter().any(|b| matches!(b, Block::Anchor(a) if a == "saludo")));
        assert!(html_blocks("<h2 id=\"uno\">Uno</h2><p>a <a name=\"dos\"></a>b</p>").iter().filter(|b| matches!(b, Block::Anchor(_))).count() == 2);
    }

    /// Un fotograma sin ventana, con esos eventos del ratón y del teclado:
    /// devuelve lo que se haya mandado al portapapeles.
    fn frame(ctx: &egui::Context, pv: &mut PreviewState, src: &str, time: f64, events: Vec<egui::Event>) -> Option<String> {
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(time), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            pv.ui(ui, rect, 1, || src.to_string(), Path::new("."), &lk, true, true);
        });
        out.textures_delta.clear();
        out.platform_output.commands.into_iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(s) => Some(s),
            _ => None,
        })
    }

    #[test]
    fn select_and_copy() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src = "# Título\n\nUn **texto** con [enlace](http://x.y).\n\n- uno\n- dos\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let all = "Título\n\nUn texto con enlace.\n\n• uno\n• dos\n\na\tb\n1\t2";
        let mut pv = PreviewState::new(false);
        let button = |pos: Pos2, button: PointerButton, pressed: bool| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let ctrl_a = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers { ctrl: true, command: true, ..Default::default() } };
        let mut t = 0.0;
        let mut run = |pv: &mut PreviewState, events: Vec<Event>| {
            t += 0.2;
            frame(&ctx, pv, src, t, events)
        };
        // Sin nada elegido, Ctrl+C no copia nada.
        assert_eq!(run(&mut pv, vec![Event::Copy]), None);
        // Ctrl+A y Ctrl+C: todo lo que se ve, no el Markdown.
        run(&mut pv, vec![ctrl_a]);
        assert_eq!(run(&mut pv, vec![Event::Copy]).as_deref(), Some(all));
        // Un clic lo suelta.
        let (top, bottom) = (pos2(40.0, 4.0), pos2(700.0, 590.0));
        run(&mut pv, vec![Event::PointerMoved(top)]);
        run(&mut pv, vec![button(top, PointerButton::Primary, true)]);
        run(&mut pv, vec![button(top, PointerButton::Primary, false)]);
        assert_eq!(run(&mut pv, vec![Event::Copy]), None);
        // Arrastrar de arriba abajo lo elige todo.
        run(&mut pv, vec![button(top, PointerButton::Primary, true)]);
        run(&mut pv, vec![Event::PointerMoved(pos2(300.0, 300.0))]);
        run(&mut pv, vec![Event::PointerMoved(bottom)]);
        run(&mut pv, vec![button(bottom, PointerButton::Primary, false)]);
        assert_eq!(run(&mut pv, vec![Event::Copy]).as_deref(), Some(all));
        // El botón derecho: el menú, con lo elegido para copiar.
        let mid = pos2(300.0, 300.0);
        run(&mut pv, vec![Event::PointerMoved(mid)]);
        run(&mut pv, vec![button(mid, PointerButton::Secondary, true)]);
        run(&mut pv, vec![button(mid, PointerButton::Secondary, false)]);
        let menu = pv.context.take().expect("el menú");
        assert_eq!((menu.copy.as_deref(), menu.at), (Some(all), mid));
        // Si el texto cambia, lo elegido se suelta.
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            pv.ui(ui, rect, 2, || "otro".to_string(), Path::new("."), &lk, true, true);
        });
        out.textures_delta.clear();
        assert!(!pv.sel.has());
    }

    #[test]
    fn double_click_selects_the_word() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src = "Una frase cualquiera\n";
        let mut pv = PreviewState::new(false);
        // El párrafo empieza en (32, 22): la primera palabra está ahí mismo.
        let at = pos2(40.0, 30.0);
        let click = |pressed: bool| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut t = 0.0;
        for events in [vec![Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![click(true)], vec![click(false)]] {
            t += 0.05;
            frame(&ctx, &mut pv, src, t, events);
        }
        assert_eq!(frame(&ctx, &mut pv, src, 1.0, vec![Event::Copy]).as_deref(), Some("Una"));
    }

    fn plain(runs: &[Run]) -> String {
        runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// Lo buscado en la vista previa sabe de qué línea y columna del fuente
    /// sale (también en el código y en las tablas), y la lista de Buscar
    /// lleva a la que es aunque en el fuente haya más (la dirección de un enlace).
    #[test]
    fn hits_know_their_place_in_the_source() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src = "# Hola cid\n\nUn [enlace](https://x/cid) y **Cid**\nsigue cid\n\n```\nfn cid() {}\n  cid\n```\n\n| a | b |\n|---|---|\n| x cid | cid |\n";
        let mut pv = PreviewState::new(false);
        pv.find = "cid".into();
        frame(&ctx, &mut pv, src, 0.1, vec![]);
        let places: Vec<(usize, usize)> = pv.hits.iter().map(|h| (h.line, h.col)).collect();
        assert_eq!(places, vec![(0, 7), (2, 31), (3, 6), (6, 3), (7, 2), (12, 4), (12, 10)]);
        // La de la dirección del enlace no se ve: va a la de su línea que sí.
        pv.seek = Some((2, 22));
        frame(&ctx, &mut pv, src, 0.2, vec![]);
        assert_eq!(pv.cur, Some(1));
        pv.seek = Some((12, 10));
        frame(&ctx, &mut pv, src, 0.3, vec![]);
        assert_eq!(pv.cur, Some(6));
        // F3 da la vuelta y dice adónde ha ido, para que la lista marque la misma.
        pv.step = Some(true);
        frame(&ctx, &mut pv, src, 0.4, vec![]);
        assert_eq!((pv.cur, pv.picked.take()), (Some(0), Some((0, 7))));
        pv.step = Some(false);
        frame(&ctx, &mut pv, src, 0.5, vec![]);
        assert_eq!((pv.cur, pv.picked.take()), (Some(6), Some((12, 10))));
        // Otra cosa que buscar: ya no hay actual.
        pv.find = "sigue".into();
        frame(&ctx, &mut pv, src, 0.6, vec![]);
        assert_eq!(pv.cur, None);
        // En HTML también se sabe la línea.
        let mut pv = PreviewState::new(true);
        pv.find = "cid".into();
        frame(&ctx, &mut pv, "<h1>Uno</h1>\n<p>dos\n  tres cid</p>\n<pre>\nuno\ncid</pre>", 0.7, vec![]);
        let lines: Vec<usize> = pv.hits.iter().map(|h| h.line).collect();
        assert_eq!(lines, vec![2, 5]);
    }

    #[test]
    fn markdown_structure() {
        let b = markdown_blocks("# Título\n\nUn **texto** con [enlace](http://x.y).\n\n- uno\n- dos\n\n```\ncódigo\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(matches!(&b[0], Block::Heading(1, r) if plain(r) == "Título"));
        match &b[1] {
            Block::Para(r) => {
                assert_eq!(plain(r), "Un texto con enlace.");
                assert!(r.iter().any(|x| x.style.bold && x.text == "texto"));
                assert!(r.iter().any(|x| x.style.link.as_deref() == Some("http://x.y")));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&b[2], Block::List { ordered: false, items, .. } if items.len() == 2));
        assert!(matches!(&b[3], Block::Code(c, 8) if c == "código"));
        assert!(matches!(&b[4], Block::Table { rows, header: true } if rows.len() == 2 && rows[1].len() == 2));
    }

    #[test]
    fn html_structure() {
        let b = html_blocks(
            "<html><head><title>x</title><style>p{}</style></head><body><h1>Hola &amp; adi&oacute;s</h1>\n<p>Un <b>texto</b>\n  con <a href='a.html'>enlace</a></p><ul><li>uno<li>dos</ul><pre>a\n b</pre><table><tr><th>c</th></tr><tr><td>1</td></tr></table></body></html>",
        );
        assert!(matches!(&b[0], Block::Heading(1, r) if plain(r) == "Hola & adiós"), "{b:?}");
        assert!(matches!(&b[1], Block::Para(r) if plain(r) == "Un texto con enlace"), "{b:?}");
        assert!(matches!(&b[2], Block::List { items, .. } if items.len() == 2), "{b:?}");
        assert!(matches!(&b[3], Block::Code(c, _) if c == "a\n b"), "{b:?}");
        assert!(matches!(&b[4], Block::Table { rows, header: true } if rows.len() == 2), "{b:?}");
    }

    #[test]
    fn zoom_steps() {
        let mut pv = PreviewState::new(false);
        assert_eq!(pv.zoom(), 1.0);
        pv.step_zoom(1);
        assert_eq!(pv.zoom(), 1.1);
        pv.step_zoom(-1);
        pv.step_zoom(-1);
        assert_eq!(pv.zoom(), 0.9);
        // Desde un tamaño de la rueda, al paso de al lado.
        pv.set_zoom(1.3, None);
        pv.step_zoom(1);
        assert_eq!(pv.zoom(), 1.5);
        pv.set_zoom(1.3, None);
        pv.step_zoom(-1);
        assert_eq!(pv.zoom(), 1.25);
        // Sin pasarse de los extremos; 0, el normal.
        for _ in 0..20 {
            pv.step_zoom(1);
        }
        assert_eq!(pv.zoom(), ZOOM_MAX);
        pv.set_zoom(100.0, None);
        assert_eq!(pv.zoom(), ZOOM_MAX);
        pv.set_zoom(f32::NAN, None);
        assert_eq!(pv.zoom(), ZOOM_MAX);
        pv.step_zoom(0);
        assert_eq!(pv.zoom(), 1.0);
        assert_eq!(PreviewState::new(false).with_zoom(0.1).zoom(), ZOOM_MIN);
    }

    /// El tramo del documento (entre dos textos apuntados) en el que cae el
    /// centro de la vista, y cuánto de él.
    fn at_center(pv: &PreviewState) -> (usize, f32) {
        let s = pv.spot(pv.scroll - PAD_TOP + 300.0, 300.0);
        (s.seg, s.t)
    }

    /// Al acercar o alejar, lo que se estaba leyendo sigue en el centro.
    #[test]
    fn zoom_keeps_the_place() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src: String = (1..=80).map(|i| format!("## Parte {i}\n\nUn párrafo de la parte {i}, con algo de texto para que ocupe.\n\n")).collect();
        let mut pv = PreviewState::new(false);
        frame(&ctx, &mut pv, &src, 0.1, vec![]);
        pv.scroll = 2000.0;
        frame(&ctx, &mut pv, &src, 0.2, vec![]);
        let before = at_center(&pv);
        for (i, z) in [2.0, 0.75, 1.0].into_iter().enumerate() {
            pv.set_zoom(z, None);
            frame(&ctx, &mut pv, &src, 0.3 + i as f64, vec![]);
            frame(&ctx, &mut pv, &src, 0.4 + i as f64, vec![]);
            let now = at_center(&pv);
            assert_eq!(now.0, before.0, "a {z}: {now:?} en vez de {before:?}");
            assert!((now.1 - before.1).abs() < 0.05, "a {z}: {now:?} en vez de {before:?}");
        }
        assert!((pv.scroll - 2000.0).abs() < 2.0, "{}", pv.scroll);
    }

    #[test]
    fn pasos_de_zoom() {
        let mut acc = 1.3f32.ln();
        assert_eq!(steps_of(&mut acc), 2);
        acc += 0.9f32.ln();
        assert_eq!(steps_of(&mut acc), 0);
        acc += 0.8f32.ln();
        assert_eq!(steps_of(&mut acc), -2);
    }

    /// Con dos dedos, el final cede y vuelve una sola vez, como en un PDF: ni
    /// al llegar con inercia ni al empujar estando ya en él tiembla.
    #[test]
    fn el_final_no_tiembla() {
        use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src: String = (1..=80).map(|i| format!("## Parte {i}\n\nUn párrafo de la parte {i}.\n\n")).collect();
        let mut pv = PreviewState::new(false);
        let mut t = 0.0;
        // Lo que se ha dibujado pasado del final (negativo: lo que falta).
        let mut step = |pv: &mut PreviewState, wheel: Option<(f32, TouchPhase)>| {
            t += 1.0 / 60.0;
            let mut ev = vec![Event::PointerMoved(pos2(400.0, 300.0))];
            if let Some((dy, phase)) = wheel {
                ev.push(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, dy), phase, source: MouseWheelSource::Trackpad, modifiers: Modifiers::NONE });
            }
            frame(&ctx, pv, &src, t, ev);
            pv.scroll - (pv.height + PAD_END - 600.0)
        };
        // Sale, llega a lo más lejos, vuelve y se queda clavado.
        let one_bounce = |v: &[f32]| {
            let top = v.iter().copied().fold(f32::MIN, f32::max);
            let at = v.iter().position(|p| *p == top).unwrap();
            assert!(top > 1.0 && top <= 120.5, "{top}");
            assert!(v[..=at].windows(2).all(|w| w[1] >= w[0] - 0.01), "{v:?}");
            assert!(v[at..].windows(2).all(|w| w[1] <= w[0] + 0.01), "{v:?}");
            assert!(v[v.len() - 60..].iter().all(|p| p.abs() < 0.01), "{v:?}");
        };
        step(&mut pv, None);
        pv.scroll = pv.height - 2200.0;
        // Un empujón muy rápido que llega al final con mucha inercia.
        let mut v = vec![];
        for _ in 0..6 {
            v.push(step(&mut pv, Some((-90.0, TouchPhase::Move))));
        }
        v.push(step(&mut pv, Some((0.0, TouchPhase::End))));
        assert!(pv.glide.coasting && *v.last().unwrap() < -300.0, "{v:?}");
        v.extend((0..240).map(|_| step(&mut pv, None)));
        one_bounce(&v);
        // Y otro estando ya en el final.
        let mut v = vec![];
        for _ in 0..8 {
            v.push(step(&mut pv, Some((-60.0, TouchPhase::Move))));
        }
        v.push(step(&mut pv, Some((0.0, TouchPhase::End))));
        v.extend((0..240).map(|_| step(&mut pv, None)));
        one_bounce(&v);
        // Con la rueda del ratón o las teclas, tope seco.
        frame(&ctx, &mut pv, &src, 100.0, vec![Event::Key { key: Key::PageDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        assert!((pv.scroll - (pv.height + PAD_END - 600.0)).abs() < 0.1);
    }

    /// Ctrl+rueda (o el pellizco) sobre la vista.
    #[test]
    fn zoom_with_wheel() {
        use egui::Event;
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let src = "# Título\n\nUn texto cualquiera.\n";
        let mut pv = PreviewState::new(false);
        pv.step_zoom(1);
        assert_eq!(pv.zoom(), 1.1);
        pv.step_zoom(0);
        assert_eq!(pv.zoom(), 1.0);
        pv.set_zoom(0.9, None);
        // Ctrl+rueda sobre la vista.
        let mid = pos2(300.0, 300.0);
        frame(&ctx, &mut pv, src, 10.0, vec![Event::PointerMoved(mid)]);
        frame(&ctx, &mut pv, src, 10.1, vec![Event::Zoom(1.5)]);
        assert!((pv.zoom() - 1.35).abs() < 0.001, "{}", pv.zoom());
        // Fuera de ella, no.
        frame(&ctx, &mut pv, src, 10.2, vec![Event::PointerMoved(pos2(900.0, 300.0))]);
        frame(&ctx, &mut pv, src, 10.3, vec![Event::Zoom(1.5)]);
        assert!((pv.zoom() - 1.35).abs() < 0.001, "{}", pv.zoom());
    }
}
