//! El chat paralelo (`/btw`), en su columna junto al chat principal, como en
//! la extensión de VS Code. Cada pregunta la contesta otra CLI de Claude con
//! una copia de la conversación principal tal como esté en ese momento, sin
//! herramientas y sin guardarse, así que se puede preguntar mientras la de
//! verdad sigue trabajando. Lo hablado aquí va en cada pregunta nueva, para
//! poder seguir el hilo, y nunca entra en la principal.

use crate::agent::{claude, find_cli};
use crate::app::{Action, App};
use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::widgets::{icon_button, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Ui};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

/// Lo que va llegando de la CLI.
#[derive(Debug, PartialEq)]
enum Ev {
    Delta(String),
    /// El final: la respuesta entera o el error.
    Done(Result<String, String>),
}

/// La pregunta que se está contestando. Al soltarla, se mata a su CLI.
struct Job {
    rx: Receiver<Ev>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            crate::sys::kill_tree(&mut c);
            let _ = c.wait();
        }
    }
}

struct Turn {
    q: String,
    a: String,
    error: Option<String>,
    /// La respuesta leída como Markdown, y de cuánto texto.
    md: Option<((usize, bool), Vec<crate::preview::Block>)>,
}

#[derive(Default)]
pub struct SideChat {
    pub open: bool,
    turns: Vec<Turn>,
    job: Option<Job>,
    input: String,
    input_h: f32,
    pub focus_input: bool,
    /// Lo elegido con el ratón en sus mensajes.
    pub sel: crate::viewsel::TextSel,
    /// Ctrl+C y Ctrl+A son de aquí y no de la conversación principal.
    pub keys: bool,
    scroll_to: Option<f32>,
}

impl SideChat {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Al cambiar de conversación principal: la charla de aquí era sobre la
    /// de antes.
    pub fn clear(&mut self) {
        *self = SideChat { open: self.open, ..Default::default() };
    }

    /// Recoge lo que haya llegado.
    pub fn tick(&mut self) {
        let Some(job) = &self.job else { return };
        let mut done = false;
        for ev in job.rx.try_iter() {
            let Some(turn) = self.turns.last_mut() else { break };
            match ev {
                Ev::Delta(t) => turn.a.push_str(&t),
                Ev::Done(r) => {
                    match r {
                        Ok(a) if !a.is_empty() => turn.a = a,
                        Ok(_) => {}
                        Err(e) => turn.error = Some(e),
                    }
                    done = true;
                }
            }
        }
        if done {
            self.job = None;
        }
    }

    fn stop(&mut self) {
        if self.job.take().is_some() {
            if let Some(t) = self.turns.last_mut() {
                t.error = Some(tr("Parado").into_owned());
            }
        }
    }

    /// Lo que se le manda: el encargo, lo ya hablado aquí y la pregunta.
    fn prompt(&self, q: &str) -> String {
        let mut p = String::from("[Chat paralelo, al margen de la tarea principal: contesta breve, sin herramientas y sin cambiar nada; no sigas con la tarea aquí.]\n\n");
        let done: Vec<&Turn> = self.turns.iter().filter(|t| t.error.is_none() && !t.a.is_empty()).collect();
        if !done.is_empty() {
            p.push_str("Lo hablado hasta ahora en este chat paralelo:\n\n");
            for t in done {
                p.push_str(&format!("<pregunta>\n{}\n</pregunta>\n<respuesta>\n{}\n</respuesta>\n\n", t.q, t.a));
            }
            p.push_str("Pregunta de ahora:\n\n");
        }
        p.push_str(q);
        p
    }
}

/// Lo que dice una línea de `--output-format stream-json`.
fn read_line(line: &str) -> Option<Ev> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "stream_event" if v["event"]["delta"]["type"] == "text_delta" => Some(Ev::Delta(v["event"]["delta"]["text"].as_str()?.to_string())),
        "result" => {
            let text = v["result"].as_str().unwrap_or("").trim().to_string();
            Some(Ev::Done(if v["is_error"] == true { Err(if text.is_empty() { "error".into() } else { text }) } else { Ok(text) }))
        }
        _ => None,
    }
}

