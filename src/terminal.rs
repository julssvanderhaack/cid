//! La terminal integrada: el emulador de Alacritty (alacritty_terminal) con
//! su pty, dibujado con los colores ANSI del tema.

use crate::theme::{alpha, mix, Theme};
use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as AColor, CursorShape, NamedColor};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Proxy {
    ctx: egui::Context,
    tx: Sender<TermEvent>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: TermEvent) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

struct Size {
    cols: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct TermPane {
    pub(crate) term: Arc<FairMutex<Term<Proxy>>>,
    sender: EventLoopSender,
    rx: Receiver<TermEvent>,
    cols: usize,
    lines: usize,
    pub exited: bool,
    pub title: String,
    scroll_acc: f32,
    /// La carpeta donde arrancó: las rutas relativas de la salida, desde ella.
    pub cwd: std::path::PathBuf,
    /// El número del proceso que hay dentro.
    pub pid: Option<u32>,
    /// Lo pulsado con Ctrl: un `fichero:línea` o una dirección web.
    pub link: Option<TermLink>,
    /// Se ha pulsado con el botón derecho: dónde poner el menú.
    pub menu_at: Option<Pos2>,
    /// Y sobre qué orden.
    pub menu_order: Option<u64>,
    /// Dónde empieza y cómo ha acabado cada orden.
    pub orders: crate::orders::Orders,
    /// Hay a quién pedirle que arregle la que falla, y si se le ha pedido.
    pub can_fix: bool,
    pub fix: Option<u64>,
}

pub enum TermLink {
    File(std::path::PathBuf, usize, usize),
    Url(String),
}

impl TermPane {
    pub fn new(ctx: &egui::Context, cwd: &Path) -> std::io::Result<Self> {
        Self::with_command(ctx, cwd, None)
    }

