//! El modo Vim del editor (Ajustes → Editor → Teclado: Normal o Vim).
//!
//! Va delante de `editor::handle_event`: en el modo Insertar deja pasar casi
//! todo (Esc vuelve al Normal) y en los modos Normal y Visual las teclas son
//! órdenes. Lo tecleado de una orden se guarda en `pending` y se vuelve a
//! leer entero con cada tecla, como hace Vim: `[cuenta] orden` o
//! `[cuenta] operador [cuenta] movimiento`. Tiene los movimientos de siempre
//! (h j k l, w b e, 0 ^ $, gg G, f t, %, { }, n N * #), los operadores (d c
//! y > < gu gU g~) con los objetos de texto (iw aw i" a" i( a( i{ …), los
//! modos Visual y Visual de líneas, el registro (que va también al
//! portapapeles), repetir con «.», buscar con / y ?, y la línea de órdenes
//! (:w, :q, :wq, :x, :q!, :N, :s///, :%s///, :vs…).

use crate::app::Action;
use crate::doc::Doc;
use egui::{Event, Key};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Replace,
    Visual,
    VisualLine,
}

impl Mode {
    /// Cómo se llama abajo, en la barra.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERTAR",
            Mode::Replace => "REEMPLAZAR",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LÍNEA",
        }
    }
}

/// Lo que ha hecho con un evento.
#[derive(Default)]
pub struct Out {
    /// Que lo trate el editor como siempre.
    pub pass: bool,
    /// Se ha cambiado el texto.
    pub typed: bool,
    pub actions: Vec<Action>,
    /// Lo copiado (y, d, c): va también al portapapeles.
    pub copy: Option<String>,
}

#[derive(Default)]
pub struct Vim {
    pub mode: Mode,
    /// Lo tecleado de la orden que aún no está completa (se ve abajo).
    pub pending: String,
    /// La línea de abajo mientras se escribe: «:…», «/…» o «?…».
    pub cmd: Option<String>,
    /// Un aviso (orden desconocida, no se encuentra…), hasta la próxima tecla.
    pub msg: Option<String>,
    reg: String,
    reg_line: bool,
    search: Option<(String, bool)>,
    find: Option<(char, bool, bool)>,
    want: Option<usize>,
    vstart: usize,
    vcur: usize,
    /// Las líneas de lo elegido al pasar a «:» desde el modo Visual.
    vlines: Option<(usize, usize)>,
    /// Los eventos de la orden en curso y los de la última que cambió algo («.»).
    rec: Vec<Event>,
    dot: Vec<Event>,
    /// La orden en curso cambia el texto (y se repite con «.»).
    changing: bool,
    replaying: bool,
}

/// Cómo cuenta el final de un movimiento con un operador.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Excl,
    Incl,
    Line,
}

enum Step {
    More,
    Bad,
    Go(usize, Kind),
}

// Las teclas que no son letras, como caracteres de control (los de Vim).
const ESC: char = '\x1b';
const ENTER: char = '\r';
const BS: char = '\x08';
const DEL: char = '\x7f';
const C_R: char = '\x12';
const C_D: char = '\x04';
const C_U: char = '\x15';
const C_F: char = '\x06';
const C_B: char = '\x02';
const C_A: char = '\x01';
const C_X: char = '\x18';
const LEFT: char = '\u{e000}';
const RIGHT: char = '\u{e001}';
const UP: char = '\u{e002}';
const DOWN: char = '\u{e003}';
const HOME: char = '\u{e004}';
const END: char = '\u{e005}';
const PGUP: char = '\u{e006}';
const PGDN: char = '\u{e007}';