impl App {
    /// Si el chat paralelo se ve (junto a la barra del agente).
    pub(crate) fn side_chat_shown(&self) -> bool {
        self.settings.agent_panel && self.agent.open && self.agent.side.open && self.agent.is_claude()
    }

    /// El botón de la cabecera: abrirlo o cerrarlo (la charla se conserva).
    pub(crate) fn toggle_side_chat(&mut self) {
        let side = &mut self.agent.side;
        side.open = !side.open;
        if side.open {
            side.focus_input = true;
        } else {
            side.keys = false;
            self.agent.focus_input = true;
        }
    }

    /// «/btw …»: lo abre y pregunta. Sin pregunta, o si aún está contestando
    /// la anterior, la deja en su caja.
    pub(crate) fn ask_side(&mut self, q: String, ctx: &egui::Context) {
        self.agent.side.open = true;
        if q.is_empty() || self.agent.side.busy() {
            if !q.is_empty() {
                self.agent.side.input = q;
            }
            self.agent.side.focus_input = true;
            return;
        }
        let prompt = self.agent.side.prompt(&q);
        self.agent.side.turns.push(Turn { q, a: String::new(), error: None, md: None });
        match self.spawn_side(prompt, ctx) {
            Ok(job) => self.agent.side.job = Some(job),
            Err(e) => {
                if let Some(t) = self.agent.side.turns.last_mut() {
                    t.error = Some(e);
                }
            }
        }
    }

    fn spawn_side(&self, prompt: String, ctx: &egui::Context) -> Result<Job, String> {
        let cli = find_cli(self.settings.agent_cli.trim()).ok_or_else(|| tr("No se encuentra Claude Code").into_owned())?;
        let mut cmd = claude::command(&cli);
        cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", "", "--strict-mcp-config", "--no-session-persistence"]);
        if !self.settings.agent_model.is_empty() {
            cmd.args(["--model", &self.settings.agent_model]);
        }
        if let Some(sid) = &self.agent.session {
            cmd.args(["--resume", sid, "--fork-session"]);
        }
        cmd.current_dir(&self.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let (stdin, out, err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let child = Arc::new(Mutex::new(Some(child)));
        // La pregunta va por la entrada: con lo ya hablado puede ser larga
        // para la línea de órdenes.
        std::thread::spawn(move || {
            if let Some(mut s) = stdin {
                let _ = s.write_all(prompt.as_bytes());
            }
        });
        let errors = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut e) = err {
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let mut done = false;
            for line in out.into_iter().flat_map(|o| BufReader::new(o).lines().map_while(Result::ok)) {
                if let Some(ev) = read_line(&line) {
                    done |= matches!(ev, Ev::Done(_));
                    if tx.send(ev).is_err() {
                        return;
                    }
                    c2.request_repaint();
                }
            }
            if !done {
                let e = errors.join().unwrap_or_default();
                let _ = tx.send(Ev::Done(Err(e.trim().lines().last().unwrap_or("error").to_string())));
                c2.request_repaint();
            }
        });
        Ok(Job { rx, child })
    }

    /// Dónde va el chat paralelo, si se ve: en su columna a la izquierda del
    /// principal (quitándole sitio a `main`) o, si no cabe, en la mitad de
    /// abajo de la barra del agente.
    pub(crate) fn side_chat_rect(&self, main: &mut Rect, agent: &mut Rect) -> Option<Rect> {
        if !self.side_chat_shown() {
            return None;
        }
        let w = self.settings.side_chat_width.min(main.width() - 300.0);
        if w >= 260.0 {
            let r = Rect::from_min_max(pos2(main.right() - w, agent.top()), pos2(main.right(), agent.bottom()));
            main.max.x -= w;
            return Some(r);
        }
        let mid = (agent.top() + agent.height() * 0.55).round();
        let r = Rect::from_min_max(pos2(agent.left(), mid), agent.max);
        agent.max.y = mid;
        Some(r)
    }

