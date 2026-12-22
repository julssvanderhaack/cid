//! La nota abierta: una cinta arriba (Inicio e Insertar, como en OneNote) y la
//! página, que se edita tal cual se ve: tipografías, tamaños, colores,
//! listas, tareas, sangría, tablas, imágenes y enlaces.

use super::html;
use super::model::*;
use crate::app::{Action, App};
use crate::i18n::tr;
use crate::theme::{alpha, mix, Theme};
use crate::widgets::{draw_icon, elide, text_w, ui_bold, ui_font, Icon, Look};
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontFamily, FontId, Galley, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

#[derive(Clone, Debug)]
pub enum Cmd {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Font(String),
    Size(f32),
    Color(Option<Color32>),
    Mark(Option<Color32>),
    ClearFormat,
    Kind(Kind),
    Indent(i8),
    Align(Align),
    Table(usize, usize),
    AskImage,
    ImageFile(PathBuf),
    AskLink,
    SetLink(String),
    Unlink,
    Date,
    Time,
    Rule,
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DelRow,
    DelCol,
    DelTable,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
    Redo,
    OpenImage,
    ImageNatural,
    DelImage,
}

/// Lo que se ve de un texto (un párrafo o una celda) en esta pasada.
struct TextLay {
    b: usize,
    cell: Option<(usize, usize)>,
    origin: Pos2,
    galley: Arc<Galley>,
    /// La casilla de una tarea.
    check: Option<Rect>,
}

struct BlockLay {
    rect: Rect,
    /// Una imagen: el asa para cambiarle el tamaño.
    grip: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pop {
    Font,
    Size,
    Color,
    Mark,
    Style,
    Table,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Select,
    Image(usize, f32, f32),
}

pub struct NoteView {
    pub path: PathBuf,
    pub page: Page,
    pub cur: Pos,
    pub anchor: Pos,
    /// El estilo para lo próximo que se escriba (tras pulsar negrita sin nada elegido...).
    pending: Option<Style>,
    undo: Vec<(Vec<Block>, Pos)>,
    redo: Vec<(Vec<Block>, Pos)>,
    last_edit: (u8, Option<Instant>),
    pub dirty: bool,
    pub version: u64,
    pub mtime: Option<SystemTime>,
    scroll: f32,
    want_x: Option<f32>,
    texts: Vec<TextLay>,
    blocks: Vec<BlockLay>,
    content_h: f32,
    tab: u8,
    pop: Option<(Pop, Rect)>,
    pop_filter: String,
    pop_scroll: f32,
    drag: Option<Drag>,
    reveal: bool,
    /// Llevar lo elegido a la vista (desde Buscar o Navegar): arriba del todo
    /// (`true`, un título) o, si no se ve, a un tercio de arriba.
    jump: Option<bool>,
    blink: f64,
    textures: HashMap<String, Option<(egui::TextureHandle, [usize; 2])>>,
    /// El zoom con el que se ha colocado la página (el de los ajustes; si
    /// cambia, lo que se estaba viendo sigue en su sitio).
    zoom: f32,
}

/// Un sitio de la página que no depende del zoom: un bloque y cuánto de su alto.
#[derive(Clone, Copy, Debug)]
struct Spot {
    b: usize,
    t: f32,
}

/// La tipografía que toca: una familia de egui y si la cursiva va inclinada a mano.
pub struct FontCtx<'a> {
    pub have: &'a HashSet<String>,
    pub italic_real: &'a HashMap<String, bool>,
    pub want: Vec<String>,
}

impl FontCtx<'_> {
    fn family(&mut self, st: &Style, kind_bold: bool, kind_italic: bool, code: bool) -> (FontFamily, bool) {
        let b = st.b || kind_bold;
        let i = st.i || kind_italic;
        if code || st.code || st.font == "JetBrains Mono" {
            return match (b, i) {
                (true, _) => (FontFamily::Name("mono-bold".into()), i),
                (false, true) => (FontFamily::Name("mono-italic".into()), false),
                _ => (FontFamily::Monospace, false),
            };
        }
        if st.font.is_empty() || st.font == "Ubuntu" {
            return (if b { FontFamily::Name("ui-bold".into()) } else { FontFamily::Proportional }, i);
        }
        let key = format!("nf:{}", st.font);
        if !self.have.contains(&key) {
            if !self.want.contains(&st.font) {
                self.want.push(st.font.clone());
            }
            return (if b { FontFamily::Name("ui-bold".into()) } else { FontFamily::Proportional }, i);
        }
        let real_i = self.italic_real.get(&st.font).copied().unwrap_or(false);
        match (b, i) {
            (true, _) => (FontFamily::Name(format!("{key}:b").into()), i),
            (false, true) => (FontFamily::Name(format!("{key}:i").into()), !real_i),
            _ => (FontFamily::Name(key.into()), false),
        }
    }
}

pub const BASE: f32 = 15.0;

/// Tamaño, negrita, cursiva y color de cada tipo de párrafo.
fn kind_look(k: Kind, t: &Theme) -> (f32, bool, bool, Color32) {
    let head = mix(t.fg, t.blue, 0.55);
    match k {
        Kind::Title => (28.0, false, false, t.fg),
        Kind::H1 => (23.0, true, false, head),
        Kind::H2 => (19.0, true, false, head),
        Kind::H3 => (16.5, true, false, mix(t.fg, t.blue, 0.35)),
        Kind::Quote => (BASE, false, true, mix(t.fg, t.muted, 0.5)),
        Kind::Code => (BASE - 1.5, false, false, t.fg),
        _ => (BASE, false, false, t.fg),
    }
}

/// El texto de un párrafo, para colocarlo; `z`: el zoom con el que se ve.
fn para_job(p: &Para, t: &Theme, wrap: f32, z: f32, fc: &mut FontCtx) -> LayoutJob {
    let (ksize, kb, ki, kcolor) = kind_look(p.kind, t);
    let code = p.kind == Kind::Code;
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap.max(20.0);
    job.halign = match p.align {
        Align::Left => egui::Align::LEFT,
        Align::Center => egui::Align::Center,
        Align::Right => egui::Align::RIGHT,
    };
    let fmt = |st: &Style, fc: &mut FontCtx| {
        let size = if st.size > 0.0 { st.size } else { ksize } * z;
        let (family, synth_i) = fc.family(st, kb, ki, code);
        let mut color = st.color.unwrap_or(if st.link.is_empty() { kcolor } else { t.blue });
        if st.mark.is_some() && st.color.is_none() {
            color = Color32::from_rgb(0x1c, 0x1c, 0x1c);
        }
        let line = Stroke::new((size / 14.0).max(1.0), color);
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            background: st.mark.unwrap_or(if st.code && !code { alpha(t.muted, 0.18) } else { Color32::TRANSPARENT }),
            italics: synth_i,
            underline: if st.u || !st.link.is_empty() { line } else { Stroke::NONE },
            strikethrough: if st.s { line } else { Stroke::NONE },
            ..Default::default()
        }
    };
    let mut any = false;
    for r in &p.runs {
        if r.text.is_empty() {
            continue;
        }
        any = true;
        let f = fmt(&r.st, fc);
        job.append(&r.text, 0.0, f);
    }
    if !any {
        let st = p.runs.first().map(|r| r.st.clone()).unwrap_or_default();
        let f = fmt(&st, fc);
        job.append("", 0.0, f);
    }
    job
}

/// La fecha que hay en ese carácter de un texto, si hay una.
fn date_at(text: &str, c: usize) -> Option<String> {
    crate::agenda::find_dates(text, this_year()).into_iter().find(|(a, b, _)| c >= *a && c <= *b).map(|x| x.2)
}

fn this_year() -> i64 {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64 / 86400).unwrap_or(0);
    crate::agenda::civil_from_days(days).0
}

fn cc(g: &Galley, c: usize, next_row: bool) -> CCursor {
    CCursor { prefer_next_row: next_row, ..CCursor::new(c.min(g.end().index.0)) }
}

const INDENT: f32 = 28.0;

/// Los colores de la cinta: los de texto y los de resaltar.
const TEXT_COLORS: [u32; 10] = [0xe5484d, 0xf76b15, 0xffc53d, 0x46a758, 0x12a594, 0x0090ff, 0x3e63dd, 0x8e4ec6, 0xd6409f, 0x8b8d98];
const MARK_COLORS: [u32; 6] = [0xfff176, 0xa5f3a0, 0x9be7ff, 0xffb3d1, 0xffcc80, 0xd1c4e9];
const SIZES: [f32; 15] = [9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0];

fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

pub fn stamp_human() -> String {
    crate::sys::date("%Y-%m-%d %H:%M", None)
}

/// El texto de una nota. Si no es UTF-8 (una exportada de otro programa) se
/// lee como se pueda y se aparta una copia del original: el primer guardado
/// automático la sustituiría.
fn read_note_text(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).unwrap_or_else(|e| {
            let _ = crate::fsutil::keep_bad(path);
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        }),
        Err(_) => String::new(),
    }
}

impl NoteView {
    pub fn open(path: &Path) -> Self {
        let text = read_note_text(path);
        let page = html::page_from_html(&text);
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let mut v = NoteView {
            path: path.to_path_buf(),
            page,
            cur: Pos::new(1, 0),
            anchor: Pos::new(1, 0),
            pending: None,
            undo: vec![],
            redo: vec![],
            last_edit: (0, None),
            dirty: false,
            version: 0,
            mtime,
            scroll: 0.0,
            want_x: None,
            texts: vec![],
            blocks: vec![],
            content_h: 0.0,
            tab: 0,
            pop: None,
            pop_filter: String::new(),
            pop_scroll: 0.0,
            drag: None,
            reveal: false,
            jump: None,
            blink: 0.0,
            textures: HashMap::new(),
            zoom: 1.0,
        };
        // Una nota nueva: el título, elegido para escribir encima.
        if v.page.title().is_empty() || v.page.title() == tr("Nota nueva") {
            v.anchor = Pos::new(0, 0);
            v.cur = Pos::new(0, v.page.len_at(Pos::new(0, 0)));
        }
        v
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        self.save_to(&self.path.clone())
    }

    pub fn save_to(&mut self, to: &Path) -> std::io::Result<()> {
        crate::fsutil::write_atomic(to, html::page_html(&self.page).as_bytes())?;
        self.path = to.to_path_buf();
        self.dirty = false;
        self.mtime = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        Ok(())
    }

    /// Si otra ventana la cambió (y aquí no hay nada sin guardar), se vuelve a leer.
    pub fn reload_if_changed(&mut self) -> bool {
        let m = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if self.dirty || m.is_none() || m == self.mtime {
            return false;
        }
        let text = read_note_text(&self.path);
        self.page = html::page_from_html(&text);
        self.mtime = m;
        self.cur = self.page.clamp(self.cur);
        self.anchor = self.page.clamp(self.anchor);
        // Otro texto: lo que se había buscado en ella se vuelve a buscar.
        self.version += 1;
        true
    }

    /// Para la barra de estado: palabras y caracteres (de lo elegido, si hay).
    pub fn stats(&self) -> String {
        let text = if self.has_sel() { self.selected_fragment().iter().map(Block::plain).collect::<Vec<_>>().join("\n") } else { self.page.plain() };
        let words = text.split_whitespace().count();
        let chars = text.chars().filter(|c| *c != '\n').count();
        let what = if self.has_sel() { tr("elegidas") } else { tr("en la página") };
        format!("{words} {} · {chars} {} {what}", tr("palabras"), tr("caracteres"))
    }

    pub fn title(&self) -> String {
        let t = self.page.title();
        if t.is_empty() {
            tr("Nota sin título").into_owned()
        } else {
            t
        }
    }