    /// Una terminal que ejecuta `program args` (p. ej. `ssh …`) en vez del shell.
    pub fn with_command(ctx: &egui::Context, cwd: &Path, command: Option<(String, Vec<String>)>) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let proxy = Proxy { ctx: ctx.clone(), tx };
        let (cols, lines) = (80usize, 24usize);
        let mut env = HashMap::new();
        env.insert("TERM".to_string(), "xterm-256color".to_string());
        env.insert("COLORTERM".to_string(), "truecolor".to_string());
        // En Windows los argumentos van en una sola línea: entre comillas los
        // de un programa (ssh…), tal cual la orden que se le da a `cmd`.
        #[cfg(windows)]
        let escape = command.as_ref().is_some_and(|(p, _)| !p.eq_ignore_ascii_case("cmd"));
        #[cfg(not(windows))]
        let command = crate::apart::shell(command.or_else(crate::orders::shell));
        // (en Windows tiene un campo más: el de aquí abajo)
        #[allow(unused_mut, clippy::needless_update)]
        let mut options = tty::Options {
            shell: command.map(|(p, a)| tty::Shell::new(p, a)),
            working_directory: Some(cwd.to_path_buf()),
            drain_on_exit: false,
            env,
            ..Default::default()
        };
        #[cfg(windows)]
        {
            options.escape_args = escape;
        }
        let ws = WindowSize { num_lines: lines as u16, num_cols: cols as u16, cell_width: 8, cell_height: 16 };
        let pty = tty::new(&options, ws, 0)?;
        #[cfg(not(windows))]
        let pid = Some(pty.child().id());
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map(|p| p.get());
        let config = Config { scrolling_history: 10_000, ..Default::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &Size { cols, lines }, proxy.clone())));
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();
        Ok(Self { term, sender, rx, cols, lines, exited: false, title: String::new(), scroll_acc: 0.0, cwd: cwd.to_path_buf(), pid, link: None, menu_at: None, menu_order: None, orders: Default::default(), can_fix: false, fix: None })
    }

    /// Lo elegido con el ratón.
    pub fn selected(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.trim().is_empty())
    }

    /// Las últimas `n` líneas, contando las que ya se han ido por arriba. De
    /// un programa a pantalla completa, lo que se ve.
    pub fn recent(&self, n: usize) -> Vec<String> {
        use alacritty_terminal::grid::Dimensions;
        let term = self.term.lock();
        let g = term.grid();
        let last = if term.mode().contains(TermMode::ALT_SCREEN) { g.screen_lines() as i32 - 1 } else { g.cursor.point.line.0 };
        let first = (last + 1 - n as i32).max(-(g.history_size() as i32));
        (first..=last)
            .map(|l| {
                let row = &g[Line(l)];
                let t: String = (0..g.columns()).map(|c| row[Column(c)].c).map(|c| if c == '\0' { ' ' } else { c }).collect();
                t.trim_end().to_string()
            })
            .collect()
    }

    /// Si las flechas se mandan «de aplicación» (lo pide el programa).
    pub fn app_cursor(&self) -> bool {
        self.term.lock().mode().contains(TermMode::APP_CURSOR)
    }

    /// La pantalla de un programa que la usa entera (un menú, un juego…), con
    /// lo resaltado entre ⟦ ⟧: en el texto pelado no se sabría qué opción está
    /// elegida. `None` si el programa solo va escribiendo líneas.
    pub fn screen(&self) -> Option<Vec<String>> {
        use alacritty_terminal::grid::Dimensions;
        let term = self.term.lock();
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let g = term.grid();
        let rows: Vec<Vec<(char, AColor)>> = (0..g.screen_lines())
            .map(|l| {
                let cell = |c: usize| {
                    let c = &g[Line(l as i32)][Column(c)];
                    let wide = c.flags.contains(Flags::WIDE_CHAR_SPACER);
                    (if wide { '\u{200b}' } else { c.c }, if c.flags.contains(Flags::INVERSE) { c.fg } else { c.bg })
                };
                (0..g.columns()).map(cell).collect()
            })
            .collect();
        Some(marked(&rows))
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.sender.send(Msg::Input(bytes.into()));
        }
    }

    /// Lo que hay que atender aunque no se esté viendo: hay programas que le
    /// preguntan cosas a la terminal y se quedan esperando.
    pub fn tick(&mut self) {
        self.pump();
    }

    fn pump(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                TermEvent::PtyWrite(s) => self.write(s.into_bytes()),
                TermEvent::Title(t) => self.title = t,
                TermEvent::Wakeup => self.orders.dirty = true,
                TermEvent::Exit | TermEvent::ChildExit(_) => self.exited = true,
                _ => {}
            }
        }
    }

    fn color(c: AColor, t: &Theme, bg: bool) -> Color32 {
        match c {
            AColor::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
            AColor::Indexed(i) => indexed(i, t),
            AColor::Named(n) => match n {
                NamedColor::Foreground | NamedColor::BrightForeground => t.fg,
                NamedColor::DimForeground => t.muted,
                NamedColor::Background => t.surface,
                NamedColor::Cursor => t.fg,
                other => {
                    let i = other as usize;
                    if i < 16 {
                        t.ansi[i]
                    } else if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) {
                        mix(t.ansi[i - NamedColor::DimBlack as usize], t.surface, 0.35)
                    } else if bg {
                        t.surface
                    } else {
                        t.fg
                    }
                }
            },
        }
    }

    /// Otro tamaño para la rejilla (al programa se le dice aparte).
    pub(crate) fn resize(&mut self, cols: usize, lines: usize) {
        self.cols = cols;
        self.lines = lines;
        self.term.lock().resize(Size { cols, lines });
        self.orders.dirty = true;
    }

    /// Dibuja la terminal en `rect` y, con el teclado (`focused`), le manda
    /// lo que se escribe. Devuelve true si se ha hecho clic en ella.
    /// Con `live` apagado (hay un menú o un cuadro abierto) se ve, pero no
    /// hace caso al ratón.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, t: &Theme, font_size: f32, focused: bool, live: bool) -> bool {
        self.pump();
        let font = FontId::new(font_size, FontFamily::Monospace);
        let bold = FontId::new(font_size, FontFamily::Name("mono-bold".into()));
        let (cw, lh) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let lh = lh.ceil();
        let pad = 6.0;
        let inner = rect.shrink(pad);
        let cols = ((inner.width() / cw).floor() as usize).max(2);
        let lines = ((inner.height() / lh).floor() as usize).max(1);
        if cols != self.cols || lines != self.lines {
            self.resize(cols, lines);
            let _ = self.sender.send(Msg::Resize(WindowSize {
                num_lines: lines as u16,
                num_cols: cols as u16,
                cell_width: cw as u16,
                cell_height: lh as u16,
            }));
        }
        self.orders_tick(ui.ctx());

        let resp = ui.interact(rect, ui.scope_id().with("term"), if live { Sense::click_and_drag() } else { Sense::hover() });
        let clicked = resp.clicked() || resp.drag_started();
        if live && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }

        let cell_at = |p: Pos2, offset: usize| -> (Point, Side) {
            let col = (((p.x - inner.left()) / cw).floor().max(0.0) as usize).min(cols - 1);
            let row = (((p.y - inner.top()) / lh).floor().max(0.0) as usize).min(lines - 1);
            let frac = (p.x - inner.left()) / cw - col as f32;
            (Point::new(Line(row as i32 - offset as i32), Column(col)), if frac < 0.5 { Side::Left } else { Side::Right })
        };

        let mut term = self.term.lock();
        let offset = term.grid().display_offset();
        let mode = *term.mode();

        // El ratón: seleccionar arrastrando, y la rueda por el historial.
        if let Some(p) = resp.interact_pointer_pos() {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                let (pt, side) = cell_at(origin, offset);
                term.selection = Some(Selection::new(SelectionType::Simple, pt, side));
            }
            if resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary) {
                let (pt, side) = cell_at(p, offset);
                if let Some(sel) = term.selection.as_mut() {
                    sel.update(pt, side);
                }
            } else if resp.double_clicked() {
                let (pt, side) = cell_at(p, offset);
                term.selection = Some(Selection::new(SelectionType::Semantic, pt, side));
            } else if resp.clicked() {
                term.selection = None;
            }
        }
        let mut menu_line = None;
        if resp.secondary_clicked() {
            self.menu_at = resp.interact_pointer_pos();
            menu_line = self.menu_at.map(|p| cell_at(p, offset).0.line);
        }
        // Con Ctrl, los `fichero:línea` y las direcciones se subrayan y se abren al pulsar.
        let mut hot: Option<(usize, usize, usize)> = None;
        if let (Some(p), true) = (resp.hover_pos().filter(|_| live), ui.input(|i| i.modifiers.command)) {
            let (pt, _) = cell_at(p, offset);
            let row = &term.grid()[pt.line];
            let text: String = (0..cols).map(|c| row[Column(c)].c).map(|c| if c == '\0' { ' ' } else { c }).collect();
            let col = pt.column.0;
            let vrow = (pt.line.0 + offset as i32) as usize;
            let file = crate::tasks::file_refs(&text).into_iter().find(|r| r.0 <= col && col < r.1);
            let url = crate::tasks::url_refs(&text).into_iter().find(|r| r.0 <= col && col < r.1);
            if let Some((a, b, path, ln, c)) = file {
                hot = Some((vrow, a, b));
                if resp.clicked() {
                    let p = std::path::PathBuf::from(crate::dialogs::expand_home(&path));
                    self.link = Some(TermLink::File(if p.is_absolute() { p } else { self.cwd.join(p) }, ln, c));
                }
            } else if let Some((a, b, u)) = url {
                hot = Some((vrow, a, b));
                if resp.clicked() {
                    self.link = Some(TermLink::Url(u));
                }
            }
            if hot.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        let mut out: Vec<u8> = Vec::new();
        if live && resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta().y);
            if dy != 0.0 {
                self.scroll_acc += dy / lh;
                let n = self.scroll_acc.trunc() as i32;
                self.scroll_acc -= n as f32;
                if n != 0 {
                    if mode.contains(TermMode::ALT_SCREEN) {
                        let seq: &[u8] = if n > 0 { b"\x1bOA" } else { b"\x1bOB" };
                        for _ in 0..n.unsigned_abs().min(20) {
                            out.extend_from_slice(seq);
                        }
                    } else {
                        term.scroll_display(Scroll::Delta(n));
                    }
                }
            }
        }

        // El teclado.
        if focused {
            let events = ui.input(|i| i.events.clone());
            let alt = ui.input(|i| i.modifiers.alt);
            for ev in events {
                match ev {
                    egui::Event::Text(s) => {
                        if alt {
                            out.push(0x1b);
                        }
                        out.extend_from_slice(s.as_bytes());
                    }
                    egui::Event::Paste(s) => {
                        paste_bytes(&mut out, &s, mode.contains(TermMode::BRACKETED_PASTE));
                    }
                    egui::Event::Key { key: Key::V, pressed: true, modifiers, .. } if modifiers.ctrl && modifiers.shift && !modifiers.alt => {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    egui::Event::Key { key: Key::C, pressed: true, modifiers, .. } if modifiers.ctrl && modifiers.shift && !modifiers.alt => {
                        if let Some(text) = term.selection_to_string().filter(|s| !s.is_empty()) {
                            ui.ctx().copy_text(text);
                            term.selection = None;
                        }
                    }
                    egui::Event::Copy => match term.selection_to_string() {
                        Some(s) if !s.is_empty() => {
                            ui.ctx().copy_text(s);
                            term.selection = None;
                        }
                        _ => out.push(0x03),
                    },
                    egui::Event::Cut => out.push(0x18),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if let Some(b) = key_bytes(key, modifiers, mode.contains(TermMode::APP_CURSOR)) {
                            out.extend_from_slice(&b);
                        }
                    }
                    _ => {}
                }
            }
            if !out.is_empty() {
                self.orders.at = None;
                if offset != 0 {
                    term.scroll_display(Scroll::Bottom);
                }
            }
        }

        // El dibujo.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.surface);
        // Las órdenes: una raya al empezar cada una, del color de cómo ha acabado.
        let shown = if mode.contains(TermMode::ALT_SCREEN) { vec![] } else { self.orders_shown(term.grid()) };
        for (v, n, st) in &shown {
            use crate::orders::State;
            let y = inner.top() + *v as f32 * lh;
            if self.orders.at == Some(*n) {
                painter.rect_filled(Rect::from_min_size(Pos2::new(rect.left(), y), egui::vec2(rect.width(), lh)), 0.0, alpha(t.accent, 0.12));
            }
            let color = match st {
                Some(State::Done(0)) => alpha(t.green, 0.7),
                Some(State::Done(_)) => t.red,
                Some(State::Running) => t.accent,
                None => continue,
            };
            painter.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 1.0, y + 1.0), egui::vec2(3.0, lh - 2.0)), 1.0, color);
        }
        let content = term.renderable_content();
        let sel = content.selection;
        let cursor = content.cursor;
        let disp = content.display_offset as i32;
        let sel_bg = alpha(t.accent, 0.35);

        struct Run {
            col: usize,
            text: String,
            fg: Color32,
            bold: bool,
            italic: bool,
            underline: bool,
        }
        let mut row = i32::MIN;
        let mut runs: Vec<Run> = Vec::new();
        let flush = |row: i32, runs: &mut Vec<Run>| {
            if runs.is_empty() {
                return;
            }
            let y = inner.top() + row as f32 * lh;
            for r in runs.drain(..) {
                let mut fmt = TextFormat::simple(if r.bold { bold.clone() } else { font.clone() }, r.fg);
                fmt.italics = r.italic;
                if r.underline {
                    fmt.underline = Stroke::new(1.0, r.fg);
                }
                let galley = painter.layout_job(LayoutJob::single_section(r.text, fmt));
                painter.galley(Pos2::new(inner.left() + r.col as f32 * cw, y), galley, r.fg);
            }
        };
        for cell in content.display_iter {
            let vrow = cell.point.line.0 + disp;
            if vrow < 0 || vrow >= lines as i32 {
                continue;
            }
            if vrow != row {
                flush(row, &mut runs);
                row = vrow;
            }
            let col = cell.point.column.0;
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let mut fg = Self::color(cell.fg, t, false);
            let mut bg = Self::color(cell.bg, t, true);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::DIM) {
                fg = mix(fg, bg, 0.4);
            }
            let selected = sel.is_some_and(|s| s.contains(cell.point));
            let w = if flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
            let cell_rect = Rect::from_min_size(
                Pos2::new(inner.left() + col as f32 * cw, inner.top() + vrow as f32 * lh),
                egui::vec2(cw * w, lh),
            );
            if bg != t.surface {
                painter.rect_filled(cell_rect, 0.0, bg);
            }
            if selected {
                painter.rect_filled(cell_rect, 0.0, sel_bg);
            }
            let c = cell.c;
            if c == ' ' || c == '\0' || flags.contains(Flags::HIDDEN) {
                continue;
            }
            let (b, it, ul) =
                (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC), flags.intersects(Flags::ALL_UNDERLINES));
            // Lo que no es ASCII va en su propia celda, para que la rejilla no se descuadre.
            let joinable = c.is_ascii();
            match runs.last_mut() {
                Some(r)
                    if joinable
                        && r.fg == fg
                        && r.bold == b
                        && r.italic == it
                        && r.underline == ul
                        && r.text.is_ascii()
                        && r.col + r.text.len() == col =>
                {
                    r.text.push(c)
                }
                _ => runs.push(Run { col, text: c.to_string(), fg, bold: b, italic: it, underline: ul }),
            }
        }
        flush(row, &mut runs);
        if let Some((r, a, b)) = hot {
            let y = inner.top() + (r as f32 + 1.0) * lh - 1.5;
            painter.hline(inner.left() + a as f32 * cw..=inner.left() + b as f32 * cw, y, Stroke::new(1.0, t.accent));
        }

        // El cursor.
        let crow = cursor.point.line.0 + disp;
        if cursor.shape != CursorShape::Hidden && crow >= 0 && crow < lines as i32 {
            let r = Rect::from_min_size(
                Pos2::new(inner.left() + cursor.point.column.0 as f32 * cw, inner.top() + crow as f32 * lh),
                egui::vec2(cw, lh),
            );
            if focused {
                match cursor.shape {
                    CursorShape::Beam => {
                        painter.rect_filled(Rect::from_min_size(r.min, egui::vec2(2.0, lh)), 0.0, t.fg);
                    }
                    CursorShape::Underline => {
                        painter.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 2.0), r.max), 0.0, t.fg);
                    }
                    _ => {
                        painter.rect_filled(r, 0.0, alpha(t.fg, 0.75));
                    }
                }
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, t.fg), StrokeKind::Inside);
            }
        }
        // La última que ha fallado: que la arregle el agente. (130: se cortó con Ctrl+C.)
        let bad = |st: &Option<crate::orders::State>| matches!(st, Some(crate::orders::State::Done(c)) if !matches!(c, 0 | 130));
        if let Some((v, n, _)) = shown.iter().find(|(_, n, st)| self.can_fix && self.orders.newest == Some(*n) && bad(st)) {
            let small = FontId::new((font_size * 0.85).round(), FontFamily::Proportional);
            let g = painter.layout_no_wrap(crate::i18n::tr("Que lo arregle el agente").into_owned(), small, t.on_accent);
            let size = egui::vec2(g.size().x + 14.0, lh);
            let r = Rect::from_min_size(Pos2::new(inner.right() - size.x, inner.top() + *v as f32 * lh), size);
            let b = ui.interact(r, ui.scope_id().with("term-fix"), if live { Sense::click() } else { Sense::hover() });
            painter.rect_filled(r, 4.0, if b.hovered() { t.accent } else { mix(t.accent, t.surface, 0.2) });
            painter.galley(r.center() - g.size() * 0.5, g, t.on_accent);
            if b.hovered() && live {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if b.clicked() {
                self.fix = Some(*n);
            }
        }
        drop(term);
        if let Some(l) = menu_line {
            self.menu_order = self.order_at(l);
        }
        self.write(out);
        clicked
    }
}

