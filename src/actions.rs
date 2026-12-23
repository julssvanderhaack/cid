//! Los arreglos rápidos y las refactorizaciones del servidor de lenguaje (la
//! bombilla y `Ctrl+.`), y las pistas de tipos al final de la línea.

use crate::app::{Action, App};
use crate::code::Wait;
use crate::i18n::tr;
use crate::lsp::CodeAction;
use crate::dialogs::{Menu, MenuItem};
use std::time::{Duration, Instant};

impl App {
    /// Los errores del servidor que tocan las líneas `a..=b`, tal como vinieron.
    fn raw_diags(&self, a: usize, b: usize) -> Vec<serde_json::Value> {
        let Some(doc) = self.doc() else { return vec![] };
        self.diags_of(doc).iter().filter(|d| d.line <= b && a <= d.end_line).map(|d| d.raw.clone()).collect()
    }

    /// Cada fotograma: pedir los arreglos de la línea del cursor si tiene
    /// algún error (para la bombilla), y las pistas en línea del fichero.
    pub fn actions_tick(&mut self) {
        let Some(doc) = self.doc() else { return };
        if doc.path.is_none() || doc.is_media() || doc.multi() {
            self.code.bulb = None;
            return;
        }
        let (id, version, caret) = (doc.id, doc.buf.version(), doc.caret);
        let line = doc.buf.line_of(caret.min(doc.buf.len_chars()));
        let has_diag = self.diags_of(doc).iter().any(|d| d.line <= line && line <= d.end_line);
        let idle = doc.buf.idle_for();
        let n_lines = doc.buf.len_lines();
        let line_len16 = doc.buf.line_text(line).encode_utf16().count();
        // La bombilla de otra línea u otra versión ya no vale.
        if self.code.bulb.as_ref().is_some_and(|(d, v, l, _)| (*d, *v, *l) != (id, version, line)) {
            self.code.bulb = None;
        }
        // Que el cursor lleve un momento quieto en la línea.
        let here = (id, line);
        let since = match self.code.caret_since {
            Some((k, t)) if k == here => t,
            _ => {
                self.code.caret_since = Some((here, Instant::now()));
                Instant::now()
            }
        };
        let quiet = idle > Duration::from_millis(350) && since.elapsed() > Duration::from_millis(350);
        if has_diag && self.code.bulb_asked != Some((id, version, line)) {
            if quiet {
                self.code.bulb_asked = Some((id, version, line));
                let diags = self.raw_diags(line, line);
                if let Some((key, path, l, c16)) = self.lsp_at(caret) {
                    if let Some(lsp) = self.lsps.get_mut(&key) {
                        let rid = lsp.code_actions(&path, (l, 0), (l, line_len16.max(c16)), diags);
                        self.code.wait.insert(rid, Wait::Actions { doc: id, version, line, menu: false });
                    }
                }
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
        // Las pistas en línea.
        if self.settings.inlay_hints && self.code.hints_asked != Some((id, version)) {
            if idle > Duration::from_millis(400) {
                self.code.hints_asked = Some((id, version));
                let n = n_lines;
                if let Some((key, path, l, _)) = self.lsp_at(caret) {
                    if let Some(lsp) = self.lsps.get_mut(&key) {
                        // Todo el fichero si es razonable; si no, alrededor del cursor.
                        let (a, b) = if n <= 6000 { (0, n) } else { (l.saturating_sub(800), (l + 800).min(n)) };
                        let rid = lsp.inlay_hints(&path, a, b);
                        self.code.wait.insert(rid, Wait::Hints { doc: id, version });
                    }
                }
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
    }

    /// Ctrl+.: los arreglos y refactorizaciones de lo seleccionado o del cursor.
    pub fn code_actions(&mut self) {
        let Some(doc) = self.doc() else { return };
        let (id, version) = (doc.id, doc.buf.version());
        let (a, b) = doc.selection().unwrap_or((doc.caret, doc.caret));
        let (la, ca) = doc.buf.line_col(a.min(doc.buf.len_chars()));
        let (lb, cb) = doc.buf.line_col(b.min(doc.buf.len_chars()));
        let c16 = |l: usize, c: usize| doc.buf.line_text(l).chars().take(c).map(|ch| ch.len_utf16()).sum::<usize>();
        let (from, to) = ((la, c16(la, ca)), (lb, c16(lb, cb)));
        let diags = self.raw_diags(la, lb);
        let caret = doc.caret;
        match self.lsp_at(caret) {
            Some((key, path, ..)) => {
                if let Some(lsp) = self.lsps.get_mut(&key) {
                    let rid = lsp.code_actions(&path, from, to, diags);
                    self.code.wait.insert(rid, Wait::Actions { doc: id, version, line: la, menu: true });
                }
            }
            None => self.say(tr("Hace falta el servidor de lenguaje de este fichero"), true),
        }
    }

    pub(crate) fn actions_arrived(&mut self, rid: i64, mut list: Vec<CodeAction>) {
        let Some(Wait::Actions { doc, version, line, menu }) = self.code.wait.remove(&rid) else { return };
        // Primero los preferidos y los arreglos; luego lo demás.
        list.sort_by_key(|a| (!a.preferred, !a.kind.starts_with("quickfix"), a.kind.starts_with("source")));
        if menu {
            if list.is_empty() {
                self.say(tr("No hay arreglos ni refactorizaciones aquí"), false);
            } else {
                let at = self.caret_screen.unwrap_or(egui::pos2(200.0, 200.0));
                self.show_actions(list, at);
            }
        } else if !list.is_empty() {
            self.code.bulb = Some((doc, version, line, list));
        }
    }

    /// El menú de los arreglos, junto a `at`.
    pub fn show_actions(&mut self, list: Vec<CodeAction>, at: egui::Pos2) {
        let mut items: Vec<MenuItem> = list
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let kind = if a.kind.starts_with("quickfix") {
                    tr("arreglo")
                } else if a.kind.starts_with("refactor") {
                    tr("refactorizar")
                } else if a.kind.starts_with("source") {
                    tr("fichero")
                } else {
                    "".into()
                };
                MenuItem::new(&a.title, &kind, Action::RunCodeAction(i))
            })
            .collect();
        // Y, como en VS Code, que lo arregle Claude.
        if self.settings.agent_panel {
            if let Some((msg, line)) = self.diag_at_caret() {
                items.push(MenuItem::new("Arreglar con el agente de IA", "Agente de IA", Action::AgentAsk(crate::agent::AiAsk::FixError(msg, line))).sep());
            }
        }
        self.code.menu_actions = list;
        self.menu = Some(Menu::new(at, items));
    }

    /// Se ha pulsado la bombilla.
    pub fn bulb_clicked(&mut self, at: egui::Pos2) {
        if let Some((_, _, _, list)) = self.code.bulb.clone() {
            self.show_actions(list, at);
        }
    }

    pub fn run_code_action(&mut self, i: usize) {
        let Some(a) = self.code.menu_actions.get(i).cloned() else { return };
        self.code.bulb = None;
        if a.edit.is_none() && a.command.is_none() {
            // Hay que pedir los cambios.
            if let Some(caret) = self.doc().map(|d| d.caret) {
                if let Some((key, ..)) = self.lsp_at(caret) {
                    if let Some(lsp) = self.lsps.get_mut(&key) {
                        let rid = lsp.resolve(&a);
                        self.code.wait.insert(rid, Wait::Resolve);
                    }
                }
            }
            return;
        }
        self.run_resolved(a);
    }

    /// Un arreglo con sus cambios (y quizá una orden que ejecutar después).
    pub(crate) fn run_resolved(&mut self, a: CodeAction) {
        if let Some(files) = a.edit {
            self.apply_edits(files);
        }
        if let Some(cmd) = a.command {
            // Un Command suelto lleva la orden en "command"; dentro de un CodeAction, va anidado.
            let cmd = if cmd["command"].is_string() { cmd } else { cmd["command"].clone() };
            if let Some(caret) = self.doc().map(|d| d.caret) {
                if let Some((key, ..)) = self.lsp_at(caret) {
                    if let Some(lsp) = self.lsps.get_mut(&key) {
                        lsp.execute(&cmd);
                    }
                }
            }
        }
        self.say(&a.title, false);
    }

    /// Las pistas de tipos de cada línea del documento activo, ya juntas: (línea, texto).
    pub fn eol_hints(&self) -> Vec<(usize, String)> {
        let mut out = self.type_hints();
        out.sort_by_key(|h| h.0);
        // Y cuántas veces se usa cada función.
        for (line, label) in self.ref_marks() {
            match out.binary_search_by_key(&line, |h| h.0) {
                Ok(i) => out[i].1 = format!("{label}  ·  {}", out[i].1),
                Err(i) => out.insert(i, (line, label)),
            }
        }
        out
    }

    fn type_hints(&self) -> Vec<(usize, String)> {
        let Some(doc) = self.doc() else { return vec![] };
        let Some((d, v, list)) = &self.code.hints else { return vec![] };
        if *d != doc.id || *v != doc.buf.version() || !self.settings.inlay_hints {
            return vec![];
        }
        let mut out: Vec<(usize, String)> = Vec::new();
        // Los nombres de los parámetros y de los campos («.x=», «[0]=»), al final
        // de la línea, no dicen nada: solo los tipos.
        for (line, _, label, kind) in list.iter().filter(|h| h.3 != 2 && !h.2.ends_with('=')) {
            let label = if label.starts_with(':') || label.starts_with("->") { label.clone() } else { format!(": {label}") };
            match out.last_mut() {
                Some((l, s)) if *l == *line => {
                    s.push_str("  ");
                    s.push_str(&label);
                }
                _ => out.push((*line, label)),
            }
            let _ = kind;
        }
        out
    }
}