fn cls(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl Vim {
    pub fn reset(&mut self) {
        let (reg, line, search) = (std::mem::take(&mut self.reg), self.reg_line, self.search.take());
        *self = Vim { reg, reg_line: line, search, ..Default::default() };
    }

    /// El cursor se dibuja como un bloque (Normal y Reemplazar).
    pub fn block_caret(&self) -> bool {
        self.cmd.is_none() && matches!(self.mode, Mode::Normal | Mode::Replace)
    }

    /// Lo que se ve abajo a la derecha del modo: la línea de órdenes, un aviso
    /// o lo tecleado de la orden a medias.
    pub fn status(&self) -> String {
        if let Some(c) = &self.cmd {
            return format!("{c}▏");
        }
        if let Some(m) = &self.msg {
            return m.clone();
        }
        self.pending.chars().filter(|c| !c.is_control() && (*c as u32) < 0xe000).collect()
    }

    pub fn handle(&mut self, doc: &mut Doc, ev: &Event, ctx: &egui::Context, page: usize, idx: usize) -> Out {
        let mut out = Out::default();
        // Con varios cursores, como siempre; Esc los quita.
        if doc.multi() {
            if matches!(ev, Event::Key { key: Key::Escape, pressed: true, .. }) {
                doc.single_cursor();
                self.mode = Mode::Normal;
                self.clamp(doc);
            } else {
                out.pass = true;
            }
            return out;
        }
        if self.cmd.is_some() {
            self.cmdline(doc, ev, page, idx, &mut out);
            return out;
        }
        match self.mode {
            Mode::Insert | Mode::Replace => {
                let esc = matches!(ev, Event::Key { key: Key::Escape, pressed: true, .. } | Event::Key { key: Key::OpenBracket, pressed: true, modifiers: egui::Modifiers { ctrl: true, .. }, .. });
                if !self.replaying && self.changing {
                    self.rec.push(ev.clone());
                }
                if esc {
                    self.mode = Mode::Normal;
                    let (line, col) = doc.buf.line_col(doc.caret);
                    if col > 0 {
                        doc.set_caret(doc.buf.line_start(line) + col - 1, false);
                    }
                    doc.buf.break_group();
                    self.end_change();
                    return out;
                }
                if self.mode == Mode::Replace {
                    match ev {
                        Event::Text(s) if !s.chars().any(|c| c.is_control()) => {
                            for c in s.chars() {
                                let p = doc.caret;
                                let end = if doc.buf.char_at(p).is_some_and(|x| x != '\n') { p + 1 } else { p };
                                doc.replace_range(p, end, &c.to_string());
                            }
                            out.typed = true;
                            return out;
                        }
                        Event::Key { key: Key::Backspace, pressed: true, .. } => {
                            doc.set_caret(doc.caret.saturating_sub(1), false);
                            return out;
                        }
                        _ => {}
                    }
                }
                if self.replaying {
                    out.typed = crate::editor::handle_event(doc, ev, ctx, page);
                } else {
                    out.pass = true;
                }
                return out;
            }
            _ => {}
        }
        // Normal y Visual: las teclas son órdenes.
        if !self.replaying {
            if self.pending.is_empty() {
                self.rec.clear();
                self.changing = false;
            }
            self.rec.push(ev.clone());
        }
        let tok = match ev {
            Event::Text(s) => {
                let chars: Vec<char> = s.chars().filter(|c| !c.is_control()).collect();
                if chars.is_empty() {
                    return out;
                }
                for c in chars {
                    self.feed(doc, ev, c, ctx, page, idx, &mut out);
                }
                return out;
            }
            Event::Key { key, pressed: true, modifiers: m, .. } => {
                let ctrl = m.ctrl || m.command;
                match key {
                    Key::Escape => ESC,
                    Key::OpenBracket if ctrl => ESC,
                    Key::R if ctrl => C_R,
                    Key::D if ctrl => C_D,
                    Key::U if ctrl => C_U,
                    Key::F if ctrl && !m.shift => C_F,
                    Key::B if ctrl && !m.shift => C_B,
                    Key::A if ctrl && !m.shift => C_A,
                    Key::X if ctrl && !m.shift => C_X,
                    _ if ctrl || m.alt => {
                        // Los atajos de Cid (Ctrl+S, Ctrl+Z…), como siempre.
                        out.pass = true;
                        return out;
                    }
                    Key::Enter => ENTER,
                    Key::Backspace => BS,
                    Key::Delete => DEL,
                    Key::ArrowLeft => LEFT,
                    Key::ArrowRight => RIGHT,
                    Key::ArrowUp => UP,
                    Key::ArrowDown => DOWN,
                    Key::Home => HOME,
                    Key::End => END,
                    Key::PageUp => PGUP,
                    Key::PageDown => PGDN,
                    // Las letras llegan también como texto: se hacen con él.
                    _ => return out,
                }
            }
            Event::Copy => {
                if let Some(s) = doc.selected_text() {
                    ctx.copy_text(s);
                }
                return out;
            }
            Event::Paste(_) | Event::Cut => {
                // En Visual, lo pegado (o cortado) sustituye a lo elegido y se
                // vuelve al modo Normal: lo elegido ya no existe.
                if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
                    out.typed = crate::editor::handle_event(doc, ev, ctx, page);
                    self.mode = Mode::Normal;
                    self.pending.clear();
                    self.clamp(doc);
                } else {
                    out.pass = true;
                }
                return out;
            }
            _ => return out,
        };
        self.feed(doc, ev, tok, ctx, page, idx, &mut out);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn feed(&mut self, doc: &mut Doc, ev: &Event, c: char, ctx: &egui::Context, page: usize, idx: usize, out: &mut Out) {
        self.msg = None;
        let _ = ev;
        if c == ESC {
            self.pending.clear();
            if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
                self.mode = Mode::Normal;
                doc.set_caret(self.vcur, false);
                self.clamp(doc);
            }
            return;
        }
        self.pending.push(c);
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        let before = doc.buf.version();
        let r = if visual { self.visual_cmd(doc, page, out) } else { self.normal_cmd(doc, ctx, page, idx, out) };
        match r {
            Some(true) => {
                self.pending.clear();
                if doc.buf.version() != before {
                    out.typed = true;
                }
                if matches!(self.mode, Mode::Normal) {
                    self.clamp(doc);
                    self.end_change();
                } else if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
                    self.show_visual(doc);
                }
            }
            Some(false) => {
                self.pending.clear();
            }
            None => {}
        }
    }

    /// Acaba la orden: si cambió algo, es la que repite «.».
    fn end_change(&mut self) {
        if self.changing && !self.replaying {
            self.dot = std::mem::take(&mut self.rec);
        }
        self.changing = false;
    }

    /// En el modo Normal el cursor no se queda detrás del último carácter.
    fn clamp(&self, doc: &mut Doc) {
        let (line, col) = doc.buf.line_col(doc.caret);
        let len = doc.buf.line_len(line);
        if len > 0 && col >= len {
            let want = doc.want_col;
            doc.set_caret(doc.buf.line_start(line) + len - 1, false);
            doc.want_col = want;
        }
    }

    fn go(&mut self, doc: &mut Doc, pos: usize) {
        doc.set_caret(pos, false);
        doc.want_col = self.want;
    }

    /// Lo elegido en el modo Visual, en el editor.
    fn show_visual(&mut self, doc: &mut Doc) {
        // Por si el texto ha cambiado por debajo (la IA, otro programa…).
        let n = doc.buf.len_chars();
        self.vstart = self.vstart.min(n);
        self.vcur = self.vcur.min(n);
        let (a, b) = (self.vstart.min(self.vcur), self.vstart.max(self.vcur));
        if self.mode == Mode::VisualLine {
            let (la, lb) = (doc.buf.line_of(a), doc.buf.line_of(b));
            let (s, e) = (doc.buf.line_start(la), doc.buf.line_end(lb));
            if self.vcur >= self.vstart {
                doc.anchor = s;
                doc.caret = e;
            } else {
                doc.anchor = e;
                doc.caret = s;
            }
        } else {
            let n = doc.buf.len_chars();
            if self.vcur >= self.vstart {
                doc.anchor = a;
                doc.caret = (b + 1).min(n);
            } else {
                doc.anchor = (b + 1).min(n);
                doc.caret = a;
            }
        }
        doc.reveal = true;
    }

    fn first_nonblank(doc: &Doc, line: usize) -> usize {
        let ls = doc.buf.line_start(line);
        let t = doc.buf.line_text(line);
        ls + t.chars().take_while(|c| *c == ' ' || *c == '\t').count()
    }

    // ---- leer la orden ------------------------------------------------------

    /// Some(true): hecha; Some(false): no vale; None: falta algo.
    fn normal_cmd(&mut self, doc: &mut Doc, ctx: &egui::Context, page: usize, idx: usize, out: &mut Out) -> Option<bool> {
        let cs: Vec<char> = self.pending.chars().collect();
        let (n1, mut i) = count(&cs, 0);
        let c = *cs.get(i)?;
        i += 1;
        let cnt = n1.unwrap_or(1);
        let pos = doc.caret;
        let line = doc.buf.line_of(pos);
        // Los operadores.
        let op = match c {
            'd' | 'c' | 'y' | '>' | '<' => Some(c.to_string()),
            'g' => match cs.get(i) {
                None => return None,
                Some('u' | 'U' | '~') => {
                    i += 1;
                    Some(format!("g{}", cs[i - 1]))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(op) = op {
            let (n2, j) = count(&cs, i);
            i = j;
            let total = cnt * n2.unwrap_or(1);
            let m = *cs.get(i)?;
            // dd, cc, yy, >>, <<, guu, gUU, g~~ (y gugu…): líneas enteras.
            let last = op.chars().last().unwrap();
            if m == last || (op.starts_with('g') && m == 'g' && cs.get(i + 1) == Some(&last)) {
                if m == 'g' && cs.get(i + 1).is_none() {
                    return None;
                }
                let l2 = (line + total - 1).min(doc.buf.len_lines() - 1);
                self.apply(doc, &op, doc.buf.line_start(line), doc.buf.line_start(l2), Kind::Line, out);
                return Some(true);
            }
            // Los objetos de texto.
            if m == 'i' || m == 'a' {
                let o = *cs.get(i + 1)?;
                let Some((a, b)) = text_object(doc, pos, m == 'a', o) else { return Some(false) };
                self.apply(doc, &op, a, b, Kind::Excl, out);
                return Some(true);
            }
            let mut step = self.motion(doc, &cs, i, total, page, true);
            // cw es como ce (si está sobre una palabra).
            if op == "c" && matches!(m, 'w' | 'W') && doc.buf.char_at(pos).is_some_and(|x| !x.is_whitespace()) {
                step = self.motion(doc, &['e'], 0, total, page, true).map_kind(|to, _| (to, Kind::Incl));
            }
            match step {
                Step::More => return None,
                Step::Bad => return Some(false),
                Step::Go(mut to, kind) => {
                    // dw al final de la línea no se lleva el salto.
                    if matches!(m, 'w' | 'W') && doc.buf.line_of(to) > line {
                        let le = doc.buf.line_end(line);
                        if pos < le {
                            to = le;
                        }
                    }
                    self.apply(doc, &op, pos, to, kind, out);
                    return Some(true);
                }
            }
        }
        // Las órdenes de una tecla (o dos).
        match c {
            'i' | 'a' | 'I' | 'A' | 'o' | 'O' => {
                self.changing = true;
                doc.buf.break_group();
                match c {
                    'a' if doc.buf.line_len(line) > 0 => doc.set_caret(pos + 1, false),
                    'I' => doc.set_caret(Self::first_nonblank(doc, line), false),
                    'A' => doc.set_caret(doc.buf.line_end(line), false),
                    'o' => {
                        doc.set_caret(doc.buf.line_end(line), false);
                        doc.newline();
                    }
                    'O' => {
                        let ls = doc.buf.line_start(line);
                        let ind: String = doc.buf.line_text(line).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                        doc.replace_range(ls, ls, &format!("{ind}\n"));
                        doc.set_caret(ls + ind.chars().count(), false);
                    }
                    _ => {}
                }
                self.mode = Mode::Insert;
                Some(true)
            }
            'v' | 'V' => {
                self.mode = if c == 'v' { Mode::Visual } else { Mode::VisualLine };
                self.vstart = pos;
                self.vcur = pos;
                self.show_visual(doc);
                Some(true)
            }
            'x' | DEL | 'X' | 's' => {
                let (ls, le) = (doc.buf.line_start(line), doc.buf.line_end(line));
                let (a, b) = if c == 'X' { (pos.saturating_sub(cnt).max(ls), pos) } else { (pos, (pos + cnt).min(le)) };
                if a == b && c != 's' {
                    return Some(false);
                }
                self.apply(doc, if c == 's' { "c" } else { "d" }, a, b, Kind::Excl, out);
                Some(true)
            }
            'D' | 'C' | 'Y' => {
                if c == 'Y' {
                    let l2 = (line + cnt - 1).min(doc.buf.len_lines() - 1);
                    self.apply(doc, "y", doc.buf.line_start(line), doc.buf.line_start(l2), Kind::Line, out);
                } else {
                    let l2 = (line + cnt - 1).min(doc.buf.len_lines() - 1);
                    self.apply(doc, if c == 'D' { "d" } else { "c" }, pos, doc.buf.line_end(l2), Kind::Excl, out);
                }
                Some(true)
            }
            'S' => {
                let l2 = (line + cnt - 1).min(doc.buf.len_lines() - 1);
                self.apply(doc, "c", doc.buf.line_start(line), doc.buf.line_start(l2), Kind::Line, out);
                Some(true)
            }
            'p' | 'P' => {
                self.put(doc, c == 'p', cnt);
                Some(true)
            }
            'r' => {
                let r = *cs.get(i)?;
                let le = doc.buf.line_end(line);
                if pos + cnt > le {
                    return Some(false);
                }
                self.changing = true;
                doc.buf.break_group();
                let with = if r == ENTER { "\n".to_string() } else { r.to_string().repeat(cnt) };
                doc.replace_range(pos, pos + cnt, &with);
                doc.buf.break_group();
                doc.set_caret(if r == ENTER { doc.caret } else { pos + cnt - 1 }, false);
                Some(true)
            }
            'R' => {
                self.changing = true;
                doc.buf.break_group();
                self.mode = Mode::Replace;
                Some(true)
            }
            'J' => {
                self.join(doc, line, cnt.max(2) - 1, true);
                Some(true)
            }
            'g' if cs.get(i) == Some(&'J') => {
                self.join(doc, line, cnt.max(2) - 1, false);
                Some(true)
            }
            'u' => {
                for _ in 0..cnt {
                    doc.undo();
                }
                Some(true)
            }
            C_R => {
                for _ in 0..cnt {
                    doc.redo();
                }
                Some(true)
            }
            '~' => {
                let le = doc.buf.line_end(line);
                let b = (pos + cnt).min(le);
                if pos < b {
                    self.changing = true;
                    let t: String = doc.buf.slice(pos, b).chars().map(swap_case).collect();
                    doc.buf.break_group();
                    doc.replace_range(pos, b, &t);
                    doc.buf.break_group();
                    doc.set_caret(b, false);
                }
                Some(true)
            }
            C_A | C_X => {
                self.increment(doc, if c == C_A { cnt as i64 } else { -(cnt as i64) });
                Some(true)
            }
            '.' => {
                let dot = self.dot.clone();
                // Un «.» dentro de lo que se repite no se repite otra vez:
                // se llamaría a sí mismo sin fin (y se desbordaría la pila).
                if dot.is_empty() || self.replaying {
                    return Some(false);
                }
                self.pending.clear();
                self.replaying = true;
                for _ in 0..cnt {
                    for e in &dot {
                        let o = self.handle(doc, e, ctx, page, idx);
                        out.typed |= o.typed;
                    }
                    if self.mode != Mode::Normal {
                        self.mode = Mode::Normal;
                    }
                }
                self.replaying = false;
                self.changing = false;
                Some(true)
            }
            ':' | '/' | '?' => {
                self.cmd = Some(c.to_string());
                Some(false)
            }
            'z' => {
                let z = *cs.get(i)?;
                match z {
                    'z' | '.' | 't' | 'b' | ENTER | '-' => {
                        doc.center = true;
                        Some(true)
                    }
                    _ => Some(false),
                }
            }
            _ => {
                // Un movimiento.
                match self.motion(doc, &cs, i - 1, cnt, page, false) {
                    Step::More => None,
                    Step::Bad => Some(false),
                    Step::Go(to, _) => {
                        let keep = matches!(c, 'j' | 'k' | DOWN | UP | C_D | C_U | C_F | C_B | PGUP | PGDN);
                        if !keep {
                            self.want = None;
                        }
                        self.go(doc, to);
                        Some(true)
                    }
                }
            }
        }
    }

    fn visual_cmd(&mut self, doc: &mut Doc, page: usize, out: &mut Out) -> Option<bool> {
        let cs: Vec<char> = self.pending.chars().collect();
        let (n1, mut i) = count(&cs, 0);
        let c = *cs.get(i)?;
        i += 1;
        let cnt = n1.unwrap_or(1);
        let line_mode = self.mode == Mode::VisualLine;
        let (a, b) = (self.vstart.min(self.vcur), self.vstart.max(self.vcur));
        let (kind, a, b) = if line_mode {
            (Kind::Line, doc.buf.line_start(doc.buf.line_of(a)), doc.buf.line_start(doc.buf.line_of(b)))
        } else {
            (Kind::Incl, a, b)
        };
        let op = match c {
            'd' | 'x' | DEL => Some("d"),
            'c' | 's' => Some("c"),
            'y' => Some("y"),
            '>' => Some(">"),
            '<' => Some("<"),
            '~' => Some("g~"),
            'u' => Some("gu"),
            'U' => Some("gU"),
            'D' | 'X' => {
                self.mode = Mode::Normal;
                let l2 = doc.buf.line_of(b);
                self.apply(doc, "d", doc.buf.line_start(doc.buf.line_of(a)), doc.buf.line_start(l2), Kind::Line, out);
                return Some(true);
            }
            _ => None,
        };
        if let Some(op) = op {
            self.mode = Mode::Normal;
            self.apply(doc, op, a, b, kind, out);
            return Some(true);
        }
        match c {
            'v' | 'V' => {
                let m = if c == 'v' { Mode::Visual } else { Mode::VisualLine };
                if self.mode == m {
                    self.mode = Mode::Normal;
                    doc.set_caret(self.vcur, false);
                } else {
                    self.mode = m;
                }
                Some(true)
            }
            'o' => {
                std::mem::swap(&mut self.vstart, &mut self.vcur);
                Some(true)
            }
            'J' => {
                self.mode = Mode::Normal;
                let (la, lb) = (doc.buf.line_of(a), doc.buf.line_of(b));
                self.join(doc, la, (lb - la).max(1), true);
                Some(true)
            }
            'p' | 'P' => {
                self.mode = Mode::Normal;
                let (reg, line) = (self.reg.clone(), self.reg_line);
                let (s, e) = if line_mode { (a, if doc.buf.line_of(b) + 1 < doc.buf.len_lines() { doc.buf.line_start(doc.buf.line_of(b) + 1) } else { doc.buf.len_chars() }) } else { (a, (b + 1).min(doc.buf.len_chars())) };
                self.changing = true;
                let old = doc.buf.slice(s, e);
                doc.buf.break_group();
                let mut text = reg;
                if line && !line_mode {
                    text = format!("\n{}", text.trim_end_matches('\n'));
                }
                doc.replace_range(s, e, &text);
                doc.buf.break_group();
                doc.set_caret(s, false);
                self.reg = old;
                self.reg_line = line_mode;
                Some(true)
            }
            'i' | 'a' if !line_mode => {
                let o = *cs.get(i)?;
                let Some((s, e)) = text_object(doc, self.vcur, c == 'a', o) else { return Some(false) };
                if e > s {
                    self.vstart = s;
                    self.vcur = e - 1;
                }
                Some(true)
            }
            ':' => {
                self.vlines = Some((doc.buf.line_of(a), doc.buf.line_of(b)));
                self.mode = Mode::Normal;
                doc.set_caret(self.vcur, false);
                self.cmd = Some(":'<,'>".into());
                Some(false)
            }
            _ => {
                let saved = doc.caret;
                doc.caret = self.vcur;
                let r = self.motion(doc, &cs, i - 1, cnt, page, false);
                doc.caret = saved;
                match r {
                    Step::More => None,
                    Step::Bad => Some(false),
                    Step::Go(to, _) => {
                        self.vcur = to.min(doc.buf.len_chars().saturating_sub(1));
                        Some(true)
                    }
                }
            }
        }
    }

    // ---- los movimientos -----------------------------------------------------

    fn motion(&mut self, doc: &mut Doc, cs: &[char], i: usize, cnt: usize, page: usize, op: bool) -> Step {
        let explicit = cs[..i.min(cs.len())].iter().any(|c| c.is_ascii_digit());
        let Some(&c) = cs.get(i) else { return Step::More };
        let b = &doc.buf;
        let pos = doc.caret.min(b.len_chars());
        let (line, col) = b.line_col(pos);
        let (ls, le) = (b.line_start(line), b.line_end(line));
        let last_line = b.len_lines().saturating_sub(1);
        let n = b.len_chars();
        let go = |to: usize, k: Kind| Step::Go(to, k);
        match c {
            'h' | LEFT | BS => go(pos.saturating_sub(cnt).max(ls), Kind::Excl),
            'l' | RIGHT | ' ' => {
                let lim = if op { le } else { le.saturating_sub(1).max(ls) };
                go((pos + cnt).min(lim), Kind::Excl)
            }
            '0' | HOME => go(ls, Kind::Excl),
            '^' => go(Self::first_nonblank(doc, line), Kind::Excl),
            '$' | END => {
                let l2 = (line + cnt - 1).min(last_line);
                go(b.line_end(l2), if op { Kind::Excl } else { Kind::Incl })
            }
            'j' | 'k' | DOWN | UP | C_D | C_U | C_F | C_B | PGUP | PGDN | '+' | '-' | ENTER => {
                let half = (page / 2).max(1);
                let d: isize = match c {
                    'j' | DOWN | '+' | ENTER => cnt as isize,
                    'k' | UP | '-' => -(cnt as isize),
                    C_D => half as isize,
                    C_U => -(half as isize),
                    C_F | PGDN => (page.max(1) * cnt) as isize,
                    _ => -((page.max(1) * cnt) as isize),
                };
                let target = (line as isize + d).clamp(0, last_line as isize) as usize;
                if op {
                    return go(b.line_start(target), Kind::Line);
                }
                if matches!(c, '+' | '-' | ENTER) {
                    return go(Self::first_nonblank(doc, target), Kind::Line);
                }
                // Con la columna que se quería, como ↑ ↓ (y saltando lo plegado).
                doc.want_col = self.want;
                doc.caret = pos;
                doc.anchor = pos;
                doc.move_v(d, false);
                self.want = doc.want_col;
                let to = doc.caret;
                doc.caret = pos;
                doc.anchor = pos;
                go(to, Kind::Line)
            }
            'G' => {
                let l = if explicit { cnt.saturating_sub(1).min(last_line) } else { last_line };
                go(Self::first_nonblank(doc, l), Kind::Line)
            }
            'g' => match cs.get(i + 1) {
                None => Step::More,
                Some('g') => {
                    let l = if explicit { cnt.saturating_sub(1).min(last_line) } else { 0 };
                    Step::Go(Self::first_nonblank(doc, l), Kind::Line)
                }
                Some('_') => {
                    let l2 = (line + cnt - 1).min(last_line);
                    let t = b.line_text(l2);
                    let k = t.trim_end().chars().count().saturating_sub(1);
                    Step::Go(b.line_start(l2) + k, Kind::Incl)
                }
                Some('e' | 'E') => {
                    let big = cs[i + 1] == 'E';
                    let mut p = pos;
                    for _ in 0..cnt {
                        p = word_end_back(doc, p, big);
                    }
                    Step::Go(p, Kind::Incl)
                }
                _ => Step::Bad,
            },
            'w' | 'W' | 'b' | 'B' | 'e' | 'E' => {
                let big = c.is_uppercase();
                let mut p = pos;
                for _ in 0..cnt {
                    p = match c.to_ascii_lowercase() {
                        'w' => word_fwd(doc, p, big),
                        'b' => word_back(doc, p, big),
                        _ => word_end(doc, p, big),
                    };
                }
                go(p.min(n), if c.to_ascii_lowercase() == 'e' { Kind::Incl } else { Kind::Excl })
            }
            '}' | '{' => {
                let mut l = line;
                for _ in 0..cnt {
                    if c == '}' {
                        while l < last_line && b.line_len(l) == 0 {
                            l += 1;
                        }
                        while l < last_line && b.line_len(l) > 0 {
                            l += 1;
                        }
                    } else {
                        while l > 0 && b.line_len(l) == 0 {
                            l -= 1;
                        }
                        while l > 0 && b.line_len(l) > 0 {
                            l -= 1;
                        }
                    }
                }
                let to = if c == '}' && l == last_line && b.line_len(l) > 0 { b.line_end(l) } else { b.line_start(l) };
                go(to, Kind::Excl)
            }
            '%' => match match_bracket(doc, pos) {
                Some(p) => go(p, Kind::Incl),
                None => Step::Bad,
            },
            'f' | 'F' | 't' | 'T' => {
                let Some(&ch) = cs.get(i + 1) else { return Step::More };
                self.find = Some((ch, c.is_lowercase(), c.to_ascii_lowercase() == 't'));
                match find_in_line(doc, pos, ch, c.is_lowercase(), c.to_ascii_lowercase() == 't', cnt, false) {
                    Some(p) => Step::Go(p, if c.is_lowercase() { Kind::Incl } else { Kind::Excl }),
                    None => Step::Bad,
                }
            }
            ';' | ',' => {
                let Some((ch, fwd, till)) = self.find else { return Step::Bad };
                let fwd = if c == ';' { fwd } else { !fwd };
                match find_in_line(doc, pos, ch, fwd, till, cnt, true) {
                    Some(p) => go(p, if fwd { Kind::Incl } else { Kind::Excl }),
                    None => Step::Bad,
                }
            }
            'n' | 'N' | '*' | '#' => {
                if matches!(c, '*' | '#') {
                    let (a, e) = doc.word_at(pos);
                    if a == e {
                        return Step::Bad;
                    }
                    let w = b.slice(a, e);
                    self.search = Some((format!(r"\b{}\b", regex::escape(&w)), c == '*'));
                }
                let Some((pat, fwd)) = self.search.clone() else { return Step::Bad };
                let fwd = if c == 'N' { !fwd } else { fwd };
                let mut p = pos;
                for _ in 0..cnt {
                    match self.search_from(doc, &pat, p, fwd) {
                        Some(q) => p = q,
                        None => {
                            self.msg = Some(crate::i18n::tr(&format!("No se encuentra «{pat}»")).into_owned());
                            return Step::Bad;
                        }
                    }
                }
                go(p, Kind::Excl)
            }
            _ => {
                let _ = col;
                Step::Bad
            }
        }
    }

    fn search_from(&mut self, doc: &Doc, pat: &str, pos: usize, fwd: bool) -> Option<usize> {
        let smart = !pat.chars().any(|c| c.is_uppercase());
        let re = regex::RegexBuilder::new(pat).case_insensitive(smart).multi_line(true).build().or_else(|_| regex::RegexBuilder::new(&regex::escape(pat)).case_insensitive(smart).build()).ok()?;
        let text = doc.buf.text();
        let rope = doc.buf.rope();
        let at = rope.char_to_byte(pos.min(rope.len_chars()));
        let starts: Vec<usize> = re.find_iter(&text).map(|m| m.start()).collect();
        if starts.is_empty() {
            return None;
        }
        let hit = if fwd {
            starts.iter().find(|s| **s > at).or_else(|| {
                self.msg = Some(crate::i18n::tr("Sigue desde el principio").into_owned());
                starts.first()
            })
        } else {
            starts.iter().rev().find(|s| **s < at).or_else(|| {
                self.msg = Some(crate::i18n::tr("Sigue desde el final").into_owned());
                starts.last()
            })
        }?;
        Some(rope.byte_to_char(*hit))
    }

    // ---- los operadores ------------------------------------------------------

    fn apply(&mut self, doc: &mut Doc, op: &str, a: usize, b: usize, kind: Kind, out: &mut Out) {
        let (mut s, mut e) = (a.min(b), a.max(b));
        let n = doc.buf.len_chars();
        let (l1, l2) = (doc.buf.line_of(s), doc.buf.line_of(e));
        if kind == Kind::Line {
            s = doc.buf.line_start(l1);
            e = if l2 + 1 < doc.buf.len_lines() { doc.buf.line_start(l2 + 1) } else { n };
        } else if kind == Kind::Incl {
            e = (e + 1).min(n);
        }
        if op != "y" {
            self.changing = true;
        }
        match op {
            "y" | "d" | "c" => {
                let mut text = doc.buf.slice(s, e);
                if kind == Kind::Line && !text.ends_with('\n') {
                    text.push('\n');
                }
                if !text.is_empty() {
                    out.copy = Some(text.clone());
                    self.reg = text;
                    self.reg_line = kind == Kind::Line;
                }
                match op {
                    "y" => {
                        if kind != Kind::Line {
                            doc.set_caret(s, false);
                        } else if l1 < doc.buf.line_of(doc.caret) {
                            doc.set_caret(Self::first_nonblank(doc, l1), false);
                        }
                    }
                    "d" => {
                        doc.buf.break_group();
                        if kind == Kind::Line && e == n && s > 0 {
                            // La última línea: se va también el salto de antes.
                            s -= 1;
                        }
                        doc.replace_range(s, e, "");
                        doc.buf.break_group();
                        if kind == Kind::Line {
                            let l = l1.min(doc.buf.len_lines() - 1);
                            doc.set_caret(Self::first_nonblank(doc, l), false);
                        } else {
                            doc.set_caret(s, false);
                        }
                    }
                    _ => {
                        doc.buf.break_group();
                        if kind == Kind::Line {
                            // cc: se queda la sangría de la primera línea.
                            let ind: String = doc.buf.line_text(l1).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                            let end = doc.buf.line_end(l2);
                            doc.replace_range(s, end, &ind);
                        } else {
                            doc.replace_range(s, e, "");
                        }
                        self.mode = Mode::Insert;
                    }
                }
            }
            ">" | "<" => {
                let ind = doc.indent.clone();
                let w = if ind == "\t" { 1 } else { ind.len() };
                doc.buf.break_group();
                for l in l1..=l2 {
                    let ls = doc.buf.line_start(l);
                    if op == ">" {
                        if doc.buf.line_len(l) > 0 {
                            doc.replace_range(ls, ls, &ind);
                        }
                    } else {
                        let t = doc.buf.line_text(l);
                        let k = if t.starts_with('\t') { 1 } else { t.chars().take(w).take_while(|c| *c == ' ').count() };
                        if k > 0 {
                            doc.replace_range(ls, ls + k, "");
                        }
                    }
                }
                doc.buf.break_group();
                doc.set_caret(Self::first_nonblank(doc, l1), false);
            }
            _ => {
                // gu, gU, g~
                let t = doc.buf.slice(s, e);
                let new: String = match op {
                    "gu" => t.to_lowercase(),
                    "gU" => t.to_uppercase(),
                    _ => t.chars().map(swap_case).collect(),
                };
                doc.buf.break_group();
                doc.replace_range(s, e, &new);
                doc.buf.break_group();
                doc.set_caret(s, false);
            }
        }
    }

    fn put(&mut self, doc: &mut Doc, after: bool, cnt: usize) {
        if self.reg.is_empty() {
            return;
        }
        self.changing = true;
        let text = self.reg.repeat(cnt.max(1));
        let pos = doc.caret;
        let line = doc.buf.line_of(pos);
        doc.buf.break_group();
        if self.reg_line {
            let n = doc.buf.len_lines();
            if after && line + 1 >= n {
                let end = doc.buf.len_chars();
                let t = format!("\n{}", text.trim_end_matches('\n'));
                doc.replace_range(end, end, &t);
                doc.set_caret(Self::first_nonblank(doc, line + 1), false);
            } else {
                let at = if after { doc.buf.line_start(line + 1) } else { doc.buf.line_start(line) };
                doc.replace_range(at, at, &text);
                let l = doc.buf.line_of(at);
                doc.set_caret(Self::first_nonblank(doc, l), false);
            }
        } else {
            let at = if after && doc.buf.line_len(line) > 0 { (pos + 1).min(doc.buf.line_end(line)) } else { pos };
            doc.replace_range(at, at, &text);
            let end = doc.caret;
            doc.set_caret(end.saturating_sub(1).max(at), false);
        }
        doc.buf.break_group();
    }

    /// Junta `times` líneas a la de `line` (J con espacio, gJ sin él).
    fn join(&mut self, doc: &mut Doc, line: usize, times: usize, space: bool) {
        self.changing = true;
        doc.buf.break_group();
        let mut at = doc.caret;
        for _ in 0..times {
            if line + 1 >= doc.buf.len_lines() {
                break;
            }
            let le = doc.buf.line_end(line);
            let next = doc.buf.line_text(line + 1);
            let lead = if space { next.chars().take_while(|c| c.is_whitespace()).count() } else { 0 };
            let rest = &next[next.char_indices().nth(lead).map(|(b, _)| b).unwrap_or(next.len())..];
            let cur_empty = doc.buf.line_len(line) == 0;
            let sep = if !space || rest.is_empty() || rest.starts_with(')') || cur_empty || doc.buf.char_at(le.saturating_sub(1)) == Some(' ') { "" } else { " " };
            doc.replace_range(le, le + 1 + lead, sep);
            at = le;
        }
        doc.buf.break_group();
        doc.set_caret(at, false);
    }

    /// Ctrl+A / Ctrl+X: suma al número que hay en el cursor o después en la línea.
    fn increment(&mut self, doc: &mut Doc, by: i64) {
        let pos = doc.caret;
        let line = doc.buf.line_of(pos);
        let ls = doc.buf.line_start(line);
        let t: Vec<char> = doc.buf.line_text(line).chars().collect();
        let mut k = pos - ls;
        // Al principio del número en el que se está.
        while k > 0 && t.get(k).is_some_and(|c| c.is_ascii_digit()) && t[k - 1].is_ascii_digit() {
            k -= 1;
        }
        while k < t.len() && !t[k].is_ascii_digit() {
            k += 1;
        }
        if k >= t.len() {
            return;
        }
        let mut s = k;
        while s > 0 && t[s - 1].is_ascii_digit() {
            s -= 1;
        }
        let neg = s > 0 && t[s - 1] == '-';
        let mut e = k;
        while e < t.len() && t[e].is_ascii_digit() {
            e += 1;
        }
        let digits: String = t[s..e].iter().collect();
        let Ok(v) = digits.parse::<i64>() else { return };
        let v = if neg { -v } else { v };
        let start = if neg { s - 1 } else { s };
        let new = (v + by).to_string();
        self.changing = true;
        doc.buf.break_group();
        doc.replace_range(ls + start, ls + e, &new);
        doc.buf.break_group();
        doc.set_caret(ls + start + new.chars().count() - 1, false);
    }

    // ---- la línea de órdenes -------------------------------------------------

    fn cmdline(&mut self, doc: &mut Doc, ev: &Event, page: usize, idx: usize, out: &mut Out) {
        let Some(cmd) = self.cmd.as_mut() else { return };
        match ev {
            Event::Text(s) => cmd.push_str(&s.replace(['\n', '\r'], "")),
            Event::Paste(s) => cmd.push_str(s.lines().next().unwrap_or("")),
            Event::Key { key: Key::Escape, pressed: true, .. } => {
                self.cmd = None;
                self.vlines = None;
            }
            Event::Key { key: Key::Backspace, pressed: true, .. } => {
                cmd.pop();
                if cmd.is_empty() {
                    self.cmd = None;
                    self.vlines = None;
                }
            }
            Event::Key { key: Key::Enter, pressed: true, .. } => {
                let line = self.cmd.take().unwrap_or_default();
                let (kind, body) = line.split_at(1);
                let before = doc.buf.version();
                match kind {
                    ":" => self.ex(doc, body.trim(), idx, out),
                    _ => {
                        let pat = if body.is_empty() { self.search.as_ref().map(|s| s.0.clone()).unwrap_or_default() } else { body.to_string() };
                        if !pat.is_empty() {
                            let fwd = kind == "/";
                            self.search = Some((pat.clone(), fwd));
                            match self.search_from(doc, &pat, doc.caret, fwd) {
                                Some(p) => {
                                    self.want = None;
                                    doc.set_caret(p, false);
                                    doc.center = true;
                                }
                                None => self.msg = Some(crate::i18n::tr(&format!("No se encuentra «{pat}»")).into_owned()),
                            }
                        }
                    }
                }
                self.vlines = None;
                if doc.buf.version() != before {
                    out.typed = true;
                }
                if self.mode == Mode::Normal {
                    self.clamp(doc);
                }
                let _ = page;
            }
            _ => {}
        }
    }

    fn ex(&mut self, doc: &mut Doc, c: &str, idx: usize, out: &mut Out) {
        // El rango: «%», «'<,'>», «N,M» o nada (la línea del cursor).
        let cur = doc.buf.line_of(doc.caret);
        let last = doc.buf.len_lines().saturating_sub(1);
        let (range, rest) = if let Some(r) = c.strip_prefix('%') {
            (Some((0, last)), r)
        } else if let Some(r) = c.strip_prefix("'<,'>") {
            (self.vlines.or(Some((cur, cur))), r)
        } else {
            let digits: String = c.chars().take_while(|ch| ch.is_ascii_digit() || *ch == ',' || *ch == '.' || *ch == '$').collect();
            if !digits.is_empty() && digits.contains(',') {
                let mut it = digits.split(',').map(|x| match x {
                    "." | "" => cur,
                    "$" => last,
                    n => n.parse::<usize>().unwrap_or(1).saturating_sub(1).min(last),
                });
                let (a, b) = (it.next().unwrap_or(cur), it.next().unwrap_or(cur));
                (Some((a.min(b), a.max(b))), &c[digits.len()..])
            } else if !digits.is_empty() && digits.len() == c.len() {
                // Solo un número (o «$»): ir a esa línea, más abajo.
                (None, "")
            } else {
                (None, c)
            }
        };
        let rest = rest.trim();
        if rest.is_empty() {
            if range.is_none() && !c.is_empty() {
                // :N y :$, ir a esa línea.
                let l = if c == "$" { Some(last) } else { c.parse::<usize>().ok().map(|n| n.saturating_sub(1).min(last)) };
                match l {
                    Some(l) => {
                        self.want = None;
                        doc.set_caret(Self::first_nonblank(doc, l), false);
                        doc.center = true;
                    }
                    None => self.unknown(c),
                }
            }
            return;
        }
        if rest.starts_with('s') && rest.chars().nth(1).is_some_and(|d| !d.is_alphanumeric() && !d.is_whitespace()) {
            let (a, b) = range.unwrap_or((cur, cur));
            self.substitute(doc, &rest[1..], a, b);
            return;
        }
        if matches!(rest, "d" | "y") || rest.starts_with('>') || rest.starts_with('<') {
            let (a, b) = range.unwrap_or((cur, cur));
            let op = if rest.starts_with('>') { ">" } else if rest.starts_with('<') { "<" } else { rest };
            self.apply(doc, op, doc.buf.line_start(a), doc.buf.line_start(b), Kind::Line, out);
            return;
        }
        match rest {
            "w" | "w!" | "up" | "update" => out.actions.push(Action::Save),
            "wa" | "wall" => out.actions.push(Action::SaveAll),
            "q" | "quit" | "clo" | "close" => out.actions.push(Action::CloseTab(idx)),
            "q!" | "quit!" | "bd!" => out.actions.push(Action::ForceClose(doc.id)),
            "bd" => out.actions.push(Action::CloseTab(idx)),
            "wq" | "wq!" | "x" | "x!" | "xit" | "exit" => out.actions.push(Action::SaveAndClose(doc.id)),
            "qa" | "qa!" | "qall" | "quitall" => out.actions.push(Action::Quit),
            "wqa" | "wqall" | "xa" | "xall" => {
                out.actions.push(Action::SaveAll);
                out.actions.push(Action::Quit);
            }
            "noh" | "nohlsearch" => self.search = None,
            "vs" | "vsp" | "vsplit" | "sp" | "split" => out.actions.push(Action::ToggleSplit),
            "bn" | "bnext" | "tabn" | "tabnext" => out.actions.push(Action::NextTab),
            "bp" | "bprevious" | "tabp" | "tabprevious" => out.actions.push(Action::PrevTab),
            "set wrap" | "set nowrap" => out.actions.push(Action::ToggleWrap),
            "u" | "undo" => doc.undo(),
            "red" | "redo" => doc.redo(),
            _ => {
                if let Some(path) = rest.strip_prefix("e ").or_else(|| rest.strip_prefix("edit ")) {
                    out.actions.push(Action::OpenPath(std::path::PathBuf::from(path.trim())));
                } else {
                    self.unknown(rest);
                }
            }
        }
    }

    fn unknown(&mut self, c: &str) {
        self.msg = Some(crate::i18n::tr(&format!("No conozco la orden «{c}»")).into_owned());
    }

    /// :s/patrón/cambio/flags en las líneas a..=b (con \1 y & como en Vim).
    fn substitute(&mut self, doc: &mut Doc, spec: &str, a: usize, b: usize) {
        let delim = spec.chars().next().unwrap();
        let mut parts: Vec<String> = vec![String::new()];
        let mut esc = false;
        for ch in spec.chars().skip(1) {
            if esc {
                if ch != delim {
                    parts.last_mut().unwrap().push('\\');
                }
                parts.last_mut().unwrap().push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == delim && parts.len() < 3 {
                parts.push(String::new());
            } else {
                parts.last_mut().unwrap().push(ch);
            }
        }
        if esc {
            parts.last_mut().unwrap().push('\\');
        }
        let pat = if parts[0].is_empty() { self.search.as_ref().map(|s| s.0.clone()).unwrap_or_default() } else { parts[0].clone() };
        let rep = parts.get(1).cloned().unwrap_or_default();
        let flags = parts.get(2).cloned().unwrap_or_default();
        if pat.is_empty() {
            return;
        }
        let ci = flags.contains('i');
        let Ok(re) = regex::RegexBuilder::new(&pat).case_insensitive(ci).build() else {
            self.msg = Some(crate::i18n::tr(&format!("No se entiende «{pat}»")).into_owned());
            return;
        };
        // El cambio, de Vim a regex: \1 → ${1}, & → ${0}, $ → $$.
        let mut r = String::new();
        let mut it = rep.chars().peekable();
        while let Some(ch) = it.next() {
            match ch {
                '\\' => match it.next() {
                    Some(d) if d.is_ascii_digit() => r.push_str(&format!("${{{d}}}")),
                    Some('n') => r.push('\n'),
                    Some('t') => r.push('\t'),
                    Some('&') => r.push('&'),
                    Some('$') => r.push_str("$$"),
                    Some(o) => r.push(o),
                    None => {}
                },
                '&' => r.push_str("${0}"),
                '$' => r.push_str("$$"),
                o => r.push(o),
            }
        }
        let last = doc.buf.len_lines().saturating_sub(1);
        let (a, b) = (a.min(last), b.min(last));
        let s = doc.buf.line_start(a);
        let e = doc.buf.line_end(b);
        let text = doc.buf.slice(s, e);
        let mut hits = 0;
        let mut last_hit = a;
        let new: String = text
            .split('\n')
            .enumerate()
            .map(|(k, l)| {
                let n = re.find_iter(l).count();
                if n == 0 {
                    return l.to_string();
                }
                last_hit = a + k;
                if flags.contains('g') {
                    hits += n;
                    re.replace_all(l, r.as_str()).into_owned()
                } else {
                    hits += 1;
                    re.replacen(l, 1, r.as_str()).into_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        if hits == 0 {
            self.msg = Some(crate::i18n::tr(&format!("No se encuentra «{pat}»")).into_owned());
            return;
        }
        self.search = Some((pat, true));
        doc.buf.break_group();
        doc.replace_range(s, e, &new);
        doc.buf.break_group();
        let l = last_hit.min(doc.buf.len_lines() - 1);
        doc.set_caret(Self::first_nonblank(doc, l), false);
        self.msg = Some(crate::i18n::tr(&format!("{hits} cambios")).into_owned());
    }
}

impl Step {
    fn map_kind(self, f: impl FnOnce(usize, Kind) -> (usize, Kind)) -> Step {
        match self {
            Step::Go(to, k) => {
                let (to, k) = f(to, k);
                Step::Go(to, k)
            }
            s => s,
        }
    }
}

/// Una cuenta delante («12»); el 0 solo no lo es (es ir al principio).
fn count(cs: &[char], mut i: usize) -> (Option<usize>, usize) {
    let start = i;
    while i < cs.len() && cs[i].is_ascii_digit() && !(i == start && cs[i] == '0') {
        i += 1;
    }
    if i == start {
        (None, i)
    } else {
        let s: String = cs[start..i].iter().collect();
        (s.parse().ok().map(|n: usize| n.clamp(1, 100_000)), i)
    }
}

fn swap_case(c: char) -> char {
    if c.is_uppercase() {
        c.to_lowercase().next().unwrap_or(c)
    } else {
        c.to_uppercase().next().unwrap_or(c)
    }
}

fn at(doc: &Doc, p: usize) -> Option<char> {
    doc.buf.char_at(p)
}

fn word_fwd(doc: &Doc, mut p: usize, big: bool) -> usize {
    let n = doc.buf.len_chars();
    if let Some(c) = at(doc, p) {
        let k = cls(c, big);
        if k != 0 {
            while at(doc, p).is_some_and(|x| cls(x, big) == k) {
                p += 1;
            }
        }
    }
    // Los espacios (y saltos); una línea vacía es una palabra.
    while p < n {
        match at(doc, p) {
            Some('\n') => {
                p += 1;
                if at(doc, p) == Some('\n') {
                    return p;
                }
            }
            Some(c) if c.is_whitespace() => p += 1,
            _ => break,
        }
    }
    p
}

fn word_end(doc: &Doc, mut p: usize, big: bool) -> usize {
    let n = doc.buf.len_chars();
    p += 1;
    while p < n && at(doc, p).is_some_and(|c| c.is_whitespace()) {
        p += 1;
    }
    if p >= n {
        return n.saturating_sub(1);
    }
    let k = cls(at(doc, p).unwrap(), big);
    while p + 1 < n && at(doc, p + 1).is_some_and(|c| cls(c, big) == k) {
        p += 1;
    }
    p
}

fn word_back(doc: &Doc, mut p: usize, big: bool) -> usize {
    if p == 0 {
        return 0;
    }
    p -= 1;
    while p > 0 && at(doc, p).is_some_and(|c| c.is_whitespace()) {
        if at(doc, p) == Some('\n') && at(doc, p - 1) == Some('\n') {
            return p;
        }
        p -= 1;
    }
    let Some(c) = at(doc, p) else { return p };
    let k = cls(c, big);
    while p > 0 && at(doc, p - 1).is_some_and(|c| cls(c, big) == k && k != 0) {
        p -= 1;
    }
    p
}

fn word_end_back(doc: &Doc, mut p: usize, big: bool) -> usize {
    let k0 = at(doc, p).map(|c| cls(c, big)).unwrap_or(0);
    while p > 0 && at(doc, p).is_some_and(|c| cls(c, big) == k0 && k0 != 0) {
        p -= 1;
    }
    while p > 0 && at(doc, p).is_some_and(|c| c.is_whitespace()) {
        p -= 1;
    }
    p
}

fn find_in_line(doc: &Doc, pos: usize, ch: char, fwd: bool, till: bool, cnt: usize, again: bool) -> Option<usize> {
    let line = doc.buf.line_of(pos);
    let (ls, le) = (doc.buf.line_start(line), doc.buf.line_end(line));
    let mut p = pos;
    // Al repetir un «t», el de justo al lado no cuenta.
    let skip = usize::from(till && again);
    for k in 0..cnt {
        let mut q = p;
        loop {
            if fwd {
                q += 1;
                if q >= le {
                    return None;
                }
            } else {
                if q <= ls {
                    return None;
                }
                q -= 1;
            }
            if at(doc, q) == Some(ch) {
                if k == 0 && skip == 1 && (if fwd { q == p + 1 } else { q + 1 == p }) {
                    continue;
                }
                break;
            }
        }
        p = q;
    }
    Some(if till {
        if fwd {
            p - 1
        } else {
            p + 1
        }
    } else {
        p
    })
}

const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

/// El paréntesis pareja del que hay en el cursor o después en la línea.
fn match_bracket(doc: &Doc, pos: usize) -> Option<usize> {
    let line = doc.buf.line_of(pos);
    let le = doc.buf.line_end(line);
    let mut p = pos;
    while p < le && !at(doc, p).is_some_and(|c| PAIRS[..3].iter().any(|(o, c2)| c == *o || c == *c2)) {
        p += 1;
    }
    let c = at(doc, p)?;
    let (o, cl, fwd) = PAIRS[..3].iter().find_map(|(o, cl)| if c == *o { Some((*o, *cl, true)) } else if c == *cl { Some((*o, *cl, false)) } else { None })?;
    if fwd {
        close_of(doc, p + 1, o, cl)
    } else {
        open_of(doc, p, o, cl)
    }
}

/// El que cierra el abierto antes de `from`.
fn close_of(doc: &Doc, from: usize, o: char, cl: char) -> Option<usize> {
    let n = doc.buf.len_chars();
    let mut depth = 0usize;
    let mut p = from;
    while p < n {
        let c = at(doc, p)?;
        if c == o {
            depth += 1;
        } else if c == cl {
            if depth == 0 {
                return Some(p);
            }
            depth -= 1;
        }
        p += 1;
    }
    None
}

/// El que abre lo que está abierto en `before` (sin contarlo).
fn open_of(doc: &Doc, before: usize, o: char, cl: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut p = before;
    while p > 0 {
        p -= 1;
        let c = at(doc, p)?;
        if c == cl {
            depth += 1;
        } else if c == o {
            if depth == 0 {
                return Some(p);
            }
            depth -= 1;
        }
    }
    None
}

/// Un objeto de texto: iw aw iW aW, comillas (" ' `) y paréntesis
/// (( ) b, [ ], { } B, < >). Devuelve [desde, hasta).
fn text_object(doc: &Doc, pos: usize, around: bool, o: char) -> Option<(usize, usize)> {
    let line = doc.buf.line_of(pos);
    let (ls, le) = (doc.buf.line_start(line), doc.buf.line_end(line));
    match o {
        'w' | 'W' => {
            let big = o == 'W';
            let c = at(doc, pos).filter(|_| pos < le)?;
            let k = cls(c, big);
            let (mut a, mut b) = (pos, pos);
            while a > ls && at(doc, a - 1).is_some_and(|x| cls(x, big) == k) {
                a -= 1;
            }
            while b < le && at(doc, b).is_some_and(|x| cls(x, big) == k) {
                b += 1;
            }
            if around {
                let b0 = b;
                while b < le && at(doc, b).is_some_and(|x| x == ' ' || x == '\t') {
                    b += 1;
                }
                if b == b0 {
                    while a > ls && at(doc, a - 1).is_some_and(|x| x == ' ' || x == '\t') {
                        a -= 1;
                    }
                }
            }
            Some((a, b))
        }
        '"' | '\'' | '`' => {
            let qs: Vec<usize> = (ls..le).filter(|p| at(doc, *p) == Some(o) && !(*p > ls && at(doc, p - 1) == Some('\\'))).collect();
            let pair = qs.chunks(2).filter(|c| c.len() == 2).find(|c| pos >= c[0] && pos <= c[1]).or_else(|| qs.chunks(2).filter(|c| c.len() == 2).find(|c| c[0] > pos))?;
            let (a, b) = (pair[0], pair[1]);
            if around {
                let mut e = b + 1;
                while e < le && at(doc, e).is_some_and(|x| x == ' ' || x == '\t') {
                    e += 1;
                }
                Some((a, e))
            } else {
                Some((a + 1, b))
            }
        }
        _ => {
            let (op, cl) = match o {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '{' | '}' | 'B' => ('{', '}'),
                '<' | '>' => ('<', '>'),
                _ => return None,
            };
            let open = if at(doc, pos) == Some(op) { pos } else { open_of(doc, pos + usize::from(at(doc, pos) == Some(cl)), op, cl)? };
            let close = close_of(doc, open + 1, op, cl)?;
            if around {
                return Some((open, close + 1));
            }
            let (mut a, mut b) = (open + 1, close);
            // Un bloque de varias líneas: sin el salto de después de la
            // apertura ni la sangría de la línea del cierre.
            if at(doc, a) == Some('\n') {
                a += 1;
                let cl_line = doc.buf.line_of(close);
                let cls_ = doc.buf.line_start(cl_line);
                if doc.buf.slice(cls_, close).chars().all(|c| c == ' ' || c == '\t') && cls_ > a {
                    b = cls_;
                }
            }
            Some((a, b.max(a)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Doc {
        let syn = crate::syntax::Syntaxes::new();
        let mut d = Doc::scratch(1, "t", text, &syn);
        d.set_caret(0, false);
        d
    }

    fn keys(v: &mut Vim, d: &mut Doc, s: &str) {
        let ctx = egui::Context::default();
        for c in s.chars() {
            let ev = match c {
                '\x1b' => Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() },
                '\r' => Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() },
                c => Event::Text(c.to_string()),
            };
            let o = v.handle(d, &ev, &ctx, 20, 0);
            if o.pass {
                crate::editor::handle_event(d, &ev, &ctx, 20);
            }
        }
    }

    #[test]
    fn mover_borrar_y_repetir() {
        let mut v = Vim::default();
        let mut d = doc("uno dos tres\ncuatro cinco\nseis\n");
        keys(&mut v, &mut d, "wdw");
        assert_eq!(d.buf.line_text(0), "uno tres");
        keys(&mut v, &mut d, "jdd");
        assert_eq!(d.buf.text(), "uno tres\nseis\n");
        keys(&mut v, &mut d, "u");
        assert_eq!(d.buf.line_text(1), "cuatro cinco");
        keys(&mut v, &mut d, "gg0ciwUNO\x1b");
        assert_eq!(d.buf.line_text(0), "UNO tres");
        assert_eq!(v.mode, Mode::Normal);
        keys(&mut v, &mut d, "j0.");
        assert_eq!(d.buf.line_text(1), "UNO cinco");
        keys(&mut v, &mut d, "yyp");
        assert_eq!(d.buf.line_text(2), "UNO cinco");
        keys(&mut v, &mut d, "ggVjd");
        assert_eq!(d.buf.line_text(0), "UNO cinco");
        // :N va a la línea N; :$ a la última.
        let mut d = doc(&(1..=200).map(|i| format!("l{i}\n")).collect::<String>());
        keys(&mut v, &mut d, ":110\r");
        assert_eq!(d.buf.line_of(d.caret), 109);
        assert!(v.msg.is_none());
        keys(&mut v, &mut d, ":$\r");
        assert_eq!(d.buf.line_of(d.caret), 200);
    }

    #[test]
    fn objetos_y_sustituir() {
        let mut v = Vim::default();
        let mut d = doc("f(a, \"hola mundo\", b)\n");
        keys(&mut v, &mut d, "fhci\"adiós\x1b");
        assert_eq!(d.buf.line_text(0), "f(a, \"adiós\", b)");
        keys(&mut v, &mut d, "0f(di(");
        assert_eq!(d.buf.line_text(0), "f()");
        let mut d = doc("a a a\na\n");
        keys(&mut v, &mut d, ":%s/a/b/g\r");
        assert_eq!(d.buf.text(), "b b b\nb\n");
        keys(&mut v, &mut d, "gg3x");
        assert_eq!(d.buf.line_text(0), " b");
        let mut d = doc("x = 9;\n");
        let ctx = egui::Context::default();
        let ev = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers { ctrl: true, command: true, ..Default::default() } };
        v.handle(&mut d, &ev, &ctx, 20, 0);
        assert_eq!(d.buf.line_text(0), "x = 10;");
    }

    #[test]
    fn visual_de_lineas() {
        let mut v = Vim::default();
        let mut d = doc("a\nb\nc\nd\n");
        keys(&mut v, &mut d, "Gk");
        keys(&mut v, &mut d, "ggjVj>");
        assert_eq!(d.buf.text(), "a\n    b\n    c\nd\n");
        keys(&mut v, &mut d, "ggvjly");
        assert_eq!(v.reg, "a\n  ");
    }
}
