//! Revisar lo que Claude quiere cambiar, como en VS Code: cuando pide
//! permiso para editar o escribir un fichero (modo «Preguntar siempre»), Cid
//! abre una pestaña con el fichero de ahora y el que propone, lado a lado.
//! Cada bloque se acepta o se rechaza (o todo a la vez); con todo decidido
//! se le contesta: sí, no o sí con solo lo aceptado (`updatedInput`), y la
//! CLI escribe el fichero, que Cid vuelve a leer al momento.

use crate::app::App;
use serde_json::Value;
use std::path::PathBuf;

/// Una revisión abierta: de qué petición y en qué pestaña.
pub struct Review {
    pub ask_id: String,
    pub doc: u64,
    pub path: PathBuf,
    /// El fichero antes del cambio, tal cual está en el disco.
    pub before: String,
    pub tool: String,
    pub input: Value,
}

/// Las herramientas de Claude que cambian un fichero y se pueden revisar.
pub fn reviewable(tool: &str) -> bool {
    matches!(tool, "Edit" | "Write" | "MultiEdit")
}

/// Como lo compara `DiffView`: sin BOM y con los finales de línea en «\n».
fn norm(s: &str) -> String {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    if s.contains('\r') { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_string() }
}

/// Un cambio de Edit sobre `text`; nada si lo que hay que cambiar no está.
fn apply_edit(text: &str, old: &str, new: &str, all: bool) -> Option<String> {
    if old.is_empty() {
        return text.is_empty().then(|| new.to_string());
    }
    let one = |text: &str, old: &str, new: &str| -> Option<String> {
        if !text.contains(old) {
            return None;
        }
        Some(if all { text.replace(old, new) } else { text.replacen(old, new, 1) })
    };
    // En un fichero con CRLF, Claude escribe lo suyo con «\n».
    one(text, old, new).or_else(|| text.contains("\r\n").then(|| one(text, &old.replace("\r\n", "\n").replace('\n', "\r\n"), &new.replace("\r\n", "\n").replace('\n', "\r\n"))).flatten())
}

/// Cómo quedaría el fichero con lo que pide la herramienta.
pub fn propose(tool: &str, input: &Value, before: &str) -> Option<String> {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    match tool {
        "Write" => Some(s(input, "content")),
        "Edit" => apply_edit(before, &s(input, "old_string"), &s(input, "new_string"), input["replace_all"] == true),
        "MultiEdit" => {
            let mut text = before.to_string();
            for e in input["edits"].as_array()? {
                text = apply_edit(&text, &s(e, "old_string"), &s(e, "new_string"), e["replace_all"] == true)?;
            }
            Some(text)
        }
        _ => None,
    }
}

/// Si se puede aceptar a trozos: Write y un Edit de un solo sitio.
pub fn by_parts(tool: &str, input: &Value) -> bool {
    match tool {
        "Write" => true,
        "Edit" => input["replace_all"] != true,
        _ => false,
    }
}

/// Lo que se le contesta a la herramienta con solo lo aceptado: `merged` es
/// el fichero entero así (con «\n»), como lo da `DiffView::merged`.
pub fn partial_input(tool: &str, input: &Value, before: &str, merged: &str) -> Value {
    let mut out = input.clone();
    let crlf = |orig: &str, text: &str| if orig.contains("\r\n") { text.replace('\n', "\r\n") } else { text.to_string() };
    match tool {
        "Write" => {
            let orig = input["content"].as_str().unwrap_or("");
            out["content"] = Value::String(crlf(orig, merged));
        }
        "Edit" => {
            // El trozo que cambia Claude se queda igual de ancho a los lados:
            // lo nuevo es lo que hay entre lo que no se toca.
            let b = norm(before);
            let old_orig = input["old_string"].as_str().unwrap_or("");
            let old = norm(old_orig);
            let fits = b.find(&old).and_then(|pos| {
                let tail = b.len() - pos - old.len();
                (merged.len() >= pos + tail && merged.starts_with(&b[..pos]) && merged.ends_with(&b[pos + old.len()..]) && merged.is_char_boundary(pos) && merged.is_char_boundary(merged.len() - tail))
                    .then(|| merged[pos..merged.len() - tail].to_string())
            });
            match fits {
                Some(new) => out["new_string"] = Value::String(crlf(old_orig, &new)),
                // Si no, el fichero entero, que seguro que está una sola vez.
                None => {
                    out["old_string"] = Value::String(crlf(before, &b));
                    out["new_string"] = Value::String(crlf(before, merged));
                }
            }
        }
        _ => {}
    }
    out
}