    /// Lo pinta y, en columna, deja cambiar su ancho arrastrando el borde.
    pub(crate) fn side_chat(&mut self, ui: &mut Ui, rect: Rect, agent: Rect, lk: &Look) {
        // Cerrado en este mismo fotograma (desde el principal): nada.
        if !self.side_chat_shown() {
            return;
        }
        self.side_chat_panel(ui, rect, lk);
        if rect.right() > agent.left() + 1.0 {
            ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, lk.t.border));
            return;
        }
        let grip = Rect::from_min_max(pos2(rect.left() - 3.0, rect.top()), pos2(rect.left() + 3.0, rect.bottom()));
        let r = ui.interact(grip, Id::unique("side-grip"), egui::Sense::drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            self.settings.side_chat_width = (self.settings.side_chat_width - r.drag_delta().x).clamp(260.0, 900.0);
        }
        if r.drag_stopped() {
            self.settings.save();
        }
    }

    /// La columna del chat paralelo.
    pub(crate) fn side_chat_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let color = self.agent.color();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        p.vline(rect.left(), rect.y_range(), egui::Stroke::new(1.0, t.border));
        // La cabecera, como la del principal.
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), (s * 2.6).round()));
        let bw = (s * 2.0).round();
        crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(head.left() + 18.0, head.center().y), vec2(s * 1.2, s * 1.2)), Icon::Split, color, color);
        let title = crate::widgets::elide(&p, &tr("Chat paralelo"), ui_bold(s), head.width() - 36.0 - 2.0 * (bw + 4.0) - 8.0);
        p.text(pos2(head.left() + 34.0, head.center().y), Align2::LEFT_CENTER, title, ui_bold(s), t.fg);
        let mut x = head.right() - 8.0 - bw;
        let close = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
        if icon_button(ui, close, Id::unique("side-close"), Icon::Close, lk, false, true).on_hover_text(tr("Cerrar el chat paralelo (no se borra)")).clicked() {
            self.toggle_side_chat();
            return;
        }
        x -= bw + 4.0;
        let new = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
        if icon_button(ui, new, Id::unique("side-new"), Icon::Plus, lk, false, true).on_hover_text(tr("Empezar de cero el chat paralelo")).clicked() {
            self.agent.side.clear();
            self.agent.side.focus_input = true;
        }
        p.hline(rect.x_range(), head.bottom(), egui::Stroke::new(1.0, t.border));
        let body = Rect::from_min_max(pos2(rect.left() + 1.0, head.bottom() + 1.0), rect.max);

        // La caja, abajo; crece con lo escrito.
        let pad = 8.0;
        let tb = (s * 1.9).round();
        let min_h = (s * 6.0).round();
        let input_h = (self.agent.side.input_h + pad * 2.0 + tb).clamp(min_h, (body.height() * 0.45).max(min_h)).round();
        let input = Rect::from_min_max(pos2(body.left() + 10.0, body.bottom() - input_h - 6.0), pos2(body.right() - 10.0, body.bottom() - 6.0));
        let list = Rect::from_min_max(body.min, pos2(body.right(), input.top() - 8.0));
        self.side_chat_messages(ui, list, lk);

        let id = Id::unique("side-input");
        let has_focus = ui.memory(|m| m.has_focus(id));
        if ui.interact(input, Id::unique("side-input-box"), egui::Sense::click()).clicked() {
            self.agent.side.focus_input = true;
        }
        p.rect_filled(input, lk.radius, t.raised);
        p.rect_stroke(input, lk.radius, egui::Stroke::new(1.0, if has_focus { t.accent } else { t.border }), egui::StrokeKind::Inside);
        let inner = Rect::from_min_max(input.min + vec2(pad, pad), pos2(input.right() - pad, input.bottom() - tb - 4.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let v = child.visuals_mut();
        v.extreme_bg_color = t.raised;
        v.override_text_color = Some(t.fg);
        v.selection.bg_fill = alpha(t.accent, 0.35);
        v.selection.stroke = egui::Stroke::new(1.0, t.accent);
        // Intro envía (con Mayús, otra línea); Esc para la respuesta. Las
        // teclas se cogen antes que la caja.
        let busy = self.agent.side.busy();
        let send = has_focus && crate::agentbox::take_key(&child, egui::Key::Enter, false);
        if has_focus && busy && crate::agentbox::take_key(&child, egui::Key::Escape, false) {
            self.agent.side.stop();
        }
        let hint = tr("Pregunta al margen (Enter envía)");
        let text = &mut self.agent.side.input;
        let out = egui::ScrollArea::vertical().id_salt("side-input-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            let w = ui.available_width();
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(id)
                    .hint_text(hint.as_ref())
                    .font(egui::FontId::new(s, egui::FontFamily::Proportional))
                    .desired_width(w)
                    .desired_rows(2)
                    .frame(egui::Frame::new()),
            )
        });
        let (response, text_h) = (out.inner, out.content_size.y);
        crate::widgets::text_edit_context_menu(response, id, text);
        if has_focus && busy {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() }));
        }
        if (text_h - self.agent.side.input_h).abs() > 0.5 {
            self.agent.side.input_h = text_h;
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.agent.side.focus_input) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        // Enviar o, mientras contesta, parar.
        let can_send = !busy && !self.agent.side.input.trim().is_empty();
        let r = Rect::from_min_size(pos2(input.right() - 4.0 - tb, input.bottom() - tb - 3.0), vec2(tb, tb));
        let on = busy || can_send;
        let resp = ui.interact(r, Id::unique("side-send"), if on { egui::Sense::click() } else { egui::Sense::hover() });
        let fill = if busy { t.fg } else { color };
        let bg = if !on { mix(t.raised, t.border, 0.5) } else if resp.hovered() { mix(fill, t.fg, 0.15) } else { fill };
        p.rect_filled(r.shrink(1.0), lk.radius.min(r.height() * 0.5), bg);
        let fg = if on { t.bg } else { t.muted };
        let side = (r.height() * 0.5).round();
        crate::widgets::draw_icon(&p, Rect::from_center_size(r.center(), vec2(side, side)), if busy { Icon::Stop } else { Icon::Up }, fg, fg);
        if on && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let clicked = on && resp.on_hover_text(tr(if busy { "Parar (Esc)" } else { "Enviar (Enter)" })).clicked();
        if clicked && busy {
            self.agent.side.stop();
        } else if (clicked || send) && can_send {
            let q = std::mem::take(&mut self.agent.side.input).trim().to_string();
            // «/btw» escrito aquí no hace falta, pero no estorba.
            let q = q.strip_prefix("/btw ").map(|r| r.trim().to_string()).unwrap_or(q);
            let ctx = ui.ctx().clone();
            self.ask_side(q, &ctx);
        }
    }

    fn side_chat_messages(&mut self, ui: &mut Ui, list: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let color = self.agent.color();
        let prop = egui::FontId::new(s, egui::FontFamily::Proportional);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(8.0, 6.0))));
        child.visuals_mut().override_text_color = Some(t.fg);
        child.visuals_mut().hyperlink_color = t.blue;
        child.style_mut().interaction.selectable_labels = false;
        if self.agent.side.turns.is_empty() {
            self.agent.side.sel.clear();
            let note = tr("Pregunta algo al margen: se contesta sin parar el chat principal. Ve esa conversación, pero no toca nada ni entra en ella.");
            let galley = ui.painter().layout(note.into_owned(), ui_font(s * 0.9), t.muted, (list.width() - 32.0).max(80.0));
            let at = pos2(list.center().x - galley.size().x * 0.5, list.center().y - galley.size().y * 0.5);
            ui.painter_at(list).galley(at, galley, t.muted);
            return;
        }
        let base = self.root.clone();
        let all = self.code.index.as_ref().map(|ix| ix.files.as_slice());
        let waiting = self.agent.side.busy();
        let last = self.agent.side.turns.len() - 1;
        for (i, turn) in self.agent.side.turns.iter_mut().enumerate() {
            let streaming = waiting && i == last;
            let key = (turn.a.len(), streaming);
            if turn.md.as_ref().is_none_or(|(k, _)| *k != key) {
                let mut b = crate::preview::markdown_blocks(&turn.a);
                crate::preview::linkify(&mut b, &|p| crate::links::exists(p, &base, all.filter(|_| !streaming)));
                turn.md = Some((key, b));
            }
        }
        let mut pieces: Vec<crate::viewsel::Piece> = Vec::new();
        let sel = self.agent.side.sel.range();
        let sel_col: Color32 = alpha(t.accent, 0.3);
        let mut area = egui::ScrollArea::vertical().id_salt("side-scroll").stick_to_bottom(true).auto_shrink([false, false]);
        if let Some(y) = self.agent.side.scroll_to.take() {
            area = crate::momentum::place(&mut child, area, y);
        }
        let (turns, pictures) = (&self.agent.side.turns, &mut self.agent.pictures);
        let shown = area.show(&mut child, |ui| {
            ui.set_width(list.width() - 16.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, turn) in turns.iter().enumerate() {
                egui::Frame::new().fill(alpha(t.accent, 0.14)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    crate::agent::sel_label(ui, &turn.q, prop.clone(), t.fg, &mut pieces, sel, sel_col);
                });
                if let Some((_, blocks)) = turn.md.as_ref().filter(|_| !turn.a.is_empty()) {
                    crate::preview::draw_compact(ui, blocks, lk, s, &base, pictures, &mut pieces, sel);
                }
                if let Some(e) = &turn.error {
                    ui.label(egui::RichText::new(e).font(prop.clone()).color(t.red));
                } else if waiting && i == last && turn.a.is_empty() {
                    ui.label(egui::RichText::new(tr("Pensando…")).italics().color(color));
                }
            }
        });
        // Elegir y copiar, como en el chat principal.
        let area = Rect::from_min_max(list.min, pos2(list.right() - 14.0, list.bottom()));
        let modal = self.menu.is_some() || self.dialog.is_some();
        let hot = !modal && ui.rect_contains_pointer(area);
        let out = self.agent.side.sel.interact(ui, area, hot, &pieces);
        let link = crate::links::take_hot(ui.ctx());
        if out.scroll != 0.0 {
            self.agent.side.scroll_to = Some((shown.state.clamped_offset().y + out.scroll).max(0.0));
        }
        if out.started {
            self.agent.keys = true;
            self.agent.side.keys = true;
            self.split.keys = false;
            // La caja donde se escribía suelta el teclado: si no, Ctrl+C era suyo.
            crate::app::release_focus(ui.ctx());
        }
        if let Some(at) = out.menu {
            self.view_menu(crate::viewsel::ViewMenu { at, copy: out.chosen, link: link.over, ..Default::default() }, crate::viewsel::Target::SideChat);
        }
        if let Some(url) = link.clicked {
            self.actions.push(Action::OpenAgentLink(url));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineas_de_la_cli() {
        let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Ho"}}}"#;
        assert_eq!(read_line(delta), Some(Ev::Delta("Ho".into())));
        assert_eq!(read_line(r#"{"type":"result","is_error":false,"result":" Hola "}"#), Some(Ev::Done(Ok("Hola".into()))));
        assert_eq!(read_line(r#"{"type":"result","is_error":true,"result":"sin sesión"}"#), Some(Ev::Done(Err("sin sesión".into()))));
        assert_eq!(read_line(r#"{"type":"system","subtype":"init"}"#), None);
        assert_eq!(read_line("no es json"), None);
    }

    #[test]
    fn lo_hablado_va_en_la_siguiente_pregunta() {
        let mut c = SideChat::default();
        assert!(c.prompt("¿una?").ends_with("\n\n¿una?"));
        c.turns.push(Turn { q: "¿una?".into(), a: "sí".into(), error: None, md: None });
        c.turns.push(Turn { q: "¿rota?".into(), a: String::new(), error: Some("x".into()), md: None });
        let p = c.prompt("¿dos?");
        assert!(p.contains("¿una?") && p.contains("sí") && p.ends_with("¿dos?"));
        assert!(!p.contains("¿rota?"));
        c.open = true;
        c.clear();
        assert!(c.open && c.turns.is_empty());
    }
}