    /// Cada párrafo y cada celda, en su orden, con su texto (para buscar).
    pub fn texts(&self) -> Vec<(Pos, String)> {
        let mut out = Vec::new();
        for (b, block) in self.page.blocks.iter().enumerate() {
            match block {
                Block::Text(p) => out.push((Pos::new(b, 0), p.text())),
                Block::Table(t) => {
                    for (r, row) in t.rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            out.push((Pos { b, cell: Some((r, c)), c: 0 }, cell.text()));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Los títulos de la página (el suyo y los de Título 1, 2 y 3): su bloque,
    /// su texto y su nivel (0 el de la página).
    pub fn headings(&self) -> Vec<(usize, String, usize)> {
        self.page
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(b, block)| {
                let Block::Text(p) = block else { return None };
                let depth = match p.kind {
                    Kind::Title => 0,
                    Kind::H1 => 1,
                    Kind::H2 => 2,
                    Kind::H3 => 3,
                    _ => return None,
                };
                let name = if depth == 0 { self.title() } else { p.text().trim().to_string() };
                (!name.is_empty()).then_some((b, name, depth))
            })
            .collect()
    }

    /// Lo elegido: de dónde a dónde, en orden.
    pub fn selection(&self) -> (Pos, Pos) {
        self.sel()
    }

    /// Lo elegido, como texto (para llevarlo a Buscar).
    pub fn selected_plain(&self) -> String {
        self.selected_fragment().iter().map(Block::plain).collect::<Vec<_>>().join("\n")
    }

    /// Elige de `a` a `b` y lo lleva a la vista: arriba del todo (`top`, al ir
    /// a un título) o, si no se ve, a un tercio de arriba.
    pub fn show(&mut self, a: Pos, b: Pos, top: bool) {
        self.anchor = self.page.clamp(a);
        self.cur = self.page.clamp(b);
        self.pending = None;
        self.want_x = None;
        self.jump = Some(top);
    }

    /// Cambia esos trozos (dónde empiezan, dónde acaban y por qué) dejando a
    /// cada uno el estilo que tenía; se deshace de una vez. Van en su orden.
    pub fn replace_spans(&mut self, spans: &[(Pos, usize, String)]) {
        if spans.is_empty() {
            return;
        }
        self.snapshot(0);
        // De atrás adelante, para que lo de antes no se mueva.
        for (at, end, new) in spans.iter().rev() {
            if let Some(p) = self.page.para_mut(*at) {
                let end = (*end).min(p.len());
                if end <= at.c {
                    continue;
                }
                let st = p.style_at(at.c + 1);
                p.delete(at.c, end);
                p.insert(at.c, new, &st);
            }
        }
        self.cur = self.page.clamp(self.cur);
        self.anchor = self.page.clamp(self.anchor);
        self.changed();
        self.reveal = false;
    }

    fn sel(&self) -> (Pos, Pos) {
        let (a, b) = if self.anchor <= self.cur { (self.anchor, self.cur) } else { (self.cur, self.anchor) };
        // Una selección que empieza o acaba en celdas distintas se queda en la del cursor.
        if a.b == b.b && a.cell != b.cell {
            return (self.cur, self.cur);
        }
        if a.b != b.b && (a.cell.is_some() || b.cell.is_some()) {
            // Se coge la tabla entera.
            let a = if a.cell.is_some() { Pos::new(a.b, 0) } else { a };
            let b = if b.cell.is_some() { Pos::new(b.b, 1) } else { b };
            return (a, b);
        }
        (a, b)
    }

    fn has_sel(&self) -> bool {
        let (a, b) = self.sel();
        a != b
    }

    /// Guarda para deshacer. `kind` junta lo que se escribe seguido.
    fn snapshot(&mut self, kind: u8) {
        let now = Instant::now();
        let join = kind != 0 && self.last_edit.0 == kind && self.last_edit.1.is_some_and(|t| now.duration_since(t).as_millis() < 1200);
        if !join {
            self.undo.push((self.page.blocks.clone(), self.cur));
            if self.undo.len() > 300 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = (kind, Some(now));
    }

    /// Algo de fuera la ha cambiado (la agenda): a guardar y a dibujar de nuevo.
    pub fn touch(&mut self) {
        self.dirty = true;
        self.version += 1;
    }

    fn changed(&mut self) {
        self.dirty = true;
        self.version += 1;
        self.reveal = true;
        self.want_x = None;
    }

    fn set_cur(&mut self, p: Pos, extend: bool) {
        self.cur = self.page.clamp(p);
        if !extend {
            self.anchor = self.cur;
        }
        self.pending = None;
        self.reveal = true;
    }

    /// Lo elegido fuera, y el cursor donde estaba.
    fn delete_sel(&mut self) -> bool {
        let (a, b) = self.sel();
        if a == b {
            return false;
        }
        let at = self.page.delete(a, b);
        self.cur = self.page.clamp(at);
        self.anchor = self.cur;
        true
    }

    fn typing_style(&self) -> Style {
        if let Some(s) = &self.pending {
            return s.clone();
        }
        self.page.para(self.cur).map(|p| p.style_at(self.cur.c)).unwrap_or_default()
    }

    pub fn insert_text(&mut self, s: &str) {
        self.snapshot(1);
        let st = self.typing_style();
        self.delete_sel();
        // Sobre una imagen: un párrafo nuevo detrás (o delante).
        if self.page.para(self.cur).is_none() {
            let at = if self.cur.c == 0 { self.cur.b } else { self.cur.b + 1 };
            self.page.blocks.insert(at, Block::Text(Para::new(Kind::P)));
            self.cur = Pos::new(at, 0);
        }
        let s = s.replace(['\n', '\r'], " ");
        if let Some(p) = self.page.para_mut(self.cur) {
            p.insert(self.cur.c, &s, &st);
            self.cur.c += s.chars().count();
        }
        self.anchor = self.cur;
        self.pending = None;
        self.changed();
        self.autoformat();
    }

    /// Como OneNote: «- » o «* » al principio hace una lista; «1. », una numerada; «[] », una tarea.
    fn autoformat(&mut self) {
        let Some(p) = self.page.para(self.cur) else { return };
        if self.cur.cell.is_some() || p.kind != Kind::P {
            return;
        }
        let text = p.text();
        let kind = match text.as_str() {
            "- " | "* " | "• " => Kind::Bullet,
            "1. " | "1) " => Kind::Number,
            "[] " | "[ ] " => Kind::Todo(false),
            "> " => Kind::Quote,
            _ => return,
        };
        let n = text.chars().count();
        if let Some(p) = self.page.para_mut(self.cur) {
            p.delete(0, n);
            p.kind = kind;
        }
        self.cur.c = 0;
        self.anchor = self.cur;
    }

    fn enter(&mut self) {
        self.snapshot(2);
        self.delete_sel();
        let cur = self.cur;
        match self.page.para(cur) {
            None => {
                let at = if cur.c == 0 { cur.b } else { cur.b + 1 };
                self.page.blocks.insert(at, Block::Text(Para::new(Kind::P)));
                self.cur = Pos::new(if cur.c == 0 { cur.b + 1 } else { at }, if cur.c == 0 { 0 } else { 0 });
                if cur.c == 0 {
                    self.cur = Pos::new(at + 1, 0);
                }
            }
            Some(_) if cur.cell.is_some() => {
                // En una tabla, Intro baja a la fila de abajo (o crea una).
                if let Block::Table(t) = &mut self.page.blocks[cur.b] {
                    let (r, c) = cur.cell.unwrap();
                    if r + 1 >= t.rows.len() {
                        let n = t.cols();
                        t.rows.push((0..n).map(|_| Para::new(Kind::P)).collect());
                    }
                    self.cur = Pos { b: cur.b, cell: Some((r + 1, c)), c: 0 };
                }
            }
            Some(p) => {
                // Intro en una línea de lista vacía: se sale de la lista.
                if p.is_empty() && (p.kind.is_list() || p.kind == Kind::Quote || p.kind == Kind::Code) {
                    if let Some(p) = self.page.para_mut(cur) {
                        if p.indent > 0 && p.kind.is_list() {
                            p.indent -= 1;
                        } else {
                            p.kind = Kind::P;
                        }
                    }
                } else if let Some(p) = self.page.para_mut(cur) {
                    let tail = p.split_off(cur.c);
                    self.page.blocks.insert(cur.b + 1, Block::Text(tail));
                    self.cur = Pos::new(cur.b + 1, 0);
                }
            }
        }
        self.page.fix();
        self.cur = self.page.clamp(self.cur);
        self.anchor = self.cur;
        self.changed();
    }

    fn backspace(&mut self, word: bool) {
        self.snapshot(3);
        if self.delete_sel() {
            self.changed();
            return;
        }
        let cur = self.cur;
        match self.page.para(cur) {
            None => {
                // Detrás de una imagen o una línea: se borra.
                if cur.c == 1 {
                    self.page.blocks.remove(cur.b);
                    self.page.fix();
                    self.cur = self.page.clamp(Pos::new(cur.b, 0));
                    if let Some(p) = self.page.para(self.cur) {
                        let _ = p;
                    }
                } else if cur.b > 0 {
                    self.cur = self.end_of(cur.b - 1);
                }
            }
            Some(p) if cur.c > 0 => {
                let from = if word { p.word_jump(cur.c, false) } else { cur.c - 1 };
                if let Some(p) = self.page.para_mut(cur) {
                    p.delete(from, cur.c);
                }
                self.cur.c = from;
            }
            Some(_) if cur.cell.is_some() => {}
            Some(p) => {
                let (kind, indent) = (p.kind, p.indent);
                if kind != Kind::P && kind != Kind::Title && (kind.is_list() || kind == Kind::Quote || kind == Kind::Code) {
                    if let Some(p) = self.page.para_mut(cur) {
                        p.kind = Kind::P;
                    }
                } else if indent > 0 {
                    if let Some(p) = self.page.para_mut(cur) {
                        p.indent -= 1;
                    }
                } else if cur.b > 0 {
                    match &self.page.blocks[cur.b - 1] {
                        Block::Text(_) => {
                            if let Block::Text(this) = self.page.blocks.remove(cur.b) {
                                if let Block::Text(prev) = &mut self.page.blocks[cur.b - 1] {
                                    let n = prev.len();
                                    if prev.is_empty() && prev.kind != Kind::Title {
                                        prev.kind = this.kind;
                                    }
                                    prev.append(this);
                                    self.cur = Pos::new(cur.b - 1, n);
                                }
                            }
                        }
                        Block::Image(_) | Block::Rule => {
                            self.page.blocks.remove(cur.b - 1);
                            self.cur = Pos::new(cur.b - 1, 0);
                        }
                        Block::Table(_) => self.cur = self.end_of(cur.b - 1),
                    }
                }
            }
        }
        self.page.fix();
        self.cur = self.page.clamp(self.cur);
        self.anchor = self.cur;
        self.changed();
    }

    fn delete_fwd(&mut self, word: bool) {
        self.snapshot(4);
        if self.delete_sel() {
            self.changed();
            return;
        }
        let cur = self.cur;
        match self.page.para(cur) {
            None => {
                if cur.c == 0 {
                    self.page.blocks.remove(cur.b);
                    self.page.fix();
                    self.cur = self.page.clamp(Pos::new(cur.b, 0));
                }
            }
            Some(p) if cur.c < p.len() => {
                let to = if word { p.word_jump(cur.c, true) } else { cur.c + 1 };
                if let Some(p) = self.page.para_mut(cur) {
                    p.delete(cur.c, to);
                }
            }
            Some(_) if cur.cell.is_some() => {}
            Some(_) => {
                if cur.b + 1 < self.page.blocks.len() {
                    match &self.page.blocks[cur.b + 1] {
                        Block::Text(_) => {
                            if let Block::Text(next) = self.page.blocks.remove(cur.b + 1) {
                                if let Block::Text(this) = &mut self.page.blocks[cur.b] {
                                    this.append(next);
                                }
                            }
                        }
                        Block::Image(_) | Block::Rule => {
                            self.page.blocks.remove(cur.b + 1);
                        }
                        Block::Table(_) => {}
                    }
                }
            }
        }
        self.page.fix();
        self.cur = self.page.clamp(self.cur);
        self.anchor = self.cur;
        self.changed();
    }

    fn end_of(&self, b: usize) -> Pos {
        match &self.page.blocks[b] {
            Block::Text(p) => Pos::new(b, p.len()),
            Block::Table(t) => {
                let r = t.rows.len() - 1;
                let c = t.rows[r].len() - 1;
                Pos { b, cell: Some((r, c)), c: t.rows[r][c].len() }
            }
            _ => Pos::new(b, 1),
        }
    }

    fn start_of(&self, b: usize) -> Pos {
        match &self.page.blocks[b] {
            Block::Table(_) => Pos { b, cell: Some((0, 0)), c: 0 },
            _ => Pos::new(b, 0),
        }
    }

    /// Aplica un estilo a lo elegido (o al próximo texto, si no hay nada elegido).
    fn restyle(&mut self, f: &dyn Fn(&mut Style)) {
        let (a, b) = self.sel();
        if a == b {
            // Sin nada elegido, la palabra en la que está el cursor (como en OneNote)... o lo próximo.
            let mut st = self.typing_style();
            f(&mut st);
            self.pending = Some(st);
            return;
        }
        self.snapshot(0);
        self.for_each_para(a, b, &mut |p, s, e| p.restyle(s, e, f));
        self.changed();
    }

    /// Recorre los trozos de párrafo elegidos.
    fn for_each_para(&mut self, a: Pos, b: Pos, f: &mut dyn FnMut(&mut Para, usize, usize)) {
        if a.b == b.b && a.cell == b.cell {
            if let Some(p) = self.page.para_mut(a) {
                f(p, a.c, b.c);
            }
            return;
        }
        for i in a.b..=b.b.min(self.page.blocks.len() - 1) {
            match &mut self.page.blocks[i] {
                Block::Text(p) => {
                    let s = if i == a.b { a.c } else { 0 };
                    let e = if i == b.b { b.c } else { p.len() };
                    f(p, s, e);
                }
                Block::Table(t) => {
                    for r in &mut t.rows {
                        for c in r {
                            let n = c.len();
                            f(c, 0, n);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Los párrafos tocados por la selección (para tipo, sangría y alineación).
    fn for_each_block_para(&mut self, f: &mut dyn FnMut(&mut Para)) {
        let (a, b) = self.sel();
        if a.cell.is_some() && a.b == b.b {
            if let Some(p) = self.page.para_mut(a) {
                f(p);
            }
            return;
        }
        for i in a.b..=b.b.min(self.page.blocks.len() - 1) {
            if let Block::Text(p) = &mut self.page.blocks[i] {
                if p.kind != Kind::Title || i != 0 {
                    f(p);
                } else {
                    // El título solo cambia de alineación.
                    let mut q = p.clone();
                    f(&mut q);
                    p.align = q.align;
                }
            }
        }
    }

    fn sel_all(&self, f: &dyn Fn(&Style) -> bool) -> bool {
        let (a, b) = self.sel();
        if a == b {
            return f(&self.typing_style());
        }
        let mut all = true;
        if a.b == b.b && a.cell == b.cell {
            return self.page.para(a).is_some_and(|p| p.all(a.c, b.c, f));
        }
        for i in a.b..=b.b.min(self.page.blocks.len() - 1) {
            if let Block::Text(p) = &self.page.blocks[i] {
                let s = if i == a.b { a.c } else { 0 };
                let e = if i == b.b { b.c } else { p.len() };
                if e > s {
                    all &= p.all(s, e, f);
                }
            }
        }
        all
    }

    pub fn selected_fragment(&self) -> Vec<Block> {
        let (a, b) = self.sel();
        if a == b {
            return vec![];
        }
        self.page.fragment(a, b)
    }

    pub fn insert_fragment(&mut self, frag: Vec<Block>) {
        if frag.is_empty() {
            return;
        }
        self.snapshot(0);
        self.delete_sel();
        // Una tabla dentro de una celda no cabe: va detrás de la tabla.
        let at = if self.cur.cell.is_some() && frag.iter().any(|b| !matches!(b, Block::Text(_))) { Pos::new(self.cur.b, 1) } else { self.cur };
        let at = if self.page.para(at).is_none() && at.cell.is_some() { Pos::new(at.b + 1, 0) } else { at };
        if at.b >= self.page.blocks.len() {
            self.page.blocks.push(Block::Text(Para::new(Kind::P)));
        }
        let at = if matches!(self.page.blocks[at.b], Block::Table(_)) && at.cell.is_none() {
            self.page.blocks.insert(at.b + 1, Block::Text(Para::new(Kind::P)));
            Pos::new(at.b + 1, 0)
        } else {
            at
        };
        let end = self.page.insert_blocks(at, frag);
        self.cur = self.page.clamp(end);
        self.anchor = self.cur;
        self.changed();
    }

    pub fn insert_image(&mut self, src: String) {
        self.insert_fragment(vec![Block::Image(Image { src, w: 0.0 }), Block::Text(Para::new(Kind::P))]);
    }

    fn table_op(&mut self, cmd: &Cmd) {
        let cur = self.cur;
        let Some((r, c)) = cur.cell else { return };
        self.snapshot(0);
        let mut drop = false;
        if let Block::Table(t) = &mut self.page.blocks[cur.b] {
            let n = t.cols();
            let new_row = || (0..n).map(|_| Para::new(Kind::P)).collect::<Vec<_>>();
            match cmd {
                Cmd::RowAbove => {
                    t.rows.insert(r, new_row());
                    self.cur = Pos { cell: Some((r, c)), c: 0, ..cur };
                }
                Cmd::RowBelow => {
                    t.rows.insert(r + 1, new_row());
                    self.cur = Pos { cell: Some((r + 1, c)), c: 0, ..cur };
                }
                Cmd::ColLeft => {
                    for row in &mut t.rows {
                        row.insert(c.min(row.len()), Para::new(Kind::P));
                    }
                    self.cur = Pos { cell: Some((r, c)), c: 0, ..cur };
                }
                Cmd::ColRight => {
                    for row in &mut t.rows {
                        row.insert((c + 1).min(row.len()), Para::new(Kind::P));
                    }
                    self.cur = Pos { cell: Some((r, c + 1)), c: 0, ..cur };
                }
                Cmd::DelRow => {
                    t.rows.remove(r);
                    drop = t.rows.is_empty();
                }
                Cmd::DelCol => {
                    for row in &mut t.rows {
                        if c < row.len() {
                            row.remove(c);
                        }
                    }
                    drop = t.cols() == 0 || t.rows.iter().all(Vec::is_empty);
                }
                Cmd::DelTable => drop = true,
                _ => {}
            }
        }
        if drop {
            self.page.blocks.remove(cur.b);
            self.page.fix();
            self.cur = self.page.clamp(Pos::new(cur.b, 0));
        } else {
            self.cur = self.page.clamp(self.cur);
        }
        self.anchor = self.cur;
        self.changed();
    }

    fn indent(&mut self, d: i8) {
        self.snapshot(0);
        self.for_each_block_para(&mut |p| p.indent = (p.indent as i8 + d).clamp(0, 12) as u8);
        self.changed();
    }

    /// Sigue con Tab y Shift+Tab: en una tabla, de celda en celda; si no, sangría.
    fn tab_key(&mut self, back: bool) {
        if let Some((r, c)) = self.cur.cell {
            let b = self.cur.b;
            if let Block::Table(t) = &mut self.page.blocks[b] {
                let n = t.cols();
                let (nr, nc) = if back {
                    if c > 0 {
                        (r, c - 1)
                    } else if r > 0 {
                        (r - 1, n - 1)
                    } else {
                        (0, 0)
                    }
                } else if c + 1 < n {
                    (r, c + 1)
                } else if r + 1 < t.rows.len() {
                    (r + 1, 0)
                } else {
                    // En la última celda, Tab añade una fila (como en OneNote).
                    t.rows.push((0..n).map(|_| Para::new(Kind::P)).collect());
                    self.dirty = true;
                    (r + 1, 0)
                };
                let len = t.rows[nr][nc].len();
                self.cur = Pos { b, cell: Some((nr, nc)), c: len };
                self.anchor = Pos { c: 0, ..self.cur };
                self.reveal = true;
            }
            return;
        }
        self.indent(if back { -1 } else { 1 });
    }

    pub fn apply(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Bold => {
                let on = !self.sel_all(&|s| s.b);
                self.restyle(&move |s| s.b = on);
            }
            Cmd::Italic => {
                let on = !self.sel_all(&|s| s.i);
                self.restyle(&move |s| s.i = on);
            }
            Cmd::Underline => {
                let on = !self.sel_all(&|s| s.u);
                self.restyle(&move |s| s.u = on);
            }
            Cmd::Strike => {
                let on = !self.sel_all(&|s| s.s);
                self.restyle(&move |s| s.s = on);
            }
            Cmd::Code => {
                let on = !self.sel_all(&|s| s.code);
                self.restyle(&move |s| s.code = on);
            }
            Cmd::Font(f) => self.restyle(&move |s| s.font = f.clone()),
            Cmd::Size(n) => self.restyle(&move |s| s.size = n),
            Cmd::Color(c) => self.restyle(&move |s| s.color = c),
            Cmd::Mark(c) => self.restyle(&move |s| s.mark = c),
            Cmd::ClearFormat => {
                self.restyle(&|s| {
                    let link = std::mem::take(&mut s.link);
                    *s = Style { link, ..Default::default() };
                });
                self.snapshot(0);
                self.for_each_block_para(&mut |p| {
                    if p.kind != Kind::Title {
                        p.kind = Kind::P;
                    }
                    p.indent = 0;
                    p.align = Align::Left;
                });
                self.changed();
            }
            Cmd::Kind(k) => {
                self.snapshot(0);
                let (a, _) = self.sel();
                let same = self.page.para(a).is_some_and(|p| std::mem::discriminant(&p.kind) == std::mem::discriminant(&k));
                let k = if same && k != Kind::P { Kind::P } else { k };
                self.for_each_block_para(&mut |p| p.kind = k);
                self.changed();
            }
            Cmd::Indent(d) => self.indent(d),
            Cmd::Align(al) => {
                self.snapshot(0);
                self.for_each_block_para(&mut |p| p.align = al);
                self.changed();
            }
            Cmd::Table(r, c) => {
                self.insert_fragment(vec![Block::Table(Table::new(r, c)), Block::Text(Para::new(Kind::P))]);
                // El cursor, en la primera celda.
                if let Some(i) = (0..self.page.blocks.len()).rev().take_while(|i| *i + 2 >= self.cur.b).find(|i| matches!(self.page.blocks[*i], Block::Table(_))) {
                    self.cur = Pos { b: i, cell: Some((0, 0)), c: 0 };
                    self.anchor = self.cur;
                }
            }
            Cmd::Date | Cmd::Time => {
                let fmt = if matches!(cmd, Cmd::Date) { "%d/%m/%Y" } else { "%H:%M" };
                let s = crate::sys::date(fmt, None);
                self.insert_text(&s);
            }
            Cmd::Rule => self.insert_fragment(vec![Block::Rule, Block::Text(Para::new(Kind::P))]),
            Cmd::SetLink(url) => {
                let url = url.trim().to_string();
                if url.is_empty() {
                    return;
                }
                if self.has_sel() {
                    self.restyle(&move |s| s.link = url.clone());
                } else {
                    // Sin nada elegido: la dirección, como enlace.
                    let st = Style { link: url.clone(), ..self.typing_style() };
                    self.snapshot(0);
                    if let Some(p) = self.page.para_mut(self.cur) {
                        p.insert(self.cur.c, &url, &st);
                        self.cur.c += url.chars().count();
                        self.anchor = self.cur;
                    }
                    self.changed();
                }
            }
            Cmd::Unlink => {
                if !self.has_sel() {
                    if let Some((a, b)) = self.page.para(self.cur).and_then(|p| p.link_span(self.cur.c)) {
                        self.anchor = Pos { c: a, ..self.cur };
                        self.cur.c = b;
                    }
                }
                self.restyle(&|s| s.link.clear());
            }
            Cmd::RowAbove | Cmd::RowBelow | Cmd::ColLeft | Cmd::ColRight | Cmd::DelRow | Cmd::DelCol | Cmd::DelTable => self.table_op(&cmd),
            Cmd::SelectAll => {
                if let Some(p) = self.page.para(self.cur).filter(|_| self.cur.cell.is_some()) {
                    // En una celda: primero la celda.
                    let n = p.len();
                    if !(self.anchor.c == 0 && self.cur.c == n && self.anchor.cell == self.cur.cell) {
                        self.anchor = Pos { c: 0, ..self.cur };
                        self.cur.c = n;
                        return;
                    }
                }
                self.anchor = Pos::new(1.min(self.page.blocks.len() - 1), 0);
                self.cur = self.end_of(self.page.blocks.len() - 1);
            }
            Cmd::Undo => {
                if let Some((blocks, at)) = self.undo.pop() {
                    self.redo.push((std::mem::replace(&mut self.page.blocks, blocks), self.cur));
                    self.page.fix();
                    self.cur = self.page.clamp(at);
                    self.anchor = self.cur;
                    self.last_edit = (0, None);
                    self.changed();
                }
            }
            Cmd::Redo => {
                if let Some((blocks, at)) = self.redo.pop() {
                    self.undo.push((std::mem::replace(&mut self.page.blocks, blocks), self.cur));
                    self.page.fix();
                    self.cur = self.page.clamp(at);
                    self.anchor = self.cur;
                    self.last_edit = (0, None);
                    self.changed();
                }
            }
            Cmd::ImageNatural => {
                if let Some(Block::Image(i)) = self.page.blocks.get_mut(self.cur.b) {
                    i.w = 0.0;
                    self.dirty = true;
                    self.version += 1;
                }
            }
            Cmd::DelImage => {
                if matches!(self.page.blocks.get(self.cur.b), Some(Block::Image(_)) | Some(Block::Rule)) {
                    self.snapshot(0);
                    self.page.blocks.remove(self.cur.b);
                    self.page.fix();
                    self.cur = self.page.clamp(Pos::new(self.cur.b, 0));
                    self.anchor = self.cur;
                    self.changed();
                }
            }
            // Las que necesitan a la aplicación las hace App::note_cmd.
            _ => {}
        }
    }

    fn texture(&mut self, ctx: &egui::Context, src: &str) -> Option<(egui::TextureId, [usize; 2])> {
        if !self.textures.contains_key(src) {
            let base = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
            let p = crate::sys::path_of_url(src).unwrap_or_else(|| base.join(src));
            let loaded = image::open(&p).ok().map(|img| {
                let img = img.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                (ctx.load_texture(format!("note-img:{}", p.display()), ci, egui::TextureOptions::LINEAR), size)
            });
            self.textures.insert(src.to_string(), loaded);
        }
        self.textures.get(src).and_then(|t| t.as_ref().map(|(h, s)| (h.id(), *s)))
    }

    /// Coloca la página: los textos y los bloques, en coordenadas de pantalla.
    fn layout(&mut self, ui: &Ui, area: Rect, t: &Theme, fc: &mut FontCtx) {
        let p = ui.painter();
        // Con zoom, todo lo de la página crece (o mengua) a la vez, el ancho también.
        let z = self.zoom;
        let width = (area.width() - 80.0).clamp(200.0, 980.0 * z);
        let x0 = area.left() + 40.0;
        let mut y = area.top() + 24.0 - self.scroll;
        self.texts.clear();
        self.blocks.clear();
        let mut number = vec![0usize; 16];
        let ctx = ui.ctx().clone();
        let srcs: Vec<(usize, String, f32)> = self.page.blocks.iter().enumerate().filter_map(|(i, b)| if let Block::Image(im) = b { Some((i, im.src.clone(), im.w)) } else { None }).collect();
        let mut img_sizes = HashMap::new();
        for (i, src, _) in &srcs {
            img_sizes.insert(*i, self.texture(&ctx, src));
        }
        for (bi, b) in self.page.blocks.iter().enumerate() {
            let top = y;
            match b {
                Block::Text(para) => {
                    let ind = para.indent as f32 * INDENT * z;
                    let marker = z * if para.kind.is_list() { 24.0 } else if para.kind == Kind::Quote { 14.0 } else { 0.0 };
                    if para.kind == Kind::Number {
                        let k = (para.indent as usize).min(15);
                        number[k] += 1;
                        for n in number.iter_mut().skip(k + 1) {
                            *n = 0;
                        }
                    } else if !para.kind.is_list() {
                        number.iter_mut().for_each(|n| *n = 0);
                    }
                    let (before, after) = match para.kind {
                        Kind::Title => (0.0, 4.0),
                        Kind::H1 => (12.0, 4.0),
                        Kind::H2 => (10.0, 3.0),
                        Kind::H3 => (8.0, 2.0),
                        Kind::Code => (0.0, 0.0),
                        k if k.is_list() => (0.0, 3.0),
                        _ => (0.0, 6.0),
                    };
                    let (before, after) = (before * z, after * z);
                    y += before;
                    let left = x0 + ind + marker;
                    let w = (width - ind - marker).max(60.0);
                    let job = para_job(para, t, w, z, fc);
                    let galley = p.layout_job(job);
                    let ox = match para.align {
                        Align::Left => left,
                        Align::Center => left + w / 2.0,
                        Align::Right => left + w,
                    };
                    let origin = pos2(ox, y);
                    let check = if let Kind::Todo(_) = para.kind {
                        let row_h = galley.rows.first().map(|r| r.height()).unwrap_or(16.0 * z);
                        Some(Rect::from_center_size(pos2(x0 + ind + 9.0 * z, y + row_h * 0.5), vec2(14.0 * z, 14.0 * z)))
                    } else {
                        None
                    };
                    let h = galley.rect.height().max(galley.rows.first().map(|r| r.height()).unwrap_or(16.0 * z));
                    self.texts.push(TextLay { b: bi, cell: None, origin, galley, check });
                    y += h;
                    if para.kind == Kind::Title {
                        y += (6.0 + 18.0) * z; // la raya y la fecha
                    }
                    y += after;
                    self.blocks.push(BlockLay { rect: Rect::from_min_max(pos2(x0, top), pos2(x0 + width, y)), grip: None });
                    // Para el número de la lista.
                    if para.kind == Kind::Number {
                        let _ = number[(para.indent as usize).min(15)];
                    }
                }
                Block::Table(tb) => {
                    number.iter_mut().for_each(|n| *n = 0);
                    y += 6.0 * z;
                    let n = tb.cols().max(1);
                    let cw = (width / n as f32).max(70.0 * z);
                    for (ri, row) in tb.rows.iter().enumerate() {
                        let mut row_h: f32 = 0.0;
                        let start = self.texts.len();
                        for (ci, cell) in row.iter().enumerate() {
                            let job = para_job(cell, t, cw - 16.0 * z, z, fc);
                            let galley = p.layout_job(job);
                            let left = x0 + ci as f32 * cw + 8.0 * z;
                            let w = cw - 16.0 * z;
                            let ox = match cell.align {
                                Align::Left => left,
                                Align::Center => left + w / 2.0,
                                Align::Right => left + w,
                            };
                            row_h = row_h.max(galley.rect.height().max(galley.rows.first().map(|r| r.height()).unwrap_or(16.0 * z)));
                            self.texts.push(TextLay { b: bi, cell: Some((ri, ci)), origin: pos2(ox, y + 6.0 * z), galley, check: None });
                        }
                        let _ = start;
                        y += row_h + 12.0 * z;
                    }
                    y += 8.0 * z;
                    self.blocks.push(BlockLay { rect: Rect::from_min_max(pos2(x0, top), pos2(x0 + cw * n as f32, y)), grip: None });
                }
                Block::Image(im) => {
                    number.iter_mut().for_each(|n| *n = 0);
                    y += 4.0 * z;
                    let nat = img_sizes.get(&bi).copied().flatten().map(|(_, s)| s).unwrap_or([320, 60]);
                    // Su ancho en la nota (`im.w`) es sin zoom.
                    let w = (if im.w > 0.0 { im.w } else { nat[0] as f32 } * z).clamp(24.0, width);
                    let h = w * nat[1] as f32 / nat[0].max(1) as f32;
                    let r = Rect::from_min_size(pos2(x0, y), vec2(w, h));
                    y += h + 8.0 * z;
                    self.blocks.push(BlockLay { rect: r, grip: Some(Rect::from_center_size(r.right_bottom(), vec2(12.0, 12.0))) });
                }
                Block::Rule => {
                    y += 8.0 * z;
                    let r = Rect::from_min_size(pos2(x0, y), vec2(width, 12.0 * z));
                    y += 20.0 * z;
                    self.blocks.push(BlockLay { rect: r, grip: None });
                }
            }
        }
        self.content_h = y + self.scroll - area.top() + 80.0;
    }

    fn text_of(&self, b: usize, cell: Option<(usize, usize)>) -> Option<&TextLay> {
        self.texts.iter().find(|t| t.b == b && t.cell == cell)
    }

    /// Dónde cae un punto de la pantalla.
    fn hit(&self, pos: Pos2) -> Pos {
        // Primero, un texto que lo contenga (o el más cercano por arriba).
        let mut best: Option<(f32, Pos)> = None;
        for (bi, bl) in self.blocks.iter().enumerate() {
            let inside_y = pos.y >= bl.rect.top() && pos.y < bl.rect.bottom() || bi + 1 == self.blocks.len() && pos.y >= bl.rect.top();
            if !inside_y && !(bi == 0 && pos.y < bl.rect.top()) {
                continue;
            }
            match &self.page.blocks[bi] {
                Block::Text(_) => {
                    if let Some(tl) = self.text_of(bi, None) {
                        let c = tl.galley.cursor_from_pos(pos - tl.origin).index.0;
                        return Pos::new(bi, c);
                    }
                }
                Block::Table(_) => {
                    for tl in self.texts.iter().filter(|t| t.b == bi) {
                        let cell = Rect::from_min_max(pos2(tl.origin.x - 8.0 * self.zoom, tl.origin.y - 6.0 * self.zoom), pos2(tl.origin.x + tl.galley.rect.width().max(40.0) + 400.0, tl.origin.y + 400.0));
                        let d = (pos.y - tl.origin.y).max(0.0);
                        if pos.y >= cell.top() && pos.x >= cell.left() {
                            let score = d + (pos.x - tl.origin.x).max(0.0) * 0.001;
                            if best.is_none_or(|(s, _)| score <= s) {
                                let c = tl.galley.cursor_from_pos(pos - tl.origin).index.0;
                                best = Some((score, Pos { b: bi, cell: tl.cell, c }));
                            }
                        }
                    }
                    if let Some((_, p)) = best {
                        return p;
                    }
                    return Pos { b: bi, cell: Some((0, 0)), c: 0 };
                }
                _ => return Pos::new(bi, if pos.x < bl.rect.center().x { 0 } else { 1 }),
            }
        }
        // Por debajo de todo: al final.
        self.end_of(self.page.blocks.len() - 1)
    }

    fn caret_rect(&self, p: Pos) -> Option<Rect> {
        if let Some(tl) = self.text_of(p.b, p.cell) {
            let r = tl.galley.pos_from_cursor(cc(&tl.galley, p.c, true));
            return Some(r.translate(tl.origin.to_vec2()));
        }
        let bl = self.blocks.get(p.b)?;
        let x = if p.c == 0 { bl.rect.left() - 3.0 } else { bl.rect.right() + 3.0 };
        Some(Rect::from_min_max(pos2(x, bl.rect.top()), pos2(x, bl.rect.bottom())))
    }

    /// ↑ y ↓: por las filas del texto, y a los bloques de al lado.
    fn vertical(&self, p: Pos, down: bool, x: f32) -> Pos {
        if let Some(tl) = self.text_of(p.b, p.cell) {
            let g = &tl.galley;
            let c = cc(g, p.c, true);
            let lay_row = {
                let mut idx = 0;
                let mut row = 0;
                for (i, r) in g.rows.iter().enumerate() {
                    let n = r.char_count_including_newline().0;
                    if p.c < idx + n || i + 1 == g.rows.len() {
                        row = i;
                        break;
                    }
                    idx += n;
                }
                row
            };
            let rel_x = x - tl.origin.x;
            if down && lay_row + 1 < g.rows.len() {
                let (n, _) = g.cursor_down_one_row(&c, Some(rel_x));
                return Pos { c: n.index.0, ..p };
            }
            if !down && lay_row > 0 {
                let (n, _) = g.cursor_up_one_row(&c, Some(rel_x));
                return Pos { c: n.index.0, ..p };
            }
        }
        // Al bloque (o a la fila de la tabla) de al lado.
        if let (Some((r, c)), Block::Table(t)) = (p.cell, &self.page.blocks[p.b]) {
            let nr = if down { r + 1 } else { r.wrapping_sub(1) };
            if nr < t.rows.len() {
                let target = Pos { b: p.b, cell: Some((nr, c.min(t.rows[nr].len() - 1))), c: 0 };
                if let Some(tl) = self.text_of(target.b, target.cell) {
                    let y = if down { 2.0 } else { tl.galley.rect.height() - 2.0 };
                    return Pos { c: tl.galley.cursor_from_pos(vec2(x - tl.origin.x, y)).index.0, ..target };
                }
                return target;
            }
        }
        let nb = if down { p.b + 1 } else { p.b.wrapping_sub(1) };
        if nb >= self.page.blocks.len() {
            return if down { self.end_of(p.b) } else { self.start_of(p.b) };
        }
        match &self.page.blocks[nb] {
            Block::Text(_) => {
                if let Some(tl) = self.text_of(nb, None) {
                    let y = if down { 2.0 } else { tl.galley.rect.height() - 2.0 };
                    return Pos::new(nb, tl.galley.cursor_from_pos(vec2(x - tl.origin.x, y)).index.0);
                }
                Pos::new(nb, 0)
            }
            Block::Table(t) => {
                let r = if down { 0 } else { t.rows.len() - 1 };
                // La columna más cercana a x.
                let mut best = (f32::MAX, 0);
                for tl in self.texts.iter().filter(|tl| tl.b == nb && tl.cell.is_some_and(|c| c.0 == r)) {
                    let d = (tl.origin.x - x).abs();
                    if d < best.0 {
                        best = (d, tl.cell.unwrap().1);
                    }
                }
                Pos { b: nb, cell: Some((r, best.1)), c: 0 }
            }
            _ => Pos::new(nb, if down { 0 } else { 1 }),
        }
    }

    fn horizontal(&self, p: Pos, right: bool, word: bool) -> Pos {
        let len = self.page.len_at(p);
        if let Some(para) = self.page.para(p) {
            if right && p.c < len {
                return Pos { c: if word { para.word_jump(p.c, true) } else { p.c + 1 }, ..p };
            }
            if !right && p.c > 0 {
                return Pos { c: if word { para.word_jump(p.c, false) } else { p.c - 1 }, ..p };
            }
        } else if right && p.c == 0 {
            return Pos { c: 1, ..p };
        } else if !right && p.c == 1 {
            return Pos { c: 0, ..p };
        }
        // En una tabla, a la celda de al lado.
        if let (Some((r, c)), Block::Table(t)) = (p.cell, &self.page.blocks[p.b]) {
            let n = t.cols();
            let idx = r * n + c;
            let ni = if right { idx + 1 } else { idx.wrapping_sub(1) };
            if ni < t.rows.len() * n {
                let (nr, nc) = (ni / n, ni % n);
                let l = t.rows[nr][nc].len();
                return Pos { b: p.b, cell: Some((nr, nc)), c: if right { 0 } else { l } };
            }
        }
        let nb = if right { p.b + 1 } else { p.b.wrapping_sub(1) };
        if nb >= self.page.blocks.len() {
            return p;
        }
        if right {
            self.start_of(nb)
        } else {
            self.end_of(nb)
        }
    }

    fn reveal_caret(&mut self, area: Rect) {
        if !self.reveal {
            return;
        }
        self.reveal = false;
        if let Some(r) = self.caret_rect(self.cur) {
            if r.top() < area.top() + 10.0 {
                self.scroll -= area.top() + 10.0 - r.top();
            } else if r.bottom() > area.bottom() - 20.0 {
                self.scroll += r.bottom() - (area.bottom() - 20.0);
            }
            self.scroll = self.scroll.clamp(0.0, (self.content_h - area.height()).max(0.0));
        }
    }

    /// El zoom con el que se ve la página (1: el normal).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// El sitio de la altura `y` de la pantalla en la página tal y como se
    /// colocó la última vez: el bloque de esa altura (o el siguiente).
    fn spot(&self, y: f32) -> Option<Spot> {
        let b = self.blocks.iter().position(|bl| y < bl.rect.bottom()).or(self.blocks.len().checked_sub(1))?;
        let r = self.blocks[b].rect;
        let t = if r.height() > 0.0 { ((y - r.top()) / r.height()).clamp(0.0, 1.0) } else { 0.0 };
        Some(Spot { b, t })
    }

    /// Pasa a otro zoom sin perder el sitio: lo que estaba a la altura `y`
    /// de la pantalla sigue ahí.
    fn rezoom(&mut self, ui: &Ui, area: Rect, t: &Theme, fc: &mut FontCtx, zoom: f32, y: f32) {
        let spot = self.spot(y);
        self.zoom = zoom;
        self.layout(ui, area, t, fc);
        if let Some(r) = spot.and_then(|s| self.blocks.get(s.b).map(|bl| (bl.rect, s.t))) {
            let now = r.0.top() + r.1 * r.0.height();
            self.scroll = (self.scroll + now - y).clamp(0.0, (self.content_h - area.height()).max(0.0));
        }
    }
}

// --- La cinta ---

fn ribbon_btn(ui: &mut Ui, r: Rect, id: Id, lk: &Look, on: bool, tip: &str, draw: impl FnOnce(&egui::Painter, Rect, Color32)) -> bool {
    let t = &lk.t;
    let resp = ui.interact(r, id, Sense::CLICK);
    if on {
        ui.painter().rect_filled(r, 5.0, alpha(t.accent, 0.22));
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 5.0, t.raised);
    }
    let c = if on { t.accent } else if resp.hovered() { t.fg } else { mix(t.fg, t.muted, 0.25) };
    draw(ui.painter(), r, c);
    let clicked = resp.clicked();
    resp.on_hover_text(tr(tip));
    clicked
}

fn glyph(p: &egui::Painter, r: Rect, c: Color32, text: &str, font: FontId) {
    p.text(r.center(), Align2::CENTER_CENTER, text, font, c);
}

/// Los iconos de la cinta, a trazos.
fn draw_lines(p: &egui::Painter, r: Rect, c: Color32, what: &str) {
    let s = Stroke::new(1.4, c);
    let cx = r.center().x;
    let cy = r.center().y;
    let u = (r.height() * 0.13).round().max(3.0);
    match what {
        "bullets" | "numbers" | "todo" => {
            for k in -1..=1 {
                let y = cy + k as f32 * u * 1.6;
                match what {
                    "bullets" => {
                        p.circle_filled(pos2(cx - u * 2.0, y), 1.7, c);
                    }
                    "numbers" => {
                        p.text(pos2(cx - u * 2.0, y), Align2::CENTER_CENTER, (k + 2).to_string(), FontId::proportional(u * 1.7), c);
                    }
                    _ => {
                        p.rect_stroke(Rect::from_center_size(pos2(cx - u * 2.0, y), vec2(u * 1.3, u * 1.3)), 1.0, Stroke::new(1.1, c), StrokeKind::Inside);
                    }
                }
                p.line_segment([pos2(cx - u * 0.8, y), pos2(cx + u * 2.6, y)], s);
            }
        }
        "indent" | "outdent" => {
            for k in -2..=2 {
                let y = cy + k as f32 * u;
                let x = if k == -2 || k == 2 { cx - u * 2.6 } else { cx - u * 0.6 };
                p.line_segment([pos2(x, y), pos2(cx + u * 2.6, y)], s);
            }
            let (a, b) = if what == "indent" { (cx - u * 2.6, cx - u * 1.4) } else { (cx - u * 1.4, cx - u * 2.6) };
            p.add(egui::Shape::convex_polygon(vec![pos2(a, cy - u * 0.8), pos2(b, cy), pos2(a, cy + u * 0.8)], c, Stroke::NONE));
        }
        "left" | "center" | "right" => {
            for k in -2..=2 {
                let y = cy + k as f32 * u;
                let w = if k % 2 == 0 { u * 5.2 } else { u * 3.4 };
                let x = match what {
                    "left" => cx - u * 2.6,
                    "center" => cx - w / 2.0,
                    _ => cx + u * 2.6 - w,
                };
                p.line_segment([pos2(x, y), pos2(x + w, y)], s);
            }
        }
        "table" => {
            let b = Rect::from_center_size(r.center(), vec2(u * 5.4, u * 4.2));
            p.rect_stroke(b, 1.5, s, StrokeKind::Inside);
            p.line_segment([pos2(b.left(), b.top() + b.height() / 3.0), pos2(b.right(), b.top() + b.height() / 3.0)], s);
            p.line_segment([pos2(b.left(), b.top() + b.height() * 2.0 / 3.0), pos2(b.right(), b.top() + b.height() * 2.0 / 3.0)], s);
            p.line_segment([pos2(b.center().x, b.top()), pos2(b.center().x, b.bottom())], s);
        }
        "image" => {
            let b = Rect::from_center_size(r.center(), vec2(u * 5.4, u * 4.2));
            p.rect_stroke(b, 1.5, s, StrokeKind::Inside);
            p.line(vec![pos2(b.left() + 2.0, b.bottom() - 2.0), pos2(b.left() + b.width() * 0.4, b.center().y), pos2(b.left() + b.width() * 0.6, b.bottom() - b.height() * 0.3), pos2(b.right() - 2.0, b.top() + b.height() * 0.4)], s);
            p.circle_filled(pos2(b.right() - u * 1.3, b.top() + u * 1.1), 1.6, c);
        }
        "link" => {
            // Dos eslabones.
            for dx in [-1.0f32, 1.0] {
                let r = Rect::from_center_size(pos2(cx + dx * u * 1.1, cy), vec2(u * 3.2, u * 1.9));
                p.rect_stroke(r, u * 0.95, s, StrokeKind::Middle);
            }
        }
        "check" => {
            let b = Rect::from_center_size(pos2(cx, cy), vec2(u * 3.2, u * 3.2));
            p.rect_stroke(b, 2.0, Stroke::new(1.4, c), StrokeKind::Inside);
            p.line(vec![pos2(b.left() + u * 0.7, cy), pos2(cx - u * 0.2, b.bottom() - u * 0.8), pos2(b.right() - u * 0.6, b.top() + u * 0.7)], Stroke::new(1.6, c));
        }
        "rule" => {
            p.line_segment([pos2(cx - u * 2.8, cy), pos2(cx + u * 2.8, cy)], Stroke::new(1.8, c));
        }
        "clear" => {
            p.text(pos2(cx - u * 0.6, cy - u * 0.3), Align2::CENTER_CENTER, "A", FontId::proportional(u * 3.4), c);
            p.line_segment([pos2(cx + u * 0.4, cy + u * 0.6), pos2(cx + u * 2.4, cy + u * 2.4)], Stroke::new(1.6, mix(c, Color32::from_rgb(0xe5, 0x48, 0x4d), 0.7)));
            p.line_segment([pos2(cx + u * 2.4, cy + u * 0.6), pos2(cx + u * 0.4, cy + u * 2.4)], Stroke::new(1.6, mix(c, Color32::from_rgb(0xe5, 0x48, 0x4d), 0.7)));
        }
        _ => {}
    }
}

impl App {
    /// La nota del documento activo: se saca, se dibuja y se vuelve a meter.
    pub fn note_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, keys: bool) -> bool {
        let Some(mut nv) = self.docs.get_mut(self.active).and_then(|d| d.note.take()) else { return false };
        let clicked = self.note_view(ui, rect, lk, keys, &mut nv);
        if let Some(d) = self.docs.get_mut(self.active) {
            d.note = Some(nv);
        }
        clicked
    }

    fn note_fonts_ctx(&self, ctx: &egui::Context) -> HashSet<String> {
        ctx.fonts(|f| f.definitions().families.keys().filter_map(|k| if let FontFamily::Name(n) = k { Some(n.to_string()) } else { None }).filter(|n| n.starts_with("nf:")).collect())
    }

    fn note_view(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, keys: bool, nv: &mut NoteView) -> bool {
        // En los temas claros, la hoja casi blanca y la cinta algo más oscura
        // (los temas claros suelen tener el fondo más oscuro que los paneles).
        let light_lk;
        let lk = if lk.t.light {
            let mut l = lk.clone();
            let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
            let (lo, hi) = if lum(l.t.bg) <= lum(l.t.surface) { (l.t.bg, l.t.surface) } else { (l.t.surface, l.t.bg) };
            l.t.bg = mix(hi, Color32::WHITE, 0.6);
            l.t.surface = mix(lo, l.t.fg, 0.03);
            l.t.raised = mix(lo, l.t.bg, 0.35);
            light_lk = l;
            &light_lk
        } else {
            lk
        };
        let t = lk.t.clone();
        let s = lk.size;
        let ctx = ui.ctx().clone();
        let modal = self.menu.is_some() || self.dialog.is_some();
        ui.painter().rect_filled(rect, 0.0, t.bg);
        // La cinta.
        let rib_h = (s * 4.6).round();
        let rib = Rect::from_min_size(rect.min, vec2(rect.width(), rib_h));
        let mut cmds: Vec<Cmd> = Vec::new();
        self.note_ribbon(ui, rib, lk, nv, &mut cmds);
        let area = Rect::from_min_max(pos2(rect.left(), rib.bottom()), rect.max);
        // Las tipografías que hacen falta.
        let have = self.note_fonts_ctx(&ctx);
        let italic_real = self.note_font_italic.clone();
        let mut fc = FontCtx { have: &have, italic_real: &italic_real, want: vec![] };
        // El zoom, el de los ajustes (para todas las notas): Ctrl+rueda sobre la
        // página lo cambia hacia el ratón; Ctrl++ / Ctrl+- / Ctrl+0 y el pellizco,
        // desde fuera. Al cambiar, lo que se estaba viendo sigue en su sitio.
        let pointer_y = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p) && ui.rect_contains_pointer(area)).map(|p| p.y);
        if !modal && pointer_y.is_some() {
            let zd = ui.input(|i| i.zoom_delta());
            if (zd - 1.0).abs() > 0.0005 {
                self.settings.note_zoom = crate::preview::clamp_zoom(self.settings.note_zoom * zd);
                self.settings_dirty = true;
            }
        }
        let zoom = crate::preview::clamp_zoom(self.settings.note_zoom);
        if (zoom - nv.zoom).abs() > 0.0005 {
            nv.rezoom(ui, area, &t, &mut fc, zoom, pointer_y.unwrap_or(area.center().y));
        }
        nv.layout(ui, area, &t, &mut fc);
        // Lo pedido desde Buscar o Navegar, a la vista.
        if let Some(top) = nv.jump.take() {
            nv.reveal = false;
            if let Some(r) = nv.caret_rect(nv.anchor.min(nv.cur)) {
                let max = (nv.content_h - area.height()).max(0.0);
                let shown = r.top() >= area.top() + 10.0 && r.bottom() <= area.bottom() - 20.0;
                if top {
                    nv.scroll = (nv.scroll + r.top() - (area.top() + 24.0)).clamp(0.0, max);
                } else if !shown {
                    nv.scroll = (nv.scroll + r.top() - (area.top() + area.height() * 0.3)).clamp(0.0, max);
                }
                nv.layout(ui, area, &t, &mut fc);
            }
        }

        // El ratón.
        // Lo de la derecha es de la barra de desplazamiento, no del texto.
        let sb = 12.0;
        let has_bar = nv.content_h > area.height();
        let text_area = if has_bar { Rect::from_min_max(area.min, pos2(area.right() - sb, area.bottom())) } else { area };
        let resp = ui.interact(text_area, Id::unique(("note-area", nv.path.as_os_str())), if modal { Sense::hover() } else { Sense::CLICK | Sense::DRAG });
        let mut clicked = false;
        if !modal {
            if ui.rect_contains_pointer(area) && nv.pop.is_none() {
                let d = ui.input(|i| i.smooth_scroll_delta().y);
                if d != 0.0 {
                    nv.scroll = (nv.scroll - d).clamp(0.0, (nv.content_h - area.height()).max(0.0));
                    nv.layout(ui, area, &t, &mut fc);
                }
            }
            // Las fechas, subrayadas: se pulsan para verlas en la agenda.
            {
                let dp = ui.painter_at(area);
                let year = this_year();
                for tl in &nv.texts {
                    let Some(para) = nv.page.para(Pos { b: tl.b, cell: tl.cell, c: 0 }) else { continue };
                    for (a, b, _) in crate::agenda::find_dates(&para.text(), year) {
                        let ra = tl.galley.pos_from_cursor(cc(&tl.galley, a, false));
                        let rb = tl.galley.pos_from_cursor(cc(&tl.galley, b, false));
                        if (ra.bottom() - rb.bottom()).abs() < 1.0 {
                            let y = tl.origin.y + ra.bottom() - 1.0;
                            let (x0, x1) = (tl.origin.x + ra.left(), tl.origin.x + rb.left());
                            let mut x = x0;
                            while x < x1 {
                                dp.hline(x..=(x + 3.0).min(x1), y, Stroke::new(1.2, alpha(t.accent, 0.8)));
                                x += 5.0;
                            }
                        }
                    }
                }
            }
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let shift = ui.input(|i| i.modifiers.shift);
            // El cursor de texto o de mano sobre los enlaces.
            if let Some(hp) = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p)) {
                let at = nv.hit(hp);
                let over_link = nv.page.para(at).and_then(|p| p.link_at(at.c.saturating_sub(0))).is_some()
                    && nv.text_of(at.b, at.cell).is_some_and(|tl| tl.galley.rect.translate(tl.origin.to_vec2()).contains(hp));
                let over_grip = nv.blocks.iter().any(|b| b.grip.is_some_and(|g| g.contains(hp)));
                let over_check = nv.texts.iter().any(|tl| tl.check.is_some_and(|c| c.expand(3.0).contains(hp)));
                let over_date = !over_link
                    && nv.page.para(at).and_then(|p| date_at(&p.text(), at.c)).is_some()
                    && nv.text_of(at.b, at.cell).is_some_and(|tl| tl.galley.rect.translate(tl.origin.to_vec2()).contains(hp));
                let over_link = over_link || over_date;
                ctx.set_cursor_icon(if over_grip {
                    CursorIcon::ResizeNwSe
                } else if over_link || over_check {
                    CursorIcon::PointingHand
                } else {
                    CursorIcon::Text
                });
                if over_link {
                    let tip = nv.page.para(at).and_then(|p| p.link_at(at.c)).map(|u| format!("{u}  ·  {}", tr("clic para abrir"))).or_else(|| {
                        nv.page.para(at).and_then(|p| date_at(&p.text(), at.c)).map(|d| format!("{}  ·  {}", crate::agenda::date_human(&d), tr("clic: verlo en la agenda")))
                    });
                    if let Some(text) = tip {
                        let fg = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("note-link-tip")));
                        let w = text_w(&fg, &text, ui_font(s * 0.9)) + 16.0;
                        let r = Rect::from_min_size(hp + vec2(14.0, 18.0), vec2(w, s * 1.9));
                        fg.rect_filled(r, 5.0, t.raised);
                        fg.rect_stroke(r, 5.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                        fg.text(r.center(), Align2::CENTER_CENTER, text, ui_font(s * 0.9), t.fg);
                    }
                }
            }
            if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                if let Some(pp) = ui.input(|i| i.pointer.press_origin()).or(pointer) {
                    clicked = true;
                    nv.pop = None;
                    if let Some(bi) = nv.blocks.iter().position(|b| b.grip.is_some_and(|g| g.contains(pp))) {
                        let w = nv.blocks[bi].rect.width();
                        nv.drag = Some(Drag::Image(bi, w, pp.x));
                        nv.snapshot(0);
                    } else if let Some(tl) = nv.texts.iter().find(|tl| tl.check.is_some_and(|c| c.expand(3.0).contains(pp))) {
                        let (b, cell) = (tl.b, tl.cell);
                        nv.snapshot(0);
                        if let Some(p) = nv.page.para_mut(Pos { b, cell, c: 0 }) {
                            if let Kind::Todo(d) = p.kind {
                                p.kind = Kind::Todo(!d);
                            }
                        }
                        nv.changed();
                        nv.reveal = false;
                    } else {
                        let at = nv.hit(pp);
                        nv.set_cur(at, shift);
                        nv.drag = Some(Drag::Select);
                        nv.blink = ui.input(|i| i.time);
                        nv.reveal = false;
                    }
                }
            }
            if resp.dragged() || resp.drag_stopped_by(egui::PointerButton::Primary) {
                if let (Some(pp), Some(d)) = (pointer, nv.drag) {
                    match d {
                        Drag::Select => {
                            let at = nv.hit(pp);
                            nv.cur = nv.page.clamp(at);
                            // Cerca de los bordes, se desplaza.
                            if pp.y < area.top() + 10.0 {
                                nv.scroll = (nv.scroll - 12.0).max(0.0);
                            } else if pp.y > area.bottom() - 10.0 {
                                nv.scroll = (nv.scroll + 12.0).min((nv.content_h - area.height()).max(0.0));
                            }
                            ctx.request_repaint();
                        }
                        Drag::Image(bi, w0, x0) => {
                            if let Some(Block::Image(im)) = nv.page.blocks.get_mut(bi) {
                                // Lo arrastrado es en pantalla; el ancho de la nota, sin zoom.
                                im.w = ((w0 + pp.x - x0) / nv.zoom).clamp(24.0, 2400.0).round();
                                nv.dirty = true;
                                nv.version += 1;
                            }
                        }
                    }
                }
            }
            if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                nv.drag = None;
            }
            if resp.clicked() {
                // Un clic en un enlace lo abre.
                if let Some(pp) = pointer {
                    let at = nv.hit(pp);
                    if !shift && nv.anchor == nv.cur {
                        let inside = nv.text_of(at.b, at.cell).is_some_and(|tl| tl.galley.rect.translate(tl.origin.to_vec2()).contains(pp));
                        if let Some(url) = nv.page.para(at).and_then(|p| p.link_at(at.c)) {
                            if inside {
                                self.actions.push(Action::OpenLink(url));
                            }
                        } else if let Some(date) = nv.page.para(at).and_then(|p| date_at(&p.text(), at.c)).filter(|_| inside) {
                            // Una fecha: verla en la agenda.
                            self.actions.push(Action::AgendaDay(date));
                        }
                    }
                    // Un clic en una imagen la elige.
                    if let Some(Block::Image(_)) = nv.page.blocks.get(at.b) {
                        if nv.blocks[at.b].rect.contains(pp) {
                            nv.anchor = Pos::new(at.b, 0);
                            nv.cur = Pos::new(at.b, 1);
                        }
                    }
                }
            }
            if resp.double_clicked() {
                if let Some(p) = nv.page.para(nv.cur) {
                    let (a, b) = p.word_at(nv.cur.c);
                    nv.anchor = Pos { c: a, ..nv.cur };
                    nv.cur.c = b;
                }
            }
            if resp.triple_clicked() {
                if let Some(p) = nv.page.para(nv.cur) {
                    let n = p.len();
                    nv.anchor = Pos { c: 0, ..nv.cur };
                    nv.cur.c = n;
                }
            }
            if resp.secondary_clicked() {
                clicked = true;
                if let Some(pp) = pointer {
                    let at = nv.hit(pp);
                    let (a, b) = nv.sel();
                    if !(a <= at && at <= b && a != b) {
                        nv.set_cur(at, false);
                    }
                    self.menu = Some(note_menu(nv, pp));
                }
            }
        }

        // El teclado.
        if keys && !modal && nv.pop.is_none() {
            let events = ctx.input(|i| i.events.clone());
            let pasted = events.iter().any(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_)));
            for ev in &events {
                match ev {
                    egui::Event::Text(s) if !s.is_empty() => nv.insert_text(s),
                    egui::Event::Copy => cmds.push(Cmd::Copy),
                    egui::Event::Cut => cmds.push(Cmd::Cut),
                    egui::Event::Paste(s) => self.note_paste(nv, Some(s.clone())),
                    egui::Event::PasteImage(_) => self.note_paste(nv, None),
                    egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
                        let ctrl = m.ctrl || m.command;
                        let x = nv.want_x.or_else(|| nv.caret_rect(nv.cur).map(|r| r.left())).unwrap_or(0.0);
                        match key {
                            Key::ArrowLeft | Key::ArrowRight => {
                                let right = *key == Key::ArrowRight;
                                let (a, b) = nv.sel();
                                let p = if a != b && !m.shift { if right { b } else { a } } else { nv.horizontal(nv.cur, right, ctrl) };
                                nv.set_cur(p, m.shift);
                                nv.want_x = None;
                            }
                            Key::ArrowUp | Key::ArrowDown => {
                                let p = nv.vertical(nv.cur, *key == Key::ArrowDown, x);
                                nv.set_cur(p, m.shift);
                                nv.want_x = Some(x);
                            }
                            Key::Home | Key::End => {
                                let end = *key == Key::End;
                                let p = if ctrl {
                                    if end {
                                        nv.end_of(nv.page.blocks.len() - 1)
                                    } else {
                                        Pos::new(0, 0)
                                    }
                                } else if let Some(tl) = nv.text_of(nv.cur.b, nv.cur.cell) {
                                    let c = cc(&tl.galley, nv.cur.c, true);
                                    let n = if end { tl.galley.cursor_end_of_row(&c) } else { tl.galley.cursor_begin_of_row(&c) };
                                    Pos { c: n.index.0, ..nv.cur }
                                } else {
                                    Pos { c: if end { 1 } else { 0 }, ..nv.cur }
                                };
                                nv.set_cur(p, m.shift);
                                nv.want_x = None;
                            }
                            Key::PageUp | Key::PageDown => {
                                if let Some(r) = nv.caret_rect(nv.cur) {
                                    let dy = area.height() * 0.85 * if *key == Key::PageDown { 1.0 } else { -1.0 };
                                    nv.scroll = (nv.scroll + dy).clamp(0.0, (nv.content_h - area.height()).max(0.0));
                                    nv.layout(ui, area, &t, &mut fc);
                                    let p = nv.hit(pos2(x, r.center().y.clamp(area.top() + 5.0, area.bottom() - 5.0)));
                                    nv.set_cur(p, m.shift);
                                }
                            }
                            Key::Enter => nv.enter(),
                            Key::Backspace => nv.backspace(ctrl),
                            Key::Delete => nv.delete_fwd(ctrl),
                            Key::Escape => {
                                nv.anchor = nv.cur;
                            }
                            Key::A if ctrl => nv.apply(Cmd::SelectAll),
                            Key::Z if ctrl && m.shift => nv.apply(Cmd::Redo),
                            Key::Z if ctrl => nv.apply(Cmd::Undo),
                            Key::Y if ctrl => nv.apply(Cmd::Redo),
                            Key::B if ctrl && !m.shift => cmds.push(Cmd::Bold),
                            Key::I if ctrl && !m.shift => cmds.push(Cmd::Italic),
                            Key::U if ctrl && !m.shift => cmds.push(Cmd::Underline),
                            Key::K if ctrl && !m.shift => cmds.push(Cmd::AskLink),
                            Key::Minus if ctrl && m.shift => cmds.push(Cmd::Strike),
                            Key::Num1 if ctrl && !m.alt => cmds.push(Cmd::Kind(Kind::Todo(false))),
                            Key::Period if ctrl => cmds.push(Cmd::Kind(Kind::Bullet)),
                            Key::Slash if ctrl => cmds.push(Cmd::Kind(Kind::Number)),
                            Key::Num1 if ctrl && m.alt => cmds.push(Cmd::Kind(Kind::H1)),
                            Key::Num2 if ctrl && m.alt => cmds.push(Cmd::Kind(Kind::H2)),
                            Key::Num3 if ctrl && m.alt => cmds.push(Cmd::Kind(Kind::H3)),
                            Key::Num0 if ctrl && m.alt => cmds.push(Cmd::ClearFormat),
                            Key::E if ctrl => cmds.push(Cmd::Align(Align::Center)),
                            Key::L if ctrl => cmds.push(Cmd::Align(Align::Left)),
                            Key::R if ctrl => cmds.push(Cmd::Align(Align::Right)),
                            Key::Semicolon if ctrl && m.shift => cmds.push(Cmd::Date),
                            Key::V if ctrl && !pasted => self.note_paste(nv, None),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            // Tab y Shift+Tab (los aparta raw_input_hook).
            for m in std::mem::take(&mut self.tabs) {
                if !m.ctrl {
                    nv.tab_key(m.shift);
                }
            }
        }
        for c in cmds {
            self.note_cmd_on(nv, c);
        }
        // Lo que se escribió con una tipografía que aún no estaba cargada.
        if !fc.want.is_empty() {
            self.want_note_fonts(&ctx, fc.want.clone());
        }
        if nv.version != 0 || nv.reveal {
            nv.layout(ui, area, &t, &mut fc);
        }
        nv.reveal_caret(area);
        nv.layout(ui, area, &t, &mut fc);
        self.note_paint(ui, area, lk, nv, keys && !modal);
        // La barra de desplazamiento: se arrastra, o un clic fuera de ella pasa una pantalla.
        if has_bar {
            let max = (nv.content_h - area.height()).max(1.0);
            let track = Rect::from_min_max(pos2(area.right() - sb, area.top()), area.max);
            let h = (area.height() * area.height() / nv.content_h).max(30.0);
            let span = (area.height() - h).max(1.0);
            let y = area.top() + span * (nv.scroll / max).clamp(0.0, 1.0);
            let thumb = Rect::from_min_size(pos2(track.right() - 9.0, y), vec2(6.0, h));
            let r = ui.interact(track, Id::unique(("note-sb", nv.path.as_os_str())), if modal { Sense::hover() } else { Sense::click_and_drag() });
            let before = nv.scroll;
            if r.dragged() {
                nv.scroll = (nv.scroll + r.drag_delta().y * max / span).clamp(0.0, max);
            } else if r.clicked() {
                if let Some(m) = r.interact_pointer_pos() {
                    let page = area.height() * 0.9;
                    if m.y < thumb.top() {
                        nv.scroll = (nv.scroll - page).max(0.0);
                    } else if m.y > thumb.bottom() {
                        nv.scroll = (nv.scroll + page).min(max);
                    }
                }
            }
            if nv.scroll != before {
                ui.ctx().request_repaint();
            }
            let hot = r.hovered() || r.dragged();
            let thumb = if hot { thumb.expand2(vec2(1.0, 0.0)) } else { thumb.shrink2(vec2(1.0, 0.0)) };
            ui.painter().rect_filled(thumb, 3.0, if hot { alpha(t.muted, 0.75) } else { alpha(t.muted, 0.4) });
        }
        self.note_popups(ui, lk, nv);
        clicked
    }

    fn note_paint(&mut self, ui: &mut Ui, area: Rect, lk: &Look, nv: &mut NoteView, focused: bool) {
        let t = lk.t.clone();
        let p = ui.painter_at(area);
        let ctx = ui.ctx().clone();
        let (sa, sb) = nv.sel();
        let sel_col = alpha(t.accent, 0.28);
        // Lo que se busca en el panel de Buscar, marcado.
        let finds = self.note_finds();
        // Las imágenes, cargadas antes (el recorrido de abajo solo lee).
        let srcs: Vec<(usize, String)> = nv.page.blocks.iter().enumerate().filter_map(|(i, b)| if let Block::Image(im) = b { Some((i, im.src.clone())) } else { None }).collect();
        let texs: HashMap<usize, Option<(egui::TextureId, [usize; 2])>> = srcs.into_iter().map(|(i, src)| (i, nv.texture(&ctx, &src))).collect();
        // El número de cada línea de lista numerada.
        let mut numbers = vec![0usize; 16];
        let z = nv.zoom;
        for (bi, b) in nv.page.blocks.iter().enumerate() {
            let Some(bl) = nv.blocks.get(bi) else { continue };
            if bl.rect.bottom() < area.top() - 200.0 || bl.rect.top() > area.bottom() + 200.0 {
                if let Block::Text(para) = b {
                    if para.kind == Kind::Number {
                        let k = (para.indent as usize).min(15);
                        numbers[k] += 1;
                        numbers.iter_mut().skip(k + 1).for_each(|n| *n = 0);
                    } else if !para.kind.is_list() {
                        numbers.iter_mut().for_each(|n| *n = 0);
                    }
                }
                continue;
            }
            match b {
                Block::Text(para) => {
                    let Some(tl) = nv.text_of(bi, None) else { continue };
                    let g = tl.galley.clone();
                    let origin = tl.origin;
                    let first_h = g.rows.first().map(|r| r.height()).unwrap_or(16.0 * z);
                    let mx = bl.rect.left() + para.indent as f32 * INDENT * z;
                    match para.kind {
                        Kind::Bullet => {
                            // Por nivel: punto, círculo y cuadrado (dibujados: no todas las letras los tienen).
                            let c = pos2(mx + 9.0 * z, origin.y + first_h * 0.5);
                            match para.indent % 3 {
                                0 => {
                                    p.circle_filled(c, 2.6 * z, t.fg);
                                }
                                1 => {
                                    p.circle_stroke(c, 2.6 * z, Stroke::new(1.2, t.fg));
                                }
                                _ => {
                                    p.rect_filled(Rect::from_center_size(c, vec2(4.6 * z, 4.6 * z)), 0.0, t.fg);
                                }
                            }
                        }
                        Kind::Number => {
                            let k = (para.indent as usize).min(15);
                            numbers[k] += 1;
                            numbers.iter_mut().skip(k + 1).for_each(|n| *n = 0);
                            let label = if para.indent % 2 == 1 { format!("{})", (b'a' + ((numbers[k] - 1) % 26) as u8) as char) } else { format!("{}.", numbers[k]) };
                            p.text(pos2(mx + 20.0 * z, origin.y + first_h * 0.5), Align2::RIGHT_CENTER, label, FontId::proportional(BASE * z), mix(t.fg, t.muted, 0.3));
                        }
                        Kind::Todo(done) => {
                            if let Some(c) = tl.check {
                                p.rect_stroke(c, 3.0, Stroke::new(1.4, if done { t.accent } else { t.muted }), StrokeKind::Inside);
                                if done {
                                    p.rect_filled(c.shrink(1.0), 3.0, t.accent);
                                    p.line(vec![c.left_center() + vec2(3.0, 0.0) * z, c.center_bottom() + vec2(-1.0, -3.5) * z, c.right_top() + vec2(-3.0, 3.5) * z], Stroke::new(1.8, t.on_accent));
                                }
                            }
                        }
                        Kind::Quote => {
                            p.rect_filled(Rect::from_min_max(pos2(mx + 2.0 * z, bl.rect.top()), pos2(mx + 5.0 * z, bl.rect.bottom() - 4.0 * z)), 1.5, alpha(t.accent, 0.6));
                        }
                        Kind::Code => {
                            p.rect_filled(Rect::from_min_max(pos2(mx - 6.0 * z, bl.rect.top()), pos2(bl.rect.right(), bl.rect.bottom())), 0.0, mix(t.bg, t.raised, 0.8));
                        }
                        _ => {}
                    }
                    if !para.kind.is_list() {
                        numbers.iter_mut().for_each(|n| *n = 0);
                    }
                    // Lo encontrado y la selección.
                    paint_finds(&p, &g, origin, bi, None, para.len(), &finds, &t);
                    paint_sel(&p, &g, origin, bi, None, para.len(), sa, sb, sel_col);
                    p.galley(origin, g.clone(), t.fg);
                    if para.kind == Kind::Title {
                        let y = origin.y + g.rect.height() + 4.0 * z;
                        p.hline(bl.rect.left()..=bl.rect.right(), y, Stroke::new(1.0, t.border));
                        // La fecha de la nota, como en OneNote.
                        let when = pretty_date(&nv.page.created);
                        p.text(pos2(bl.rect.left(), y + 11.0 * z), Align2::LEFT_CENTER, when, ui_font(12.0 * z), t.muted);
                        if para.is_empty() && !(focused && nv.cur.b == 0) {
                            p.text(origin + vec2(0.0, g.rect.height() * 0.5), Align2::LEFT_CENTER, tr("Título de la página"), FontId::proportional(28.0 * z), alpha(t.muted, 0.6));
                        }
                    }
                }
                Block::Table(tb) => {
                    let r = bl.rect;
                    let n = tb.cols().max(1);
                    let cw = r.width() / n as f32;
                    // Las rayas: por filas, según la altura de cada una.
                    let mut ys = vec![r.top() + 6.0 * z];
                    for ri in 0..tb.rows.len() {
                        let bottom = nv
                            .texts
                            .iter()
                            .filter(|tl| tl.b == bi && tl.cell.is_some_and(|c| c.0 == ri))
                            .map(|tl| tl.origin.y - 6.0 * z + tl.galley.rect.height().max(tl.galley.rows.first().map(|r| r.height()).unwrap_or(16.0 * z)) + 12.0 * z)
                            .fold(0.0f32, f32::max);
                        ys.push(bottom);
                    }
                    let grid = Stroke::new(1.0, mix(t.border, t.muted, 0.35));
                    for y in &ys {
                        p.hline(r.left()..=r.right(), *y, grid);
                    }
                    for k in 0..=n {
                        p.vline(r.left() + k as f32 * cw, ys[0]..=*ys.last().unwrap(), grid);
                    }
                    // La celda del cursor, marcada.
                    if let (Some((cr, ccol)), true) = (nv.cur.cell, nv.cur.b == bi && focused) {
                        if cr + 1 < ys.len() {
                            let cell = Rect::from_min_max(pos2(r.left() + ccol as f32 * cw, ys[cr]), pos2(r.left() + (ccol + 1) as f32 * cw, ys[cr + 1]));
                            p.rect_filled(cell.shrink(1.0), 0.0, alpha(t.accent, 0.06));
                        }
                    }
                    for tl in nv.texts.iter().filter(|tl| tl.b == bi) {
                        let len = nv.page.para(Pos { b: bi, cell: tl.cell, c: 0 }).map(Para::len).unwrap_or(0);
                        paint_finds(&p, &tl.galley, tl.origin, bi, tl.cell, len, &finds, &t);
                        paint_sel(&p, &tl.galley, tl.origin, bi, tl.cell, len, sa, sb, sel_col);
                        p.galley(tl.origin, tl.galley.clone(), t.fg);
                    }
                    if sa.b <= bi && bi <= sb.b && sa.b != sb.b {
                        p.rect_filled(r, 0.0, alpha(t.accent, 0.15));
                    }
                }
                Block::Image(im) => {
                    let r = bl.rect;
                    match texs.get(&bi).copied().flatten() {
                        Some((tex, _)) => {
                            p.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        None => {
                            p.rect_stroke(r, 4.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                            p.text(r.center(), Align2::CENTER_CENTER, format!("{} {}", tr("No se encuentra la imagen"), im.src), ui_font(12.0 * z), t.muted);
                        }
                    }
                    let picked = sa.b <= bi && bi <= sb.b && sa != sb;
                    if picked {
                        p.rect_stroke(r.expand(2.0), 2.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
                        if let Some(g) = bl.grip {
                            p.rect_filled(g, 2.0, t.accent);
                        }
                    }
                }
                Block::Rule => {
                    let r = bl.rect;
                    p.hline(r.left()..=r.right(), r.center().y, Stroke::new(1.0, t.border));
                    if sa.b <= bi && bi <= sb.b && sa != sb {
                        p.rect_filled(r, 0.0, sel_col);
                    }
                }
            }
        }
        // El cursor.
        if focused {
            let now = ui.input(|i| i.time);
            if nv.cur != nv.anchor || ((now - nv.blink) % 1.0) < 0.6 {
                if let Some(r) = nv.caret_rect(nv.cur) {
                    if nv.cur == nv.anchor || nv.page.para(nv.cur).is_some() {
                        p.rect_filled(Rect::from_min_max(pos2(r.left() - 0.5, r.top()), pos2(r.left() + 1.5, r.bottom())), 0.0, t.accent);
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    /// La cinta: «Inicio» e «Insertar».
    fn note_ribbon(&mut self, ui: &mut Ui, rib: Rect, lk: &Look, nv: &mut NoteView, cmds: &mut Vec<Cmd>) {
        let t = lk.t.clone();
        let s = lk.size;
        let p = ui.painter().clone();
        p.rect_filled(rib, 0.0, t.surface);
        p.hline(rib.x_range(), rib.bottom() - 0.5, Stroke::new(1.0, t.border));
        // Las pestañas de la cinta.
        let tab_h = (s * 1.9).round();
        let mut x = rib.left() + 12.0;
        for (k, label) in ["Inicio", "Insertar"].iter().enumerate() {
            let lab = tr(label);
            let w = text_w(&p, &lab, ui_font(s * 0.95)) + 22.0;
            let r = Rect::from_min_size(pos2(x, rib.top() + 2.0), vec2(w, tab_h));
            let resp = ui.interact(r, Id::unique(("ribbon-tab", k)), Sense::CLICK);
            let on = nv.tab == k as u8;
            p.text(r.center(), Align2::CENTER_CENTER, &lab, if on { ui_bold(s * 0.95) } else { ui_font(s * 0.95) }, if on || resp.hovered() { t.fg } else { t.muted });
            if on {
                p.rect_filled(Rect::from_min_max(pos2(r.left() + 6.0, r.bottom() - 3.0), pos2(r.right() - 6.0, r.bottom() - 1.0)), 1.0, t.accent);
            }
            if resp.clicked() {
                nv.tab = k as u8;
                nv.pop = None;
            }
            x += w + 4.0;
        }
        // El título de la nota, a la derecha de las pestañas.
        let title = elide(&p, &nv.title(), ui_font(s * 0.9), (rib.right() - x - 40.0).max(10.0));
        p.text(pos2(rib.right() - 16.0, rib.top() + 2.0 + tab_h * 0.5), Align2::RIGHT_CENTER, title, ui_font(s * 0.9), t.muted);

        let y = rib.top() + tab_h + 4.0;
        let h = rib.bottom() - y - 6.0;
        let bw = h;
        let mut x = rib.left() + 10.0;
        let st = nv.typing_style();
        let kind = nv.page.para(nv.cur).map(|p| p.kind).unwrap_or(Kind::P);
        let align = nv.page.para(nv.cur).map(|p| p.align).unwrap_or_default();
        let sep = |x: &mut f32| {
            p.vline(*x + 4.0, (y + 4.0)..=(y + h - 4.0), Stroke::new(1.0, t.border));
            *x += 10.0;
        };
        let btn = |ui: &mut Ui, x: &mut f32, w: f32, key: &str, on: bool, tip: &str, draw: &dyn Fn(&egui::Painter, Rect, Color32)| -> (bool, Rect) {
            let r = Rect::from_min_size(pos2(*x, y), vec2(w, h));
            *x += w + 2.0;
            (ribbon_btn(ui, r, Id::unique(("rib", key)), lk, on, tip, |p, r, c| draw(p, r, c)), r)
        };
        let combo = |ui: &mut Ui, x: &mut f32, w: f32, key: &str, text: &str, font: FontId, tip: &str| -> (bool, Rect) {
            let r = Rect::from_min_size(pos2(*x, y + 3.0), vec2(w, h - 6.0));
            *x += w + 4.0;
            let resp = ui.interact(r, Id::unique(("rib-combo", key)), Sense::CLICK);
            ui.painter().rect_filled(r, 5.0, if resp.hovered() { t.raised } else { t.bg });
            ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
            let label = elide(ui.painter(), text, font.clone(), w - 26.0);
            ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, font, t.fg);
            draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 10.0, r.center().y), vec2(9.0, 9.0)), Icon::ChevronDown, t.muted, t.muted);
            let c = resp.clicked();
            resp.on_hover_text(tr(tip));
            (c, r)
        };
        let open_pop = |nv: &mut NoteView, pop: Pop, r: Rect| {
            if nv.pop.is_some_and(|(p, _)| p == pop) {
                nv.pop = None;
            } else {
                nv.pop = Some((pop, r));
                nv.pop_filter.clear();
                nv.pop_scroll = 0.0;
            }
        };
        if nv.tab == 0 {
            // Tipografía y tamaño.
            let fname = if st.code { "JetBrains Mono".to_string() } else if st.font.is_empty() { "Ubuntu".to_string() } else { st.font.clone() };
            let (c, r) = combo(ui, &mut x, 150.0, "font", &fname, ui_font(s * 0.95), "Tipografía");
            if c {
                open_pop(nv, Pop::Font, r);
            }
            let size_now = if st.size > 0.0 { st.size } else { kind_look(kind, &t).0 };
            let (c, r) = combo(ui, &mut x, 54.0, "size", &format!("{}", size_now.round()), ui_font(s * 0.95), "Tamaño");
            if c {
                open_pop(nv, Pop::Size, r);
            }
            sep(&mut x);
            let fb = FontId::new(s * 1.15, FontFamily::Name("ui-bold".into()));
            if btn(ui, &mut x, bw, "b", nv.sel_all(&|s| s.b), "Negrita (Ctrl+B)", &|p, r, c| glyph(p, r, c, "N", fb.clone())).0 {
                cmds.push(Cmd::Bold);
            }
            let fi = FontId::new(s * 1.15, FontFamily::Name("mono-italic".into()));
            if btn(ui, &mut x, bw, "i", nv.sel_all(&|s| s.i), "Cursiva (Ctrl+I)", &|p, r, c| glyph(p, r, c, "K", fi.clone())).0 {
                cmds.push(Cmd::Italic);
            }
            if btn(ui, &mut x, bw, "u", nv.sel_all(&|s| s.u), "Subrayado (Ctrl+U)", &|p, r, c| {
                glyph(p, r, c, "S", ui_font(s * 1.15));
                p.hline((r.center().x - 5.0)..=(r.center().x + 5.0), r.center().y + s * 0.62, Stroke::new(1.3, c));
            })
            .0
            {
                cmds.push(Cmd::Underline);
            }
            if btn(ui, &mut x, bw, "s", nv.sel_all(&|s| s.s), "Tachado (Ctrl+Shift+-)", &|p, r, c| {
                glyph(p, r, c, "ab", ui_font(s * 1.0));
                p.hline((r.center().x - 8.0)..=(r.center().x + 8.0), r.center().y + 1.0, Stroke::new(1.3, c));
            })
            .0
            {
                cmds.push(Cmd::Strike);
            }
            if btn(ui, &mut x, bw, "code", nv.sel_all(&|s| s.code), "Código", &|p, r, c| glyph(p, r, c, "</>", FontId::monospace(s * 0.85))).0 {
                cmds.push(Cmd::Code);
            }
            sep(&mut x);
            // El color del texto y el del resaltado, con su muestra.
            let cur_color = st.color.unwrap_or(t.fg);
            let (c, r) = btn(ui, &mut x, bw + 10.0, "color", false, "Color del texto", &|p, r, c| {
                p.text(pos2(r.center().x - 4.0, r.center().y - 2.0), Align2::CENTER_CENTER, "A", ui_bold(s * 1.1), c);
                p.rect_filled(Rect::from_min_size(pos2(r.center().x - 11.0, r.center().y + s * 0.55), vec2(15.0, 3.5)), 1.0, cur_color);
                draw_icon(p, Rect::from_center_size(pos2(r.right() - 7.0, r.center().y), vec2(7.0, 7.0)), Icon::ChevronDown, c, c);
            });
            if c {
                open_pop(nv, Pop::Color, r);
            }
            let cur_mark = st.mark.unwrap_or(rgb(MARK_COLORS[0]));
            let (c, r) = btn(ui, &mut x, bw + 10.0, "mark", st.mark.is_some(), "Resaltar", &|p, r, c| {
                let m = pos2(r.center().x - 4.0, r.center().y - 1.0);
                // Un rotulador.
                p.add(egui::Shape::convex_polygon(vec![m + vec2(-2.0, 4.0), m + vec2(4.0, -4.0), m + vec2(7.0, -1.0), m + vec2(1.0, 7.0)], Color32::TRANSPARENT, Stroke::new(1.3, c)));
                p.rect_filled(Rect::from_min_size(pos2(r.center().x - 11.0, r.center().y + s * 0.55), vec2(15.0, 3.5)), 1.0, cur_mark);
                draw_icon(p, Rect::from_center_size(pos2(r.right() - 7.0, r.center().y), vec2(7.0, 7.0)), Icon::ChevronDown, c, c);
            });
            if c {
                open_pop(nv, Pop::Mark, r);
            }
            sep(&mut x);
            for (key, k, tip) in [("bullets", Kind::Bullet, "Viñetas (Ctrl+.)"), ("numbers", Kind::Number, "Numeración (Ctrl+/)"), ("todo", Kind::Todo(false), "Tarea pendiente (Ctrl+1)")] {
                let on = std::mem::discriminant(&kind) == std::mem::discriminant(&k);
                if btn(ui, &mut x, bw, key, on, tip, &|p, r, c| draw_lines(p, r, c, key)).0 {
                    cmds.push(Cmd::Kind(k));
                }
            }
            sep(&mut x);
            if btn(ui, &mut x, bw, "outdent", false, "Reducir la sangría (Shift+Tab)", &|p, r, c| draw_lines(p, r, c, "outdent")).0 {
                cmds.push(Cmd::Indent(-1));
            }
            if btn(ui, &mut x, bw, "indent", false, "Aumentar la sangría (Tab)", &|p, r, c| draw_lines(p, r, c, "indent")).0 {
                cmds.push(Cmd::Indent(1));
            }
            sep(&mut x);
            for (key, al, tip) in [("left", Align::Left, "Alinear a la izquierda (Ctrl+L)"), ("center", Align::Center, "Centrar (Ctrl+E)"), ("right", Align::Right, "Alinear a la derecha (Ctrl+R)")] {
                if btn(ui, &mut x, bw, key, align == al, tip, &|p, r, c| draw_lines(p, r, c, key)).0 {
                    cmds.push(Cmd::Align(al));
                }
            }
            sep(&mut x);
            let style_name = match kind {
                Kind::Title => "Título de la página",
                Kind::H1 => "Título 1",
                Kind::H2 => "Título 2",
                Kind::H3 => "Título 3",
                Kind::Quote => "Cita",
                Kind::Code => "Código",
                _ => "Normal",
            };
            let (c, r) = combo(ui, &mut x, 130.0, "style", &tr(style_name), ui_font(s * 0.95), "Estilos");
            if c {
                open_pop(nv, Pop::Style, r);
            }
            if btn(ui, &mut x, bw, "clear", false, "Quitar el formato", &|p, r, c| draw_lines(p, r, c, "clear")).0 {
                cmds.push(Cmd::ClearFormat);
            }
        } else {
            let wide = |ui: &mut Ui, x: &mut f32, key: &'static str, label: &str, tip: &str| -> (bool, Rect) {
                let lab = tr(label);
                let w = text_w(ui.painter(), &lab, ui_font(s * 0.95)) + h + 12.0;
                let r = Rect::from_min_size(pos2(*x, y), vec2(w, h));
                *x += w + 4.0;
                let c = ribbon_btn(ui, r, Id::unique(("rib-ins", key)), lk, false, tip, |p, r, c| {
                    draw_lines(p, Rect::from_min_size(r.min, vec2(h, h)), c, key);
                    p.text(pos2(r.left() + h + 2.0, r.center().y), Align2::LEFT_CENTER, &lab, ui_font(s * 0.95), c);
                });
                (c, r)
            };
            let (c, r) = wide(ui, &mut x, "table", "Tabla", "Insertar una tabla");
            if c {
                open_pop(nv, Pop::Table, r);
            }
            if wide(ui, &mut x, "image", "Imagen", "Insertar una imagen de un fichero (o pégala con Ctrl+V)").0 {
                cmds.push(Cmd::AskImage);
            }
            if wide(ui, &mut x, "link", "Vínculo", "Vínculo (Ctrl+K)").0 {
                cmds.push(Cmd::AskLink);
            }
            if wide(ui, &mut x, "check", "Casilla", "Una casilla para marcar (Ctrl+1)").0 {
                cmds.push(Cmd::Kind(Kind::Todo(false)));
            }
            sep(&mut x);
            let plain = |ui: &mut Ui, x: &mut f32, key: &str, label: &str, tip: &str| -> bool {
                let lab = tr(label);
                let w = text_w(ui.painter(), &lab, ui_font(s * 0.95)) + 20.0;
                let r = Rect::from_min_size(pos2(*x, y), vec2(w, h));
                *x += w + 4.0;
                ribbon_btn(ui, r, Id::unique(("rib-ins", key)), lk, false, tip, |p, r, c| {
                    p.text(r.center(), Align2::CENTER_CENTER, &lab, ui_font(s * 0.95), c);
                })
            };
            if plain(ui, &mut x, "date", "Fecha", "La fecha de hoy (Ctrl+Shift+;)") {
                cmds.push(Cmd::Date);
            }
            if plain(ui, &mut x, "time", "Hora", "La hora") {
                cmds.push(Cmd::Time);
            }
            if wide(ui, &mut x, "rule", "Línea", "Una línea horizontal").0 {
                cmds.push(Cmd::Rule);
            }
        }
    }

    /// Los desplegables de la cinta.
    fn note_popups(&mut self, ui: &mut Ui, lk: &Look, nv: &mut NoteView) {
        let Some((pop, anchor)) = nv.pop else { return };
        let t = lk.t.clone();
        let s = lk.size;
        let ctx = ui.ctx().clone();
        let mut chosen: Option<Cmd> = None;
        let mut close = false;
        let at = anchor.left_bottom() + vec2(0.0, 4.0);
        let area = egui::Area::new(Id::unique("note-pop")).order(egui::Order::Foreground).fixed_pos(at).show(&ctx, |ui| {
            let p = ui.painter().clone();
            match pop {
                Pop::Font => {
                    let fams = self.fonts.get_or_insert_with(crate::fonts::list).clone();
                    let mut names: Vec<String> = vec!["Ubuntu".into(), "JetBrains Mono".into()];
                    names.extend(fams.iter().map(|f| f.name.clone()));
                    let w = 280.0;
                    let row = (s * 2.0).round();
                    let fh = (s * 2.1).round();
                    let rows = 14usize;
                    let (r, _) = ui.allocate_exact_size(vec2(w, fh + 12.0 + row * rows as f32 + 8.0), Sense::hover());
                    p.rect_filled(r, 8.0, t.surface);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    let fr = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(w - 16.0, fh));
                    let fresp = crate::widgets::field(ui, fr, Id::unique("note-font-filter"), &mut nv.pop_filter, &tr("Buscar una tipografía"), lk, false);
                    fresp.request_focus();
                    let f = nv.pop_filter.to_lowercase();
                    let list: Vec<&String> = names.iter().filter(|n| f.is_empty() || n.to_lowercase().contains(&f)).collect();
                    let lr = Rect::from_min_max(pos2(r.left() + 4.0, fr.bottom() + 6.0), r.max - vec2(4.0, 6.0));
                    if ui.rect_contains_pointer(lr) {
                        nv.pop_scroll -= ui.input(|i| i.smooth_scroll_delta().y);
                    }
                    nv.pop_scroll = nv.pop_scroll.clamp(0.0, (list.len() as f32 * row - lr.height()).max(0.0));
                    let lp = ui.painter_at(lr);
                    for (k, name) in list.iter().enumerate() {
                        let rr = Rect::from_min_size(pos2(lr.left(), lr.top() + k as f32 * row - nv.pop_scroll), vec2(lr.width(), row));
                        if rr.bottom() < lr.top() || rr.top() > lr.bottom() {
                            continue;
                        }
                        let resp = ui.interact(rr.intersect(lr), Id::unique(("note-font", k)), Sense::CLICK);
                        if resp.hovered() {
                            lp.rect_filled(rr, 5.0, t.raised);
                        }
                        lp.text(pos2(rr.left() + 10.0, rr.center().y), Align2::LEFT_CENTER, name.as_str(), ui_font(s), t.fg);
                        if resp.clicked() {
                            chosen = Some(Cmd::Font(if name.as_str() == "Ubuntu" { String::new() } else { name.to_string() }));
                        }
                    }
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        if let Some(n) = list.first() {
                            chosen = Some(Cmd::Font(if n.as_str() == "Ubuntu" { String::new() } else { n.to_string() }));
                        }
                    }
                }
                Pop::Size => {
                    let row = (s * 1.8).round();
                    let (r, _) = ui.allocate_exact_size(vec2(70.0, row * SIZES.len() as f32 + 8.0), Sense::hover());
                    p.rect_filled(r, 8.0, t.surface);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    for (k, n) in SIZES.iter().enumerate() {
                        let rr = Rect::from_min_size(pos2(r.left() + 4.0, r.top() + 4.0 + k as f32 * row), vec2(r.width() - 8.0, row));
                        let resp = ui.interact(rr, Id::unique(("note-size", k)), Sense::CLICK);
                        if resp.hovered() {
                            p.rect_filled(rr, 5.0, t.raised);
                        }
                        p.text(pos2(rr.left() + 10.0, rr.center().y), Align2::LEFT_CENTER, format!("{n}"), ui_font(s), t.fg);
                        if resp.clicked() {
                            chosen = Some(Cmd::Size(if (*n - BASE).abs() < 0.1 { 0.0 } else { *n }));
                        }
                    }
                }
                Pop::Color | Pop::Mark => {
                    let colors: Vec<Color32> = if pop == Pop::Color { TEXT_COLORS.iter().map(|c| rgb(*c)).collect() } else { MARK_COLORS.iter().map(|c| rgb(*c)).collect() };
                    let sw = 24.0;
                    let per = 5;
                    let rows = colors.len().div_ceil(per);
                    let w = per as f32 * (sw + 6.0) + 14.0;
                    let (r, _) = ui.allocate_exact_size(vec2(w.max(170.0), rows as f32 * (sw + 6.0) + 50.0), Sense::hover());
                    p.rect_filled(r, 8.0, t.surface);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    let auto = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(r.width() - 16.0, 26.0));
                    let resp = ui.interact(auto, Id::unique("note-color-auto"), Sense::CLICK);
                    if resp.hovered() {
                        p.rect_filled(auto, 5.0, t.raised);
                    }
                    p.text(pos2(auto.left() + 8.0, auto.center().y), Align2::LEFT_CENTER, tr(if pop == Pop::Color { "Automático" } else { "Sin resaltado" }), ui_font(s * 0.95), t.fg);
                    if resp.clicked() {
                        chosen = Some(if pop == Pop::Color { Cmd::Color(None) } else { Cmd::Mark(None) });
                    }
                    for (k, c) in colors.iter().enumerate() {
                        let rr = Rect::from_min_size(pos2(r.left() + 10.0 + (k % per) as f32 * (sw + 6.0), auto.bottom() + 8.0 + (k / per) as f32 * (sw + 6.0)), vec2(sw, sw));
                        let resp = ui.interact(rr, Id::unique(("note-color", k)), Sense::CLICK);
                        p.rect_filled(rr, 5.0, *c);
                        if resp.hovered() {
                            p.rect_stroke(rr.expand(2.0), 6.0, Stroke::new(1.5, t.fg), StrokeKind::Outside);
                        }
                        if resp.clicked() {
                            chosen = Some(if pop == Pop::Color { Cmd::Color(Some(*c)) } else { Cmd::Mark(Some(*c)) });
                        }
                    }
                }
                Pop::Style => {
                    let items = [
                        ("Normal", Kind::P, BASE, false),
                        ("Título 1", Kind::H1, 23.0, true),
                        ("Título 2", Kind::H2, 19.0, true),
                        ("Título 3", Kind::H3, 16.5, true),
                        ("Cita", Kind::Quote, BASE, false),
                        ("Código", Kind::Code, BASE - 1.5, false),
                    ];
                    let row = 34.0;
                    let (r, _) = ui.allocate_exact_size(vec2(220.0, row * items.len() as f32 + 8.0), Sense::hover());
                    p.rect_filled(r, 8.0, t.surface);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    for (k, (name, kind, size, bold)) in items.iter().enumerate() {
                        let rr = Rect::from_min_size(pos2(r.left() + 4.0, r.top() + 4.0 + k as f32 * row), vec2(r.width() - 8.0, row));
                        let resp = ui.interact(rr, Id::unique(("note-style", k)), Sense::CLICK);
                        if resp.hovered() {
                            p.rect_filled(rr, 5.0, t.raised);
                        }
                        let font = if *kind == Kind::Code { FontId::monospace(*size * 0.9) } else if *bold { FontId::new((*size * 0.85).min(20.0), FontFamily::Name("ui-bold".into())) } else { FontId::proportional(*size * 0.9) };
                        let color = kind_look(*kind, &t).3;
                        p.text(pos2(rr.left() + 10.0, rr.center().y), Align2::LEFT_CENTER, tr(name), font, color);
                        if resp.clicked() {
                            chosen = Some(Cmd::Kind(*kind));
                        }
                    }
                }
                Pop::Table => {
                    // Una rejilla para elegir filas × columnas.
                    let n = 8;
                    let cell = 20.0;
                    let (r, _) = ui.allocate_exact_size(vec2(n as f32 * (cell + 3.0) + 20.0, n as f32 * (cell + 3.0) + 46.0), Sense::hover());
                    p.rect_filled(r, 8.0, t.surface);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    let origin = r.min + vec2(10.0, 32.0);
                    let hover = ui.input(|i| i.pointer.hover_pos()).map(|h| h - origin).filter(|d| d.x >= 0.0 && d.y >= 0.0).map(|d| (((d.y / (cell + 3.0)) as usize).min(n - 1), ((d.x / (cell + 3.0)) as usize).min(n - 1)));
                    let (hr, hc) = hover.unwrap_or((0, 0));
                    p.text(pos2(r.left() + 10.0, r.top() + 16.0), Align2::LEFT_CENTER, format!("{} × {}", hc + 1, hr + 1), ui_bold(s), t.fg);
                    for i in 0..n {
                        for j in 0..n {
                            let rr = Rect::from_min_size(origin + vec2(j as f32 * (cell + 3.0), i as f32 * (cell + 3.0)), vec2(cell, cell));
                            let on = hover.is_some() && i <= hr && j <= hc;
                            p.rect_filled(rr, 3.0, if on { alpha(t.accent, 0.5) } else { t.bg });
                            p.rect_stroke(rr, 3.0, Stroke::new(1.0, if on { t.accent } else { t.border }), StrokeKind::Inside);
                        }
                    }
                    let grid = Rect::from_min_size(origin, vec2(n as f32 * (cell + 3.0), n as f32 * (cell + 3.0)));
                    let resp = ui.interact(grid, Id::unique("note-table-grid"), Sense::CLICK);
                    if resp.clicked() && hover.is_some() {
                        chosen = Some(Cmd::Table(hr + 1, hc + 1));
                    }
                }
            }
        });
        let popup_rect = area.response.rect;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
                if !popup_rect.contains(pp) && !anchor.contains(pp) {
                    close = true;
                }
            }
        }
        if let Some(c) = chosen {
            nv.pop = None;
            self.note_cmd_on(nv, c);
        } else if close {
            nv.pop = None;
        }
    }

    /// Una orden de la cinta o del menú sobre la nota.
    pub fn note_cmd_on(&mut self, nv: &mut NoteView, cmd: Cmd) {
        match cmd {
            Cmd::Copy | Cmd::Cut => {
                let frag = nv.selected_fragment();
                if frag.is_empty() {
                    return;
                }
                let plain = frag.iter().map(Block::plain).collect::<Vec<_>>().join("\n");
                self.ctx.copy_text(plain.clone());
                self.note_clip = Some((plain, frag, nv.path.parent().map(Path::to_path_buf).unwrap_or_default()));
                if matches!(cmd, Cmd::Cut) {
                    nv.snapshot(0);
                    nv.delete_sel();
                    nv.changed();
                }
            }
            Cmd::Paste => {
                let text = crate::sys::clip_text();
                self.note_paste(nv, text);
            }
            Cmd::AskLink => {
                let current = nv.page.para(nv.cur).and_then(|p| p.link_at(nv.cur.c.saturating_sub(1)).or_else(|| p.link_at(nv.cur.c))).unwrap_or_default();
                self.dialog = Some(crate::dialogs::Dialog::prompt(&tr("Dirección del vínculo"), current, crate::dialogs::PromptKind::NoteLink));
            }
            Cmd::AskImage => {
                let dir = crate::sys::home().map(|h| if h.join("Imágenes").is_dir() { h.join("Imágenes") } else if h.join("Pictures").is_dir() { h.join("Pictures") } else { h }).unwrap_or_default();
                self.dialog = Some(crate::dialogs::Dialog::file(crate::dialogs::FileMode::Image, dir, String::new()));
            }
            Cmd::ImageFile(p) => {
                if let Some(rel) = self.note_store_image(nv, &p) {
                    nv.insert_image(rel);
                }
            }
            Cmd::OpenImage => {
                if let Some(Block::Image(im)) = nv.page.blocks.get(nv.cur.b) {
                    let base = nv.path.parent().map(Path::to_path_buf).unwrap_or_default();
                    self.actions.push(Action::OpenPath(base.join(&im.src)));
                }
            }
            other => nv.apply(other),
        }
    }

    /// Copia una imagen junto a las notas (en `imagenes/`) y da su ruta relativa.
    fn note_store_image(&mut self, nv: &NoteView, from: &Path) -> Option<String> {
        let base = nv.path.parent()?.to_path_buf();
        let dir = base.join("imagenes");
        let _ = std::fs::create_dir_all(&dir);
        let name = from.file_name()?.to_string_lossy().replace(' ', "-");
        let mut to = dir.join(&name);
        let mut k = 1;
        while to.exists() && std::fs::read(&to).ok() != std::fs::read(from).ok() {
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = Path::new(&name).extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            to = dir.join(format!("{stem}-{k}.{ext}"));
            k += 1;
        }
        if !to.exists() && std::fs::copy(from, &to).is_err() {
            self.say(format!("{} {}", tr("No se pudo copiar la imagen"), from.display()), true);
            return None;
        }
        Some(format!("imagenes/{}", to.file_name()?.to_string_lossy()))
    }

    /// Pegar: de Cid mismo (con su formato), una imagen, HTML (tablas, enlaces,
    /// negritas...), una tabla de una hoja de cálculo, una dirección o texto.
    fn note_paste(&mut self, nv: &mut NoteView, text: Option<String>) {
        let text = text.map(|s| if s.contains('\r') { crate::cliphist::line_endings(&s).into_owned() } else { s });
        let types = if self.clips.replaying { vec![] } else { crate::notes::clip_types() };
        // Lo copiado en una nota de Cid: tal cual, con su formato.
        let clip = self.note_clip.clone();
        if let (Some(t), Some((plain, frag, from))) = (&text, &clip) {
            if t == plain {
                let mut frag = frag.clone();
                // Las imágenes de otra carpeta, con su ruta desde aquí.
                let here = nv.path.parent().map(Path::to_path_buf).unwrap_or_default();
                if from != &here {
                    for b in &mut frag {
                        if let Block::Image(im) = b {
                            if let Some(rel) = self.note_store_image(nv, &from.join(&im.src)) {
                                im.src = rel;
                            }
                        }
                    }
                }
                nv.insert_fragment(frag);
                return;
            }
        }
        let has_html = types.iter().any(|t| t == "text/html");
        let html_text = if has_html { crate::notes::clip("text/html").map(|h| String::from_utf8_lossy(&h).into_owned()) } else { None };
        // Una imagen (sola, o lo que copia un navegador con «Copiar imagen»).
        if let Some(mime) = types.iter().find(|t| t.starts_with("image/")).cloned() {
            let html_is_img = html_text.as_ref().is_some_and(|h| h.to_lowercase().contains("<img") && html::fragment_from_html(h).iter().all(|b| matches!(b, Block::Image(_))));
            if !text.as_ref().is_some_and(|t| t.contains('\n')) && (text.is_none() || html_is_img || !types.iter().any(|t| t.starts_with("text/"))) {
                if let Some(bytes) = crate::notes::clip(&mime) {
                    let ext = match mime.as_str() {
                        "image/jpeg" | "image/jpg" => "jpg",
                        "image/gif" => "gif",
                        "image/webp" => "webp",
                        "image/bmp" => "bmp",
                        _ => "png",
                    };
                    let dir = nv.path.parent().map(|p| p.join("imagenes")).unwrap_or_default();
                    let _ = std::fs::create_dir_all(&dir);
                    let stamp = crate::notes::stamp();
                    let mut file = dir.join(format!("img-{stamp}.{ext}"));
                    let mut k = 1;
                    while file.exists() {
                        file = dir.join(format!("img-{stamp}-{k}.{ext}"));
                        k += 1;
                    }
                    if std::fs::write(&file, bytes).is_ok() {
                        nv.insert_image(format!("imagenes/{}", file.file_name().unwrap().to_string_lossy()));
                        return;
                    }
                }
            }
        }
        // HTML: con su formato.
        if let Some(h) = html_text {
            let mut frag = html::fragment_from_html(&h);
            if let Some(t) = text.as_deref().filter(|t| t.contains('\n')) {
                let plain = frag.iter().map(Block::plain).collect::<Vec<_>>().join("\n");
                if !crate::cliphist::covers_lines(t, &plain) {
                    frag.clear();
                }
            }
            // Las imágenes de la web: se descargan si se puede; si no, se quitan.
            let mut keep = Vec::new();
            for b in frag.drain(..) {
                if let Block::Image(im) = &b {
                    if let Some(rel) = self.note_fetch_image(nv, &im.src) {
                        keep.push(Block::Image(Image { src: rel, w: im.w }));
                    }
                    continue;
                }
                keep.push(b);
            }
            if !keep.is_empty() {
                nv.insert_fragment(keep);
                return;
            }
        }
        let Some(text) = text else { return };
        // Una tabla de una hoja de cálculo (texto con tabuladores).
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() >= 2 && lines.iter().all(|l| l.contains('\t')) {
            let rows: Vec<Vec<Para>> = lines.iter().map(|l| l.trim_end_matches('\r').split('\t').map(|c| Para::with_text(Kind::P, c.trim(), Style::default())).collect()).collect();
            let mut tb = Table { rows };
            tb.fix();
            nv.insert_fragment(vec![Block::Table(tb), Block::Text(Para::new(Kind::P))]);
            return;
        }
        // Una dirección: un enlace (sobre lo elegido, si lo hay).
        if !text.contains('\n') && crate::notes::is_url(&text) {
            nv.apply(Cmd::SetLink(text.trim().to_string()));
            return;
        }
        // Texto: cada línea, un párrafo.
        let st = nv.typing_style();
        let paras: Vec<Block> = text.split('\n').map(|l| Block::Text(Para::with_text(Kind::P, l, st.clone()))).collect();
        nv.insert_fragment(paras);
    }

    /// Una imagen pegada de una web: se baja con curl (o se copia si es local).
    fn note_fetch_image(&mut self, nv: &NoteView, src: &str) -> Option<String> {
        if let Some(p) = crate::sys::path_of_url(src) {
            return self.note_store_image(nv, &p);
        }
        if !(src.starts_with("http://") || src.starts_with("https://")) {
            return None;
        }
        let dir = nv.path.parent()?.join("imagenes");
        let _ = std::fs::create_dir_all(&dir);
        let ext = src.rsplit('.').next().map(|e| e.split(['?', '#']).next().unwrap_or("").to_lowercase()).filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")).unwrap_or_else(|| "png".into());
        // Dos imágenes bajadas en el mismo segundo no comparten fichero.
        let stamp = crate::notes::stamp();
        let mut file = dir.join(format!("img-{stamp}.{ext}"));
        let mut k = 1;
        while file.exists() {
            file = dir.join(format!("img-{stamp}-{k}.{ext}"));
            k += 1;
        }
        // -g: los corchetes y llaves de la dirección no son rangos para curl
        // (una dirección con «[1-99999999]» pediría millones de ficheros).
        let ok = crate::sys::command("curl")
            .args(["-fsSLg", "--proto", "=http,https", "--proto-redir", "=http,https", "--max-filesize", "33554432", "--max-time", "8", "-o"])
            .arg(&file)
            .arg("--")
            .arg(src)
            .status()
            .is_ok_and(|s| s.success());
        if !ok || image::open(&file).is_err() {
            let _ = std::fs::remove_file(&file);
            return None;
        }
        Some(format!("imagenes/{}", file.file_name()?.to_string_lossy()))
    }

    /// Carga las tipografías del sistema que usan las notas.
    pub fn want_note_fonts(&mut self, ctx: &egui::Context, names: Vec<String>) {
        let mut changed = false;
        for n in names {
            if !self.note_fonts.contains(&n) {
                self.note_fonts.push(n);
                changed = true;
            }
        }
        if changed {
            self.note_font_italic = crate::fonts::install(ctx, &self.settings.font, &self.settings.ui_font, &self.note_fonts);
            ctx.request_repaint();
        }
    }
}

