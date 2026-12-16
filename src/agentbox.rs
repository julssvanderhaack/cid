//! Lo de alrededor de la caja de escribir del panel de Claude, con ideas
//! de Claude Code: las órdenes «/» y los ficheros «@» con su menú, lo
//! escrito antes con ↑/↓, «!orden», la lista de tareas, el modo y el
//! esfuerzo, el contexto usado, exportar la conversación y todos los
//! cambios de la conversación en una sola comparación.

use crate::agent::{Msg, Role, CLAUDE};
use crate::app::{Action, App};
use crate::dialogs::{Menu, MenuItem};
use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::widgets::{elide, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Id, Key, Rect, Ui};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::channel;

/// Los modos de permisos, en el orden en que los recorre Shift+Tab:
/// (el de la CLI, el nombre corto, el del menú).
pub const MODES: &[(&str, &str, &str)] = &[
    ("default", "Preguntar", "Preguntar antes de cambiar nada"),
    ("acceptEdits", "Editar solo", "Editar ficheros sin preguntar"),
    ("plan", "Plan", "Plan: solo mirar y proponer"),
    ("bypassPermissions", "Todo", "Todo, sin preguntar"),
];

/// Cuánto piensa: (el de la CLI, el nombre).
pub const EFFORTS: &[(&str, &str)] = &[("", "Por defecto"), ("low", "Bajo"), ("medium", "Medio"), ("high", "Alto"), ("xhigh", "Muy alto"), ("max", "Máximo")];

/// Las órdenes «/» que se ofrecen siempre (las demás las dice la CLI).
const LOCAL: &[(&str, &str)] = &[
    ("clear", "Empezar una conversación nueva"),
    ("compact", "Resumir la conversación para liberar contexto"),
    ("context", "Cuánto contexto se está usando"),
    ("model", "Elegir el modelo"),
    ("effort", "Elegir el esfuerzo (cuánto piensa)"),
    ("plan", "Pasar al modo plan"),
    ("btw", "Una pregunta aparte, sin pararle"),
    ("export", "Exportar la conversación a Markdown"),
    ("diff", "Revisar todos los cambios de la conversación"),
];

/// Las que se mandan al elegirlas con Enter (no llevan nada más).
const RUN_NOW: &[&str] = &["clear", "compact", "context", "model", "effort", "plan", "export", "diff"];

/// Cuántas filas enseña el menú de «/» y «@».
const COMP_ROWS: usize = 8;

/// El menú de lo que se está escribiendo con «/» o «@».
pub struct Comp {
    pub file: bool,
    /// De dónde a dónde va lo que se cambia (en caracteres).
    pub start: usize,
    pub end: usize,
    /// (lo que se ve, la explicación, lo que se pone)
    pub items: Vec<(String, String, String)>,
}

/// La palabra que se está escribiendo, si es una orden («/», solo al
/// principio) o un fichero («@»): (el signo, dónde empieza, lo escrito tras él).
pub fn token(text: &str, cursor: usize) -> Option<(char, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let mut i = cursor;
    while i > 0 && !chars[i - 1].is_whitespace() {
        i -= 1;
    }
    let rest: String = chars[i..cursor].iter().skip(1).collect();
    match chars.get(i).filter(|_| i < cursor)? {
        '/' if i == 0 => Some(('/', i, rest)),
        '@' => Some(('@', i, rest)),
        _ => None,
    }
}

/// Cambia los caracteres `start..end` de `text` por `with`.
fn splice(text: &str, start: usize, end: usize, with: &str) -> String {
    let mut out: String = text.chars().take(start).collect();
    out.push_str(with);
    out.extend(text.chars().skip(end));
    out
}

/// Lo que se le cuenta a Claude de una orden lanzada con «!».
fn shell_note(cmd: &str, out: &str) -> String {
    let mut body: String = out.chars().take(20_000).collect();
    if body.len() < out.len() {
        body.push_str("\n… (cortado)");
    }
    format!("El usuario ha ejecutado esta orden en la carpeta del proyecto: `{cmd}`. Su salida:\n```\n{}\n```", body.trim_end())
}

/// «12 s», «3 min 05 s».
pub fn elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else {
        format!("{} min {:02} s", secs / 60, secs % 60)
    }
}

