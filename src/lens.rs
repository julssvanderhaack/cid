//! Lo que el servidor de lenguaje sabe de cada función: cuántas veces se usa
//! («3 referencias», al final de su línea) y su jerarquía de llamadas (quién
//! la llama y a quién llama).

use crate::app::{Action, App};
use crate::code::Wait;
use crate::i18n::tr;
use std::collections::HashMap;
use std::time::Duration;

/// Cuántas funciones del fichero se preguntan como mucho.
const MAX_SYMBOLS: usize = 120;

#[derive(Default)]
pub struct Lens {
    /// Las referencias: (documento, versión, línea → cuántas).
    pub refs: Option<(u64, u64, HashMap<usize, usize>)>,
    pub(crate) asked: Option<(u64, u64)>,
    /// Las respuestas que faltan para esa versión.
    pub(crate) pending: usize,
    partial: HashMap<usize, usize>,
    /// Sin servidor (aún arrancando, o la carpeta sin confiar): cuándo volver a probar.
    retry_at: Option<std::time::Instant>,
}

impl App {
    /// Pide las referencias de las funciones del fichero, cuando lleva un
    /// momento sin cambiar.
    pub fn lens_tick(&mut self) {
        if !self.settings.ref_counts {
            return;
        }
        let Some(doc) = self.doc() else { return };
        if doc.path.is_none() || doc.is_media() || doc.temp || doc.buf.len_chars() > 2_000_000 {
            return;
        }
        let key = (doc.id, doc.buf.version());
        if self.lens.asked == Some(key) || self.lens.retry_at.is_some_and(|t| t > std::time::Instant::now()) {
            return;
        }
        if doc.buf.idle_for() < Duration::from_millis(700) {
            self.ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        let syms = doc.syn.symbols(&doc.buf, 4);
        let spots: Vec<(usize, usize)> = syms
            .iter()
            .filter(|s| matches!(s.kind, 1 | 2))
            .take(MAX_SYMBOLS)
            .filter_map(|s| {
                let text = doc.buf.line_text(s.line);
                // El nombre, sin lo de delante (Clase::nombre).
                let name = s.name.rsplit("::").next().unwrap_or(&s.name).rsplit('.').next().unwrap_or(&s.name);
                let byte = text.find(name)?;
                let c16: usize = text[..byte].encode_utf16().count();
                Some((s.line, c16))
            })
            .collect();
        let caret = doc.caret;
        let Some((lsp_key, path, ..)) = self.lsp_at(caret) else {
            // Sin servidor no hay nada que preguntar: se vuelve a probar dentro de un rato.
            self.lens.retry_at = Some(std::time::Instant::now() + Duration::from_secs(4));
            return;
        };
        self.lens.retry_at = None;
        self.lens.asked = Some(key);
        self.lens.partial.clear();
        self.lens.pending = spots.len();
        let Some(lsp) = self.lsps.get_mut(&lsp_key) else { return };
        for (line, c16) in spots {
            let rid = lsp.locations("references", &path, line, c16);
            self.code.wait.insert(rid, Wait::Refs { doc: key.0, version: key.1, line, path: path.clone() });
        }
    }

    /// Ha llegado lo de una función.
    pub(crate) fn refs_arrived(&mut self, doc: u64, version: u64, line: usize, path: &std::path::Path, locs: &[crate::lsp::Location]) {
        if self.lens.asked != Some((doc, version)) {
            return;
        }
        // Sin contar la propia definición.
        let n = locs.iter().filter(|l| !(l.path == path && l.line == line)).count();
        self.lens.partial.insert(line, n);
        self.lens.pending = self.lens.pending.saturating_sub(1);
        // Se enseña en cuanto llega todo (o cada pocas, si son muchas).
        if self.lens.pending == 0 || self.lens.partial.len().is_multiple_of(16) {
            self.lens.refs = Some((doc, version, self.lens.partial.clone()));
        }
    }

    pub(crate) fn refs_failed(&mut self) {
        self.lens.pending = self.lens.pending.saturating_sub(1);
    }

    /// «N referencias» de cada línea del documento activo que las tenga.
    pub fn ref_marks(&self) -> Vec<(usize, String)> {
        let Some(doc) = self.doc() else { return vec![] };
        let Some((d, v, map)) = &self.lens.refs else { return vec![] };
        if *d != doc.id || *v != doc.buf.version() || !self.settings.ref_counts {
            return vec![];
        }
        let mut out: Vec<(usize, String)> =
            map.iter().map(|(l, n)| (*l, if *n == 1 { tr("1 referencia").into_owned() } else { format!("{n} {}", tr("referencias")) })).collect();
        out.sort();
        out
    }

    /// La jerarquía de llamadas de la función del cursor.
    pub fn call_hierarchy(&mut self, incoming: bool) {
        let Some(doc) = self.doc() else { return };
        let caret = doc.caret;
        let word = doc.buf.slice(doc.word_at(caret).0, doc.word_at(caret).1);
        match self.lsp_at(caret) {
            Some((key, path, line, c16)) => {
                if let Some(lsp) = self.lsps.get_mut(&key) {
                    let rid = lsp.prepare_calls(&path, line, c16);
                    self.code.wait.insert(rid, Wait::CallPrepare { incoming, key, word });
                }
            }
            None => self.say(tr("Hace falta el servidor de lenguaje de este fichero"), true),
        }
    }

    pub(crate) fn call_items_arrived(&mut self, incoming: bool, key: String, word: String, items: Vec<serde_json::Value>) {
        let Some(item) = items.into_iter().next() else {
            self.say(format!("{} «{word}»", tr("No hay ninguna función en")), true);
            return;
        };
        let name = item["name"].as_str().unwrap_or(&word).to_string();
        if let Some(lsp) = self.lsps.get_mut(&key) {
            let rid = lsp.calls(&item, incoming);
            self.code.wait.insert(rid, Wait::Calls { incoming, key, name, item });
        }
    }

    pub(crate) fn calls_arrived(&mut self, incoming: bool, key: String, name: String, item: serde_json::Value, list: Vec<crate::lsp::Call>) {
        let _ = (&key, &item);
        if list.is_empty() {
            let what = if incoming { "Nadie llama a" } else { "No llama a ninguna función:" };
            self.say(format!("{} {name}", tr(what)), false);
            return;
        }
        let mut cache = HashMap::new();
        let items: Vec<(String, Action)> = list
            .into_iter()
            .map(|c| {
                let rel = c.path.strip_prefix(&self.root).unwrap_or(&c.path).to_string_lossy().into_owned();
                let text = self.line_of_file(&c.path, c.line, &mut cache);
                let col = crate::code::col_chars(&text, c.col16);
                let times = if c.times > 1 { format!("  ×{}", c.times) } else { String::new() };
                (format!("{}{times}\t{rel}:{}", c.name, c.line + 1), Action::OpenAt(c.path, c.line, col))
            })
            .collect();
        let title = if incoming { format!("{} {name}", tr("Quién llama a")) } else { format!("{} {name}", tr("A qué llama")) };
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&title, items));
    }
}