fn pretty_date(s: &str) -> String {
    let Some((d, h)) = s.split_once(' ') else { return s.to_string() };
    let Some((y, m, dd)) = crate::agenda::ymd(d) else { return s.to_string() };
    let wd = crate::agenda::weekday(y, m, dd) as usize;
    const W: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
    const M: [&str; 12] = ["Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre"];
    format!("{} {dd} {} {} {} {y}   {h}", tr(W[wd]), tr("de"), tr(M[(m - 1).clamp(0, 11) as usize]).to_lowercase(), tr("de"))
}

/// La selección de un texto (párrafo o celda) de la página.
#[allow(clippy::too_many_arguments)]
fn paint_sel(p: &egui::Painter, g: &Galley, origin: Pos2, b: usize, cell: Option<(usize, usize)>, len: usize, sa: Pos, sb: Pos, col: Color32) {
    if sa == sb {
        return;
    }
    let me = Pos { b, cell, c: 0 };
    // ¿Qué parte de este texto está elegida?
    let (s, e) = if sa.b == sb.b && sa.cell.is_some() {
        if sa.cell != cell || sa.b != b {
            return;
        }
        (sa.c, sb.c)
    } else if cell.is_some() {
        if sa.b < b && b < sb.b || sa.b == b && sa.c == 0 && sa.cell.is_none() || sb.b == b && sb.c >= 1 && sb.cell.is_none() {
            (0, len)
        } else {
            return;
        }
    } else {
        if me.b < sa.b || me.b > sb.b {
            return;
        }
        let s = if sa.b == b { sa.c } else { 0 };
        let e = if sb.b == b { sb.c } else { len };
        (s, e)
    };
    let whole_line = e >= len && sb.b > b;
    let mut idx = 0;
    for row in &g.rows {
        let n = row.char_count_excluding_newline().0;
        let rs = idx;
        let re = idx + n;
        idx += row.char_count_including_newline().0;
        let a = s.max(rs);
        let z = e.min(re);
        if a > z || (a == z && !(whole_line && z == re)) {
            continue;
        }
        let xa = g.pos_from_cursor(cc(g, a, true)).left();
        let xz = g.pos_from_cursor(cc(g, z, false)).left() + if whole_line && z == re { 6.0 } else { 0.0 };
        let r = Rect::from_min_max(pos2(origin.x + xa, origin.y + row.min_y()), pos2(origin.x + xz, origin.y + row.max_y()));
        p.rect_filled(r, 2.0, col);
    }
}