/// La conversación en Markdown.
pub fn markdown(title: &str, who: &str, msgs: &[Msg]) -> String {
    let mut out = format!("# {title}\n");
    for m in msgs {
        let text = m.text.trim();
        if text.is_empty() {
            continue;
        }
        match m.role {
            Role::User => out.push_str(&format!("\n## {}\n\n{text}\n", tr("Tú"))),
            Role::Assistant => out.push_str(&format!("\n**{who}:**\n\n{text}\n")),
            Role::Tool => out.push_str(&format!("\n- `{}`\n", text.lines().next().unwrap_or("").replace('`', "'"))),
            Role::Info => out.push_str(&format!("\n_{text}_\n")),
            Role::Error => out.push_str(&format!("\n> **Error:** {}\n", text.replace('\n', "\n> "))),
            Role::Thinking => {}
        }
    }
    out
}

/// Quita del teclado una pulsación de `key` sin Ctrl ni Alt, con Shift o
/// sin él según `shift` (el `consume_key` de egui no mira si hay Shift).
pub fn take_key(ui: &Ui, key: Key, shift: bool) -> bool {
    ui.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|e| match e {
            egui::Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.shift == shift && !modifiers.ctrl && !modifiers.alt && !modifiers.command => {
                hit = true;
                false
            }
            _ => true,
        });
        hit
    })
}

/// Lleva el cursor de la caja de escribir a `at` (en caracteres).
pub fn set_cursor(ctx: &egui::Context, id: Id, at: usize) {
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
    egui::TextEdit::store_state(ctx, id, st);
}

/// Dónde está el cursor de la caja de escribir.
pub fn cursor_of(ctx: &egui::Context, id: Id, text: &str) -> usize {
    egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap_or_else(|| text.chars().count())
}