impl App {
    /// En cada vuelta: abre la revisión de lo que pide Claude y la cierra
    /// cuando ya está contestado (o la CLI ya no lo pide).
    pub fn review_tick(&mut self) {
        self.plan_tick();
        if let Some(r) = &self.agent.review {
            let gone = self.agent.ask.as_ref().map(|a| a.id.as_str()) != Some(r.ask_id.as_str());
            if gone {
                let (doc, path) = (r.doc, r.path.clone());
                self.agent.review = None;
                if let Some(i) = self.docs.iter().position(|d| d.id == doc) {
                    self.close_doc_pub(i);
                }
                // Lo que escriba la CLI se lee ya, sin esperar a la próxima vuelta.
                self.watch.last_check = None;
                if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) {
                    self.active = i;
                }
            }
        }
        if self.agent.review.is_some() {
            return;
        }
        let Some(ask) = self.agent.ask.as_mut() else { return };
        if ask.reviewed || !reviewable(&ask.tool) {
            return;
        }
        ask.reviewed = true;
        let (id, tool, input) = (ask.id.clone(), ask.tool.clone(), ask.input.clone());
        let Some(file) = input["file_path"].as_str().filter(|f| !f.is_empty()) else { return };
        let path = if std::path::Path::new(file).is_absolute() { PathBuf::from(file) } else { self.root.join(file) };
        // Lo que no se haya guardado se guarda antes (como hace VS Code):
        // si no, Claude cambiaría lo del disco y se perdería lo del editor.
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path) && d.buf.dirty() && d.note.is_none() && !d.temp) {
            self.save_doc_pub(i);
        }
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(after) = propose(&tool, &input, &before) else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let new_file = !path.exists();
        let left = if new_file { format!("{name} ({})", crate::i18n::tr("no existe")) } else { format!("{name} ({})", crate::i18n::tr("ahora")) };
        self.open_diff(&left, &before, &format!("{name} (Claude)"), &after);
        let Some(d) = self.docs.last_mut() else { return };
        d.name = format!("Claude: {name}");
        let Some(dv) = d.diff.as_mut() else { return };
        dv.start_review(by_parts(&tool, &input));
        self.agent.review = Some(Review { ask_id: id, doc: d.id, path, before, tool, input });
    }

    /// Se ha decidido un bloque (o todos) en la pestaña de revisión: con
    /// todo decidido, se contesta a Claude.
    pub fn review_decided(&mut self) {
        let Some(r) = &self.agent.review else { return };
        let Some(dv) = self.docs.iter().find(|d| d.id == r.doc).and_then(|d| d.diff.as_ref()) else { return };
        if !dv.review_done() {
            return;
        }
        let (yes, n) = dv.review_count();
        let name = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if yes == 0 {
            self.agent.review_answer(None, format!("{} {name}", crate::i18n::tr("Cambio rechazado:")));
        } else if yes == n {
            let input = r.input.clone();
            self.agent.review_answer(Some(input), format!("{} {name}", crate::i18n::tr("Cambio aceptado:")));
        } else {
            let input = partial_input(&r.tool, &r.input, &r.before, &dv.merged());
            self.agent.review_answer(Some(input), format!("{name}: {}", crate::i18n::tr(&format!("aceptados {yes} de {n} cambios"))));
        }
    }

    /// Devuelve los ficheros que Claude ha cambiado desde el mensaje `turn`
    /// (su sitio en la conversación) a como estaban antes de él.
    pub fn agent_rewind(&mut self, turn: usize) {
        let a = &mut self.agent;
        a.undo_ask = None;
        if a.running {
            return;
        }
        // De cada fichero, cómo estaba antes del primer cambio desde ahí.
        let mut firsts: Vec<(PathBuf, Option<String>)> = Vec::new();
        for c in a.changes.iter().filter(|c| c.turn >= turn) {
            if !firsts.iter().any(|f| f.0 == c.path) {
                firsts.push((c.path.clone(), c.before.clone()));
            }
        }
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (path, before) in &firsts {
            let ok = match before {
                Some(text) => std::fs::write(path, text).is_ok(),
                None => !path.exists() || std::fs::remove_file(path).is_ok(),
            };
            let name = path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().into_owned();
            if ok { done.push(name) } else { failed.push(name) }
        }
        let a = &mut self.agent;
        a.changes.retain(|c| c.turn < turn);
        let asked: String = a.msgs.get(turn).map(|m| m.text.lines().next().unwrap_or("").chars().take(60).collect()).unwrap_or_default();
        if !done.is_empty() {
            a.msgs.push(crate::agent::Msg { role: crate::agent::Role::Info, text: format!("{} {}", crate::i18n::tr("Deshecho; vuelven a estar como antes:"), done.join(", ")), streaming: false });
            a.note_next = Some(format!("El usuario ha deshecho tus cambios desde su mensaje «{asked}»: estos ficheros vuelven a estar como antes de él: {}. Lo que cambiaste en ellos desde entonces ya no está.", done.join(", ")));
        }
        if !failed.is_empty() {
            a.msgs.push(crate::agent::Msg { role: crate::agent::Role::Error, text: format!("{} {}", crate::i18n::tr("No se pudieron deshacer:"), failed.join(", ")), streaming: false });
        }
        self.watch.last_check = None;
        self.explorer.refresh();
    }

    /// Compara un fichero como estaba antes de que Claude lo cambiara (en
    /// esta conversación) con como está ahora.
    pub fn agent_show_change(&mut self, path: PathBuf) {
        let Some(c) = self.agent.changes.iter().find(|c| c.path == path) else { return };
        let before = c.before.clone().unwrap_or_default();
        let now = std::fs::read_to_string(&path).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.open_diff(&format!("{name} ({})", crate::i18n::tr("antes de Claude")), &before, &format!("{name} ({})", crate::i18n::tr("ahora")), &now);
    }

    /// El menú de los ficheros cambiados en la conversación.
    pub fn agent_changes_menu(&mut self, at: egui::Pos2) {
        use crate::dialogs::{Menu, MenuItem};
        let mut paths: Vec<PathBuf> = Vec::new();
        for c in &self.agent.changes {
            if !paths.contains(&c.path) {
                paths.push(c.path.clone());
            }
        }
        let mut items: Vec<MenuItem> = paths
            .iter()
            .map(|p| {
                let name = p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned();
                MenuItem::new(&name, "", crate::app::Action::AgentShowChange(p.clone()))
            })
            .collect();
        if let Some(first) = self.agent.changes.iter().map(|c| c.turn).min() {
            items.push(MenuItem::new("Revisar todos los cambios juntos", "", crate::app::Action::AgentSessionDiff).sep());
            items.push(MenuItem::new("Deshacer todos los cambios de la conversación", "", crate::app::Action::AgentRewind(first)).enabled(!self.agent.running));
        }
        self.menu = Some(Menu::new(at, items));
    }

    /// El plan que propone Claude (ExitPlanMode), en una pestaña con su
    /// vista previa; se aprueba o se piden cambios desde la conversación.
    fn plan_tick(&mut self) {
        let Some(ask) = self.agent.ask.as_mut() else { return };
        if ask.tool != "ExitPlanMode" || ask.reviewed {
            return;
        }
        ask.reviewed = true;
        let plan = ask.input["plan"].as_str().unwrap_or("").to_string();
        if plan.trim().is_empty() {
            return;
        }
        // La pestaña del plan anterior se cambia por esta.
        if let Some(i) = self.agent.plan_doc.and_then(|id| self.docs.iter().position(|d| d.id == id)) {
            self.close_doc_pub(i);
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut d = crate::doc::Doc::scratch(id, &format!("{}.md", crate::i18n::tr("Plan de Claude")), &plan, &self.syn);
        d.preview = Some(Box::new(crate::preview::PreviewState::new(false).with_zoom(self.settings.preview_zoom)));
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        self.agent.plan_doc = Some(id);
    }

    /// Le dice a Claude qué cambiar del plan (lo escrito en la caja).
    pub fn plan_feedback(&mut self) {
        let text = self.agent.input.trim().to_string();
        if text.is_empty() {
            self.say("Escribe en la caja qué quieres que cambie del plan y vuelve a pulsar «Pedir cambios»", false);
            self.agent.focus_input = true;
            return;
        }
        self.agent.input.clear();
        self.agent.plan_answer(&text);
    }

    /// Vuelve a abrir la pestaña de revisión (si se cerró).
    pub fn review_show(&mut self) {
        if let Some(r) = &self.agent.review {
            if let Some(i) = self.docs.iter().position(|d| d.id == r.doc) {
                self.active = i;
                return;
            }
            self.agent.review = None;
        }
        if let Some(a) = self.agent.ask.as_mut() {
            a.reviewed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::DiffView;
    use serde_json::json;

    #[test]
    fn proponer() {
        let before = "uno\ndos\ntres\n";
        assert_eq!(propose("Edit", &json!({"old_string": "dos", "new_string": "DOS"}), before).unwrap(), "uno\nDOS\ntres\n");
        assert_eq!(propose("Edit", &json!({"old_string": "nada", "new_string": "x"}), before), None);
        assert_eq!(propose("Write", &json!({"content": "hola"}), before).unwrap(), "hola");
        let multi = json!({"edits": [{"old_string": "uno", "new_string": "1"}, {"old_string": "tres", "new_string": "3"}]});
        assert_eq!(propose("MultiEdit", &multi, before).unwrap(), "1\ndos\n3\n");
        // CRLF en el disco y «\n» en lo de Claude.
        assert_eq!(propose("Edit", &json!({"old_string": "a\nb", "new_string": "a\nB"}), "a\r\nb\r\n").unwrap(), "a\r\nB\r\n");
    }

    #[test]
    fn aceptar_a_trozos() {
        let before = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let input = json!({"file_path": "x", "old_string": "b\nc\nd\ne\nf\ng", "new_string": "B\nc\nd\ne\nf\nG"});
        let after = propose("Edit", &input, before).unwrap();
        let mut dv = DiffView::new("x (ahora)", before, "x (Claude)", &after);
        dv.start_review(true);
        assert_eq!(dv.review_count(), (0, 2));
        // Se acepta el primero y se rechaza el segundo.
        dv.review = Some(vec![Some(true), Some(false)]);
        let merged = dv.merged();
        assert_eq!(merged, "a\nB\nc\nd\ne\nf\ng\nh\n");
        let out = partial_input("Edit", &input, before, &merged);
        assert_eq!(out["old_string"], input["old_string"]);
        assert_eq!(out["new_string"], "B\nc\nd\ne\nf\ng");
        // Lo que escribiría la CLI con eso es lo aceptado.
        assert_eq!(propose("Edit", &out, before).unwrap(), merged);
        // Write: el contenido entero.
        let w = partial_input("Write", &json!({"content": after}), before, &merged);
        assert_eq!(w["content"], merged);
    }
}