impl Drop for TermPane {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

/// Las filas como texto, con los trozos de fondo distinto entre ⟦ ⟧. Los fondos
/// que ocupan mucho no destacan nada: son el de la pantalla o el de un cuadro.
fn marked(rows: &[Vec<(char, AColor)>]) -> Vec<String> {
    let mut count: Vec<(AColor, usize)> = vec![];
    for (_, bg) in rows.iter().flatten() {
        match count.iter_mut().find(|c| c.0 == *bg) {
            Some(c) => c.1 += 1,
            None => count.push((*bg, 1)),
        }
    }
    let all: usize = count.iter().map(|c| c.1).sum();
    let plain = |bg: AColor| count.iter().any(|c| c.0 == bg && c.1 * 100 >= all * 15);
    let line = |row: &Vec<(char, AColor)>| {
        let mut out = String::new();
        for run in row.chunk_by(|a, b| a.1 == b.1) {
            let text: String = run.iter().map(|c| if c.0 == '\0' { ' ' } else { c.0 }).filter(|c| *c != '\u{200b}').collect();
            if plain(run[0].1) || text.trim().is_empty() {
                out.push_str(&text);
            } else {
                out.push_str(&format!("⟦{text}⟧"));
            }
        }
        out.trim_end().to_string()
    };
    let mut v: Vec<String> = rows.iter().map(line).collect();
    while v.last().is_some_and(String::is_empty) {
        v.pop();
    }
    v
}

/// Los 256 colores de xterm: los 16 del tema, el cubo de 6×6×6 y los grises.
fn indexed(i: u8, t: &Theme) -> Color32 {
    match i {
        0..=15 => t.ansi[i as usize],
        16..=231 => {
            let i = i - 16;
            let ch = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(ch(i / 36), ch((i / 6) % 6), ch(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

/// En modo delimitado se envía texto con LF, sin simular Intro en cada línea.
/// Sin delimitadores el terminal necesita CR, como al pulsar Intro.
fn paste_bytes(out: &mut Vec<u8>, text: &str, bracketed: bool) {
    let text = crate::cliphist::line_endings(text);
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
        // ESC y Ctrl+C no pueden interrumpir el bloque pegado.
        out.extend(text.bytes().filter(|&b| b != 0x1b && b != 3));
        out.extend_from_slice(b"\x1b[201~");
    } else {
        out.extend(text.bytes().map(|b| if b == b'\n' { b'\r' } else { b }));
    }
}

/// Lo que una tecla manda a la terminal (lo imprimible llega como texto).
pub fn key_bytes(key: Key, m: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let csi = |c: char| -> Vec<u8> {
        let modn = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
        if modn > 1 {
            format!("\x1b[1;{modn}{c}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        let modn = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
        if modn > 1 {
            format!("\x1b[{n};{modn}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    Some(match key {
        Key::Enter => {
            if m.alt {
                vec![0x1b, b'\r']
            } else {
                vec![b'\r']
            }
        }
        Key::Tab => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                vec![b'\t']
            }
        }
        Key::Backspace => {
            if m.ctrl {
                vec![0x17]
            } else if m.alt {
                vec![0x1b, 0x7f]
            } else {
                vec![0x7f]
            }
        }
        Key::Escape => vec![0x1b],
        Key::ArrowUp => csi('A'),
        Key::ArrowDown => csi('B'),
        Key::ArrowRight => csi('C'),
        Key::ArrowLeft => csi('D'),
        Key::Home => csi('H'),
        Key::End => csi('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => b"\x1bOP".to_vec(),
        Key::F2 => b"\x1bOQ".to_vec(),
        Key::F3 => b"\x1bOR".to_vec(),
        Key::F4 => b"\x1bOS".to_vec(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F12 => tilde(24),
        Key::Space if m.ctrl => vec![0],
        _ if m.ctrl && !m.shift => {
            let name = key.name();
            let b = name.as_bytes();
            if b.len() == 1 && b[0].is_ascii_uppercase() {
                let mut v = vec![b[0] & 0x1f];
                if m.alt {
                    v.insert(0, 0x1b);
                }
                v
            } else {
                match key {
                    Key::OpenBracket => vec![0x1b],
                    Key::Backslash => vec![0x1c],
                    Key::CloseBracket => vec![0x1d],
                    Key::Minus => vec![0x1f],
                    _ => return None,
                }
            }
        }
        _ => return None,
    })
}

#[test]
fn lo_resaltado_se_ve_en_el_texto() {
    let c = |i: u8| AColor::Indexed(i);
    let row = |t: &str, bg: &dyn Fn(usize) -> AColor| -> Vec<(char, AColor)> { format!("{t:<20}").chars().enumerate().map(|(i, l)| (l, bg(i))).collect() };
    // Un cuadro gris sobre azul, con una opción en rojo.
    let grey = |i: usize| if (2..18).contains(&i) { c(7) } else { c(4) };
    let sel = |i: usize| if (4..10).contains(&i) { c(1) } else { grey(i) };
    let rows = [row("", &|_| c(4)), row("    Abrir", &grey), row("    Salir", &sel), row("    Nada", &grey), row("", &|_| c(4))];
    assert_eq!(marked(&rows), ["", "    Abrir", "    ⟦Salir ⟧", "    Nada"]);
}

#[test]
fn pegar_bloque_en_terminal() {
    let mut out = Vec::new();
    paste_bytes(&mut out, "uno\r\n\r\ndos\rtres\n", true);
    assert_eq!(out, b"\x1b[200~uno\n\ndos\ntres\n\x1b[201~");
    out.clear();
    paste_bytes(&mut out, "uno\r\n\r\ndos\rtres\n", false);
    assert_eq!(out, b"uno\r\rdos\rtres\r");
    out.clear();
    paste_bytes(&mut out, "abc\x1b[201~\x03\nfin", true);
    assert_eq!(out, b"\x1b[200~abc[201~\nfin\x1b[201~");
}