impl App {
    /// Qué ofrecer para lo que se está escribiendo (None: nada).
    pub(crate) fn agent_completion(&mut self, cursor: usize) -> Option<Comp> {
        if self.agent.comp_closed.as_deref() == Some(self.agent.input.as_str()) {
            return None;
        }
        self.agent.comp_closed = None;
        let (sign, start, q) = token(&self.agent.input, cursor)?;
        let key = format!("{sign}{q}");
        if self.agent.comp_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut scored: Vec<(i32, (String, String, String))> = Vec::new();
            if sign == '/' {
                // «/btw» es de Claude (los demás no saben contestar aparte).
                let claude = self.agent.is_claude();
                let mut names: Vec<(String, String)> = LOCAL.iter().filter(|(n, _)| claude || *n != "btw").map(|(n, d)| (n.to_string(), tr(d).into_owned())).collect();
                for c in &self.agent.slash {
                    if !names.iter().any(|(n, _)| n == c) {
                        names.push((c.clone(), String::new()));
                    }
                }
                for (n, d) in names {
                    if let Some((sc, _)) = crate::palette::fuzzy(&q, &n) {
                        scored.push((sc, (format!("/{n}"), d, format!("/{n} "))));
                    }
                }
            } else {
                if self.agent.files.is_none() {
                    let root = self.root.clone();
                    let mut files: Vec<String> = crate::index::project_files(&root).iter().filter_map(|p| p.strip_prefix(&root).ok()).map(|p| p.to_string_lossy().replace('\\', "/")).collect();
                    files.sort();
                    self.agent.files = Some(files);
                }
                for f in self.agent.files.iter().flatten() {
                    if let Some((sc, _)) = crate::palette::fuzzy(&q, f) {
                        scored.push((sc, (f.clone(), String::new(), format!("@{f} "))));
                    }
                }
            }
            // Con algo escrito, lo que mejor casa; sin nada, en su orden.
            if !q.is_empty() {
                scored.sort_by(|a, b| b.0.cmp(&a.0));
            }
            let items: Vec<(String, String, String)> = scored.into_iter().take(40).map(|(_, it)| it).collect();
            self.agent.comp_cache = Some((key, items));
            self.agent.comp_sel = 0;
        }
        let items = self.agent.comp_cache.as_ref().map(|(_, it)| it.clone()).unwrap_or_default();
        if items.is_empty() {
            return None;
        }
        Some(Comp { file: sign == '@', start, end: cursor, items })
    }

    /// Pone lo elegido del menú; con `run`, las órdenes que no llevan nada más se mandan ya.
    pub(crate) fn apply_completion(&mut self, comp: &Comp, k: usize, run: bool, ctx: &egui::Context, id: Id) {
        let Some((_, _, insert)) = comp.items.get(k) else { return };
        self.agent.input = splice(&self.agent.input, comp.start, comp.end, insert);
        set_cursor(ctx, id, comp.start + insert.chars().count());
        self.agent.comp_cache = None;
        if comp.file {
            // El fichero va también adjunto: que lo lea antes de contestar.
            let p = self.root.join(insert.trim().trim_start_matches('@'));
            if !self.agent.attached.contains(&p) {
                self.agent.attached.push(p);
            }
        } else if run && RUN_NOW.contains(&insert.trim().trim_start_matches('/')) && self.agent.input.trim() == insert.trim() {
            self.send_to_agent(ctx);
        }
    }

    /// El menú de «/» y «@», encima de la caja: devuelve la fila pulsada.
    pub(crate) fn completion_ui(&mut self, ui: &mut Ui, input: Rect, comp: &Comp, lk: &Look) -> Option<usize> {
        let t = &lk.t;
        let s = lk.size;
        let n = comp.items.len();
        let sel = self.agent.comp_sel.min(n - 1);
        // La ventana de filas que se ve, con la elegida dentro.
        let first = if sel >= COMP_ROWS { sel + 1 - COMP_ROWS } else { 0 };
        let rows = n.min(COMP_ROWS);
        let rh = (s * 1.9).round();
        let h = rows as f32 * rh + 8.0;
        let rect = Rect::from_min_size(pos2(input.left(), input.top() - h - 4.0), vec2(input.width(), h));
        let mut picked = None;
        egui::Area::new(Id::unique("agent-comp")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ui.ctx(), |ui| {
            let (_, _) = ui.allocate_exact_size(rect.size(), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect.expand(1.0), lk.radius, t.border);
            p.rect_filled(rect, lk.radius, t.surface);
            for row in 0..rows {
                let i = first + row;
                let (label, desc, _) = &comp.items[i];
                let r = Rect::from_min_size(pos2(rect.left() + 4.0, rect.top() + 4.0 + row as f32 * rh), vec2(rect.width() - 8.0, rh));
                let resp = ui.interact(r, Id::unique(("agent-comp-row", i)), egui::Sense::click());
                if i == sel {
                    p.rect_filled(r, lk.radius.min(6.0), alpha(t.accent, 0.22));
                } else if resp.hovered() {
                    p.rect_filled(r, lk.radius.min(6.0), t.raised);
                }
                // Un fichero: el nombre y, atenuada, su carpeta.
                let (main, extra) = if comp.file {
                    match label.rsplit_once('/') {
                        Some((dir, name)) => (name.to_string(), dir.to_string()),
                        None => (label.clone(), String::new()),
                    }
                } else {
                    (label.clone(), desc.clone())
                };
                let main = elide(p, &main, ui_bold(s), r.width() * 0.6);
                let mw = text_w(p, &main, ui_bold(s));
                p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, &main, ui_bold(s), t.fg);
                let room = r.width() - mw - 30.0;
                if !extra.is_empty() && room > 30.0 {
                    let extra = elide(p, &extra, ui_font(s * 0.9), room);
                    p.text(pos2(r.left() + 8.0 + mw + 12.0, r.center().y), Align2::LEFT_CENTER, extra, ui_font(s * 0.9), t.muted);
                }
                if resp.clicked() {
                    picked = Some(i);
                }
            }
        });
        picked
    }

    /// Lo escrito antes en esta carpeta (el historial de Claude Code), una vez.
    fn load_prompts(&mut self) {
        if std::mem::replace(&mut self.agent.sent_loaded, true) {
            return;
        }
        let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| crate::sys::home().map(|h| h.join(".claude")));
        let Some(text) = dir.and_then(|d| std::fs::read_to_string(d.join("history.jsonl")).ok()) else { return };
        let root = self.root.to_string_lossy().into_owned();
        let mut old: Vec<String> = Vec::new();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            if v["project"].as_str() != Some(root.as_str()) {
                continue;
            }
            let Some(d) = v["display"].as_str().map(str::trim).filter(|d| !d.is_empty()) else { continue };
            if old.last().map(String::as_str) != Some(d) {
                old.push(d.to_string());
            }
        }
        let n = old.len().saturating_sub(200);
        old.drain(..n);
        old.append(&mut self.agent.sent);
        self.agent.sent = old;
    }

    /// Apunta lo enviado, para volver a ello con ↑.
    pub(crate) fn remember_prompt(&mut self, text: &str) {
        let a = &mut self.agent;
        a.hist_i = None;
        a.hist_draft.clear();
        // Los ficheros pueden haber cambiado: «@» los vuelve a buscar.
        a.files = None;
        a.comp_cache = None;
        let text = text.trim();
        if !text.is_empty() && a.sent.last().map(String::as_str) != Some(text) {
            a.sent.push(text.to_string());
        }
    }

    /// ↑ y ↓ en la caja: lo escrito antes. Devuelve true si se ha movido.
    pub(crate) fn prompt_history(&mut self, up: bool, ctx: &egui::Context, id: Id) -> bool {
        self.load_prompts();
        let a = &mut self.agent;
        let browsing = a.hist_i.is_some_and(|i| a.sent.get(i).is_some_and(|t| *t == a.input));
        if !browsing {
            a.hist_i = None;
        }
        let next = match (a.hist_i, up) {
            // Solo se empieza con la caja vacía: con texto, ↑ mueve el cursor.
            (None, true) if a.input.trim().is_empty() && !a.sent.is_empty() => {
                a.hist_draft = a.input.clone();
                Some(a.sent.len() - 1)
            }
            (Some(i), true) if i > 0 => Some(i - 1),
            (Some(i), true) => Some(i),
            (Some(i), false) if i + 1 < a.sent.len() => Some(i + 1),
            (Some(_), false) => {
                // Pasado lo último, vuelve lo que había.
                a.hist_i = None;
                a.input = std::mem::take(&mut a.hist_draft);
                set_cursor(ctx, id, a.input.chars().count());
                return true;
            }
            _ => return false,
        };
        a.hist_i = next;
        if let Some(t) = next.and_then(|i| a.sent.get(i)) {
            a.input = t.clone();
            a.comp_closed = Some(a.input.clone());
            set_cursor(ctx, id, a.input.chars().count());
        }
        true
    }

    /// El modo siguiente (Shift+Tab).
    pub(crate) fn cycle_agent_mode(&mut self) {
        let k = MODES.iter().position(|m| m.0 == self.settings.agent_permission).unwrap_or(0);
        self.set_agent_mode(MODES[(k + 1) % MODES.len()].0);
    }

    /// Las órdenes que hace Cid («/clear», «/model»…) y «!orden»: true si era una.
    pub(crate) fn agent_local_command(&mut self, text: &str, ctx: &egui::Context) -> bool {
        let text = text.trim();
        if let Some(cmd) = text.strip_prefix('!') {
            if !cmd.trim().is_empty() {
                self.agent_shell(cmd.trim().to_string(), ctx);
            }
            return true;
        }
        let Some(rest) = text.strip_prefix('/') else { return false };
        let (name, arg) = rest.split_once(char::is_whitespace).map(|(n, a)| (n, a.trim())).unwrap_or((rest, ""));
        let info = |app: &mut App, t: String| app.agent.msgs.push(Msg { role: Role::Info, text: t, streaming: false });
        match name {
            "clear" | "new" => self.new_conversation(),
            "model" if arg.is_empty() => self.pick_agent_model(),
            "model" => {
                *self.agent_model_mut() = arg.to_string();
                self.settings.save();
                info(self, format!("{} {arg}", tr("Modelo:")));
            }
            "effort" if arg.is_empty() => self.pick_agent_effort(),
            "effort" => match EFFORTS.iter().find(|e| e.0 == arg || (arg == "auto" && e.0.is_empty())) {
                Some(e) => {
                    self.settings.agent_effort = e.0.to_string();
                    self.settings.save();
                    info(self, format!("{} {}", tr("Esfuerzo:"), tr(e.1)));
                }
                None => info(self, tr("Esfuerzo: low, medium, high, xhigh, max o auto").into_owned()),
            },
            "plan" if arg.is_empty() => {
                self.set_agent_mode("plan");
                info(self, format!("{} {}", tr("Modo:"), tr("Plan")));
            }
            "export" => self.agent_export(false),
            "diff" => self.agent_session_diff(),
            _ => return false,
        }
        true
    }

    /// Elegir el esfuerzo de una lista.
    pub fn pick_agent_effort(&mut self) {
        let cur = self.settings.agent_effort.clone();
        let items = EFFORTS.iter().map(|(id, name)| (format!("{}{}\t{}", if *id == cur { "• " } else { "" }, tr(name), if id.is_empty() { if self.agent.is_claude() { tr("El de Claude Code").into_owned() } else { tr(&format!("El de {} por defecto", self.agent.name())).into_owned() } } else { id.to_string() }), Action::SetAgentEffort(id.to_string()))).collect();
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr(&format!("Esfuerzo de {}", self.agent.name())), items));
    }

    /// «!orden»: se lanza en la carpeta del proyecto y su salida va con el
    /// próximo mensaje.
    fn agent_shell(&mut self, cmd: String, ctx: &egui::Context) {
        if self.agent.shell_rx.is_some() {
            self.say("Espera a que acabe la orden anterior", true);
            return;
        }
        let mut c = crate::sys::shell(&cmd);
        c.current_dir(&self.root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            // Con tope: un «!npm run dev» no acaba nunca y bloqueaba las demás.
            let out = match crate::sys::output_limited(&mut c, std::time::Duration::from_secs(120), 256 * 1024) {
                Ok((o, timed_out)) => {
                    let mut t = String::from_utf8_lossy(&o.stdout).into_owned();
                    if timed_out {
                        t.push_str(&format!("\n[{}]", crate::i18n::tr("parada: tardaba más de 2 minutos")));
                    }
                    let e = String::from_utf8_lossy(&o.stderr);
                    if !e.trim().is_empty() {
                        if !t.is_empty() && !t.ends_with('\n') {
                            t.push('\n');
                        }
                        t.push_str(&e);
                    }
                    if !o.status.success() {
                        t.push_str(&format!("\n[{}]", o.status));
                    }
                    t
                }
                Err(e) => e.to_string(),
            };
            let _ = tx.send((cmd, out));
            c2.request_repaint();
        });
        self.agent.shell_rx = Some(rx);
    }

    /// Recoge lo que ha devuelto la orden de «!».
    pub(crate) fn agent_shell_tick(&mut self) {
        let Some((cmd, out)) = self.agent.shell_rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        let a = &mut self.agent;
        a.shell_rx = None;
        let lines: Vec<&str> = out.trim_end().lines().collect();
        let mut shown = format!("! {cmd}");
        for l in lines.iter().take(30) {
            shown.push_str(&format!("\n   {}", l.chars().take(300).collect::<String>()));
        }
        if lines.len() > 30 {
            shown.push_str(&format!("\n   … (+{})", lines.len() - 30));
        }
        a.msgs.push(Msg { role: Role::Tool, text: shown, streaming: false });
        a.msgs.push(Msg { role: Role::Info, text: tr("La salida irá con tu próximo mensaje.").into_owned(), streaming: false });
        let note = shell_note(&cmd, &out);
        a.note_next = Some(match a.note_next.take() {
            Some(n) => format!("{n}\n{note}"),
            None => note,
        });
        a.touched = true;
    }

    /// El título de la conversación: lo primero que se preguntó.
    fn agent_title(&self) -> String {
        let first = self.agent.msgs.iter().find(|m| m.role == Role::User).and_then(|m| m.text.lines().next()).unwrap_or("").trim();
        if first.is_empty() {
            format!("{} {}", tr("Conversación con"), self.agent.name())
        } else {
            first.chars().take(70).collect()
        }
    }

    /// Exporta la conversación: a una pestaña en Markdown o a una nota.
    pub fn agent_export(&mut self, note: bool) {
        if !self.agent.msgs.iter().any(|m| matches!(m.role, Role::User | Role::Assistant)) {
            self.say("Todavía no hay conversación que exportar", true);
            return;
        }
        let title = self.agent_title();
        let md = markdown(&title, &self.agent.name(), &self.agent.msgs);
        if !note {
            let id = self.next_id;
            self.next_id += 1;
            let name = format!("{}.md", tr("Conversación"));
            self.docs.push(crate::doc::Doc::from_text(id, &md, None, name, &self.syn));
            self.active = self.docs.len() - 1;
            self.focus = crate::app::Focus::Editor;
            return;
        }
        // La nota se hace como al importar un Markdown.
        let tmp = std::env::temp_dir().join(format!("cid-conv-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let stem: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
        let src = tmp.join(format!("{}.md", stem.trim()));
        let folder = self.notes.folder.clone().filter(|f| f.is_dir()).unwrap_or_else(crate::notes::dir);
        let made = std::fs::write(&src, &md).map_err(|e| e.to_string()).and_then(|_| crate::notes::import_page(&src, &folder));
        let _ = std::fs::remove_dir_all(&tmp);
        match made {
            Ok(p) => {
                self.notes.last_scan = None;
                self.notes.folder = Some(folder);
                self.open_note(p);
            }
            Err(e) => self.say(e, true),
        }
    }

    /// Todo lo que Claude ha cambiado en la conversación, en una sola comparación.
    pub fn agent_session_diff(&mut self) {
        let mut paths: Vec<PathBuf> = Vec::new();
        for c in &self.agent.changes {
            if !paths.contains(&c.path) {
                paths.push(c.path.clone());
            }
        }
        let (mut left, mut right) = (String::new(), String::new());
        for p in &paths {
            let Some(c) = self.agent.changes.iter().find(|c| c.path == *p) else { continue };
            let before = c.before.clone().unwrap_or_default();
            let now = std::fs::read_to_string(p).unwrap_or_default();
            if before == now {
                continue;
            }
            let head = format!("━━━━ {} ━━━━\n", p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy());
            for (side, text) in [(&mut left, &before), (&mut right, &now)] {
                side.push_str(&head);
                side.push_str(text);
                if !text.ends_with('\n') {
                    side.push('\n');
                }
                side.push('\n');
            }
        }
        if left.is_empty() && right.is_empty() {
            self.say("Claude no ha cambiado ningún fichero en esta conversación", false);
            return;
        }
        self.open_diff(&tr("Antes de Claude"), &left, &tr("Ahora"), &right);
    }

    /// Lo que mide la lista de tareas encima de la caja (0: no se ve).
    pub(crate) fn todos_height(&self, s: f32) -> f32 {
        let a = &self.agent;
        if a.todos.is_empty() || (!a.running && a.todos.iter().all(|t| t.status == "completed")) {
            return 0.0;
        }
        let line = (s * 1.55).round();
        if a.todos_open {
            line * (1 + a.todos.len().min(8)) as f32 + 10.0
        } else {
            line + 10.0
        }
    }

    /// La lista de tareas de Claude, fija encima de la caja.
    pub(crate) fn agent_todos(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, lk.radius, mix(t.surface, t.raised, 0.6));
        p.rect_stroke(rect, lk.radius, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        let line = (s * 1.55).round();
        let a = &self.agent;
        let done = a.todos.iter().filter(|x| x.status == "completed").count();
        let head = Rect::from_min_size(pos2(rect.left(), rect.top() + 5.0), vec2(rect.width(), line));
        let resp = ui.interact(head, Id::unique("agent-todos-head"), egui::Sense::click());
        let title = format!("{}  {done}/{}", tr("Tareas"), a.todos.len());
        p.text(pos2(head.left() + 10.0, head.center().y), Align2::LEFT_CENTER, &title, ui_bold(s * 0.92), t.fg);
        let tw = text_w(&p, &title, ui_bold(s * 0.92));
        let icon = if a.todos_open { Icon::ChevronDown } else { Icon::ChevronRight };
        crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(head.right() - 14.0, head.center().y), vec2(8.0, 8.0)), icon, t.muted, t.muted);
        if !a.todos_open {
            // Plegada: lo que está haciendo ahora (o lo siguiente).
            let cur = a.todos.iter().find(|x| x.status == "in_progress").or_else(|| a.todos.iter().find(|x| x.status == "pending"));
            if let Some(c) = cur {
                let text = if c.status == "in_progress" && !c.active.is_empty() { &c.active } else { &c.text };
                let text = elide(&p, text, ui_font(s * 0.92), head.width() - tw - 60.0);
                p.text(pos2(head.left() + 10.0 + tw + 14.0, head.center().y), Align2::LEFT_CENTER, text, ui_font(s * 0.92), t.muted);
            }
        } else {
            // Si no caben todas, las de alrededor de la que está haciendo.
            let n = a.todos.len();
            let cur = a.todos.iter().position(|x| x.status != "completed").unwrap_or(0);
            let first = if n > 8 { cur.saturating_sub(2).min(n - 8) } else { 0 };
            for (row, x) in a.todos.iter().skip(first).take(8).enumerate() {
                let y = head.bottom() + row as f32 * line + line * 0.5;
                let c = pos2(rect.left() + 17.0, y);
                let (text, font, col) = match x.status.as_str() {
                    "completed" => {
                        p.circle_filled(c, 5.0, alpha(t.green, 0.85));
                        crate::widgets::draw_icon(&p, Rect::from_center_size(c, vec2(7.0, 7.0)), Icon::Check, t.bg, t.bg);
                        (&x.text, ui_font(s * 0.92), t.muted)
                    }
                    "in_progress" => {
                        p.circle_filled(c, 5.0, CLAUDE);
                        (if x.active.is_empty() { &x.text } else { &x.active }, ui_bold(s * 0.92), t.fg)
                    }
                    _ => {
                        p.circle_stroke(c, 4.5, egui::Stroke::new(1.3, t.muted));
                        (&x.text, ui_font(s * 0.92), t.fg)
                    }
                };
                let text = elide(&p, text, font.clone(), rect.width() - 44.0);
                p.text(pos2(rect.left() + 30.0, y), Align2::LEFT_CENTER, text, font, col);
            }
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.agent.todos_open = !self.agent.todos_open;
        }
    }

    /// Debajo de la caja: el modo, el esfuerzo, el contexto usado y exportar.
    pub(crate) fn agent_status_row(&mut self, ui: &mut Ui, row: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let p = ui.painter_at(row.expand(2.0));
        let font = ui_font(s * 0.88);
        // Un botón discreto con su flechita; devuelve si se ha pulsado.
        // Con texto, o con un icono si no lo lleva.
        let chip = |ui: &mut Ui, x: &mut f32, id: &str, label: &str, icon: Option<Icon>, col: egui::Color32, tip: &str| -> Option<egui::Pos2> {
            let iw = (s * 1.05).round();
            let w = if label.is_empty() { iw + 6.0 } else { text_w(&p, label, font.clone()) } + 26.0;
            let r = Rect::from_min_size(pos2(*x, row.top()), vec2(w, row.height()));
            *x += w + 4.0;
            let resp = ui.interact(r, Id::unique(("agent-chip-row", id)), egui::Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            match icon.filter(|_| label.is_empty()) {
                Some(icon) => crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.left() + 8.0 + iw * 0.5, r.center().y), vec2(iw, iw)), icon, col, col),
                None => {
                    p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, font.clone(), col);
                }
            }
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.right() - 10.0, r.center().y + 1.0), vec2(7.0, 7.0)), Icon::ChevronDown, t.muted, t.muted);
            let clicked = resp.clicked();
            resp.on_hover_text(tr(tip));
            clicked.then(|| r.left_top())
        };
        let mut x = row.left();
        let mode = MODES.iter().find(|m| m.0 == self.settings.agent_permission).copied().unwrap_or(MODES[0]);
        let mode_col = match mode.0 {
            "plan" => t.accent,
            "bypassPermissions" => t.warn,
            _ => t.fg,
        };
        let mode_at = chip(ui, &mut x, "mode", &format!("{} {}", tr("Permisos:"), tr(mode.1).to_lowercase()), None, mode_col, "Lo que puede hacer sin preguntar (Shift+Tab lo cambia)");
        let effort = EFFORTS.iter().find(|e| e.0 == self.settings.agent_effort).copied().unwrap_or(EFFORTS[0]);
        let effort_label = if effort.0.is_empty() { tr("Esfuerzo").into_owned() } else { format!("{} {}", tr("Esfuerzo:"), tr(effort.1).to_lowercase()) };
        let effort_at = chip(ui, &mut x, "effort", &effort_label, None, t.muted, "Cuánto piensa antes de contestar");
        let more_at = chip(ui, &mut x, "more", "", Some(Icon::Export), t.muted, "Exportar la conversación y revisar sus cambios");
        // A la derecha, el contexto usado.
        if self.agent.ctx_max > 0 {
            let pct = self.agent.ctx_pct.round() as u64;
            let near = pct >= 80;
            let label = format!("{pct} % {}", tr("de contexto"));
            let col = if near { t.warn } else { t.muted };
            let w = text_w(&p, &label, font.clone());
            if row.right() - w > x + 6.0 {
                let r = Rect::from_min_max(pos2(row.right() - w - 4.0, row.top()), row.right_bottom());
                p.text(pos2(row.right(), row.center().y), Align2::RIGHT_CENTER, &label, font.clone(), col);
                let tokens = |n: u64| if n >= 1_000_000 { format!("{:.1} M", n as f64 / 1e6) } else { format!("{} k", n / 1000) };
                let mut tip = format!("{} {} {} {} tokens", tokens(self.agent.ctx_used), tr("de"), tokens(self.agent.ctx_max), tr("de contexto usados:"));
                tip = format!("{tip}\n{}", if near { tr("Queda poco: pronto se resumirá la conversación (o hazlo ya con /compact)") } else { tr("Al llenarse, se resume la conversación (/compact lo hace ya)") });
                ui.interact(r, Id::unique("agent-ctx-used"), egui::Sense::hover()).on_hover_text(tip);
            }
        }
        // Los menús abren hacia arriba, encima de la fila.
        let item = |label: String, action: Action| MenuItem { label, hint: String::new(), action: Some(action), enabled: true, sep: false, sub: vec![], check: None };
        let up = |at: egui::Pos2, n: usize| pos2(at.x, at.y - n as f32 * (s * 2.3).round() - 18.0);
        if let Some(at) = mode_at {
            let items: Vec<MenuItem> = MODES.iter().map(|m| item(format!("{}{}", if m.0 == mode.0 { "• " } else { "   " }, tr(m.2)), Action::SetAgentMode(m.0.to_string()))).collect();
            self.menu = Some(Menu::new(up(at, items.len()), items));
        }
        if let Some(at) = effort_at {
            let items: Vec<MenuItem> = EFFORTS.iter().map(|e| item(format!("{}{}", if e.0 == effort.0 { "• " } else { "   " }, tr(e.1)), Action::SetAgentEffort(e.0.to_string()))).collect();
            self.menu = Some(Menu::new(up(at, items.len()), items));
        }
        if let Some(at) = more_at {
            let has = self.agent.msgs.iter().any(|m| matches!(m.role, Role::User | Role::Assistant));
            let items = vec![
                MenuItem::new("Exportar la conversación a Markdown", "", Action::AgentExport(false)).enabled(has),
                MenuItem::new("Guardar la conversación como nota", "", Action::AgentExport(true)).enabled(has),
                MenuItem::new("Revisar los cambios de la conversación", "", Action::AgentSessionDiff).sep().enabled(!self.agent.changes.is_empty()),
            ];
            self.menu = Some(Menu::new(up(at, items.len()), items));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palabra_del_menu() {
        assert_eq!(token("/cl", 3), Some(('/', 0, "cl".into())));
        assert_eq!(token("/", 1), Some(('/', 0, String::new())));
        // Solo al principio es una orden; una ruta no lo es.
        assert_eq!(token("mira /tmp", 9), None);
        assert_eq!(token("/model opus", 11), None);
        assert_eq!(token("mira @src/ma", 12), Some(('@', 5, "src/ma".into())));
        assert_eq!(token("mira @src/ma y más", 12), Some(('@', 5, "src/ma".into())));
        assert_eq!(token("año @ñu", 7), Some(('@', 4, "ñu".into())));
        assert_eq!(token("correo a@b", 10), None);
        assert_eq!(token("", 0), None);
    }

    #[test]
    fn cambia_la_palabra() {
        assert_eq!(splice("mira @ma y más", 5, 8, "@src/main.rs "), "mira @src/main.rs  y más");
        assert_eq!(splice("/cl", 0, 3, "/clear "), "/clear ");
        assert_eq!(splice("año @ñ", 4, 6, "@ñu.txt "), "año @ñu.txt ");
    }

    #[test]
    fn conversacion_en_markdown() {
        let m = |role, text: &str| Msg { role, text: text.into(), streaming: false };
        let md = markdown("Título", "Claude", &[m(Role::User, "hola"), m(Role::Thinking, "pienso"), m(Role::Assistant, "**qué tal**"), m(Role::Tool, "Bash  ls\nmás"), m(Role::Error, "mal")]);
        assert!(md.starts_with("# Título\n"));
        assert!(md.contains("\n\nhola\n") && md.contains("**Claude:**\n\n**qué tal**"));
        assert!(md.contains("- `Bash  ls`") && md.contains("> **Error:** mal"));
        assert!(!md.contains("pienso"));
    }

    #[test]
    fn tiempo_y_salida() {
        assert_eq!(elapsed(12), "12 s");
        assert_eq!(elapsed(185), "3 min 05 s");
        let n = shell_note("ls", "a\nb\n");
        assert!(n.contains("`ls`") && n.contains("```\na\nb\n```"));
    }
}