/// Lo encontrado con Buscar en este texto (párrafo o celda): lo actual, más fuerte.
/// `finds`: dónde empieza cada coincidencia, dónde acaba y si es la actual, en orden.
#[allow(clippy::too_many_arguments)]
fn paint_finds(p: &egui::Painter, g: &Galley, origin: Pos2, b: usize, cell: Option<(usize, usize)>, len: usize, finds: &[(Pos, usize, bool)], t: &Theme) {
    let from = finds.partition_point(|f| f.0.b < b);
    for (at, end, cur) in finds[from..].iter().take_while(|f| f.0.b == b) {
        if at.cell == cell {
            paint_sel(p, g, origin, b, cell, len, *at, Pos { c: *end, ..*at }, alpha(t.warn, if *cur { 0.75 } else { 0.35 }));
        }
    }
}

fn note_menu(nv: &NoteView, at: Pos2) -> crate::dialogs::Menu {
    use crate::dialogs::{Menu, MenuItem};
    let c = |cmd: Cmd| Action::NoteCmd(cmd);
    let sel = nv.has_sel();
    let mut items = vec![
        MenuItem::new("Cortar", "Ctrl+X", c(Cmd::Cut)).enabled(sel),
        MenuItem::new("Copiar", "Ctrl+C", c(Cmd::Copy)).enabled(sel),
        MenuItem::new("Pegar", "Ctrl+V", c(Cmd::Paste)),
    ];
    let link = nv.page.para(nv.cur).and_then(|p| p.link_at(nv.cur.c).or_else(|| p.link_at(nv.cur.c.saturating_sub(1))));
    match link {
        Some(url) => {
            items.push(MenuItem::new("Abrir el vínculo", "", Action::OpenLink(url)).sep());
            items.push(MenuItem::new("Cambiar el vínculo…", "Ctrl+K", c(Cmd::AskLink)));
            items.push(MenuItem::new("Quitar el vínculo", "", c(Cmd::Unlink)));
        }
        None => items.push(MenuItem::new("Vínculo…", "Ctrl+K", c(Cmd::AskLink)).sep()),
    }
    if nv.cur.cell.is_some() {
        items.push(MenuItem::sub(
            "Tabla",
            vec![
                MenuItem::new("Insertar una fila encima", "", c(Cmd::RowAbove)),
                MenuItem::new("Insertar una fila debajo", "", c(Cmd::RowBelow)),
                MenuItem::new("Insertar una columna a la izquierda", "", c(Cmd::ColLeft)).sep(),
                MenuItem::new("Insertar una columna a la derecha", "", c(Cmd::ColRight)),
                MenuItem::new("Borrar la fila", "", c(Cmd::DelRow)).sep(),
                MenuItem::new("Borrar la columna", "", c(Cmd::DelCol)),
                MenuItem::new("Borrar la tabla", "", c(Cmd::DelTable)),
            ],
        ));
        if let Some(last) = items.last_mut() {
            last.sep = true;
        }
    }
    if matches!(nv.page.blocks.get(nv.cur.b), Some(Block::Image(_))) {
        items.push(MenuItem::new("Abrir la imagen", "", c(Cmd::OpenImage)).sep());
        items.push(MenuItem::new("Tamaño original", "", c(Cmd::ImageNatural)));
        items.push(MenuItem::new("Borrar la imagen", "", c(Cmd::DelImage)));
    }
    items.push(MenuItem::new("Quitar el formato", "", c(Cmd::ClearFormat)).sep());
    items.push(MenuItem::new("Elegir todo", "Ctrl+A", c(Cmd::SelectAll)));
    Menu::new(at, items)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Buscar en una nota (párrafos y celdas), sus títulos para Navegar, y
    /// reemplazar sin perder el formato y deshaciéndolo de una vez.
    #[test]
    fn search_outline_and_replace_in_a_note() {
        let mut nv = NoteView::open(Path::new("no-existe/nota.html"));
        let bold = Style { b: true, ..Style::default() };
        let cell = Pos { b: 3, cell: Some((0, 0)), c: 0 };
        nv.page = Page {
            created: String::new(),
            blocks: vec![
                Block::Text(Para::with_text(Kind::Title, "Compras", Style::default())),
                Block::Text(Para::with_text(Kind::H1, "Lista de pan", Style::default())),
                Block::Text(Para::with_text(Kind::P, "Pan y más pan", bold.clone())),
                Block::Table(Table { rows: vec![vec![Para::with_text(Kind::P, "pan", Style::default()), Para::new(Kind::P)]] }),
                Block::Text(Para::with_text(Kind::H3, "Otro", Style::default())),
            ],
        };
        let spots = nv.texts();
        assert_eq!(spots.len(), 6);
        let ms = crate::search::find_in(spots.iter().map(|s| s.1.chars()), "pan", true);
        let at: Vec<(Pos, usize)> = ms.iter().map(|m| (Pos { c: m.start, ..spots[m.line].0 }, m.end)).collect();
        assert_eq!(at, vec![(Pos::new(1, 9), 12), (Pos::new(2, 0), 3), (Pos::new(2, 10), 13), (cell, 3)]);
        // En orden de la página: sirve para saber cuáles quedan antes del cursor.
        assert!(at.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(nv.headings(), vec![(0, "Compras".to_string(), 0), (1, "Lista de pan".to_string(), 1), (4, "Otro".to_string(), 3)]);
        let spans: Vec<(Pos, usize, String)> = at.iter().map(|(p, e)| (*p, *e, "queso".to_string())).collect();
        nv.replace_spans(&spans);
        assert_eq!(nv.page.para(Pos::new(2, 0)).unwrap().runs, vec![Run { text: "queso y más queso".into(), st: bold.clone() }]);
        assert_eq!(nv.page.para(Pos::new(1, 0)).unwrap().text(), "Lista de queso");
        assert_eq!(nv.page.para(cell).unwrap().text(), "queso");
        nv.apply(Cmd::Undo);
        assert_eq!(nv.page.para(Pos::new(2, 0)).unwrap().text(), "Pan y más pan");
        assert_eq!(nv.page.para(cell).unwrap().text(), "pan");
        // Ir a una coincidencia la elige.
        nv.show(Pos::new(2, 10), Pos::new(2, 13), false);
        assert_eq!(nv.selection(), (Pos::new(2, 10), Pos::new(2, 13)));
    }

    /// Con zoom crece toda la página, y lo que estaba en el centro de la
    /// vista sigue ahí; al volver, la página está donde estaba.
    #[test]
    fn zoom_scales_the_page_and_keeps_the_place() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let theme = crate::theme::builtin().remove(0);
        let mut nv = NoteView::open(Path::new("no-existe/nota.html"));
        let mut blocks = vec![Block::Text(Para::with_text(Kind::Title, "Zoom", Style::default()))];
        for i in 0..60 {
            let kind = if i % 5 == 0 { Kind::H2 } else { Kind::P };
            blocks.push(Block::Text(Para::with_text(kind, &format!("Párrafo {i} con algo de texto"), Style::default())));
        }
        nv.page = Page { created: String::new(), blocks };
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 600.0));
        let (have, italic) = (HashSet::new(), HashMap::new());
        let run = |nv: &mut NoteView, zoom: Option<f32>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(area), ..Default::default() }, |ui| {
                let mut fc = FontCtx { have: &have, italic_real: &italic, want: vec![] };
                if let Some(z) = zoom {
                    nv.rezoom(ui, area, &theme, &mut fc, z, 300.0);
                }
                nv.layout(ui, area, &theme, &mut fc);
            });
            out.textures_delta.clear();
        };
        nv.scroll = 800.0;
        run(&mut nv, None);
        let (row_h, before) = (nv.texts[5].galley.rect.height(), nv.spot(300.0).unwrap());
        run(&mut nv, Some(2.0));
        assert_eq!(nv.zoom(), 2.0);
        let ratio = nv.texts[5].galley.rect.height() / row_h;
        assert!((ratio - 2.0).abs() < 0.15, "la letra: ×{ratio}");
        let now = nv.spot(300.0).unwrap();
        assert_eq!(now.b, before.b);
        assert!((now.t - before.t).abs() < 0.05, "{now:?} en vez de {before:?}");
        run(&mut nv, Some(1.0));
        assert!((nv.scroll - 800.0).abs() < 3.0, "{}", nv.scroll);
    }
}
