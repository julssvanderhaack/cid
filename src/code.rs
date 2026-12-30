//! Lo que el editor sabe del código: ir a la definición, a la declaración o a
//! los usos de lo que hay bajo el cursor, renombrarlo, los errores y avisos,
//! la ayuda al pasar el ratón y la firma de la función que se escribe. Lo
//! dice el servidor LSP del lenguaje si está instalado; si no, la definición
//! sale del índice del proyecto y los usos, de buscar la palabra.

use crate::app::{Action, App, Focus};
use crate::complete::Item;
use crate::dialogs::{Dialog, PromptKind};
use crate::doc::{is_word, Doc};
use crate::index::Index;
use crate::lsp::{Diag, Event, TextEdit};
use crate::theme::alpha;
use crate::widgets::{mono, Look};
use egui::{pos2, vec2, Pos2, Rect, Stroke, Ui};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goto {
    Definition,
    Declaration,
    Implementation,
    References,
    /// La definición en una ventanita, sin ir a ella.
    Peek,
}

/// La ventanita con la definición: el fichero, la línea buscada, las líneas que se ven (desde `first`) y el título.
pub struct Peek {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub first: usize,
    pub lines: Vec<String>,
    pub title: String,
}

pub(crate) enum Wait {
    Goto { what: Goto, word: String },
    Hover { doc: u64, pos: usize, at: Pos2 },
    Signature { doc: u64, line: usize },
    /// Con la versión de cada fichero abierto al pedirlo: si se ha escrito
    /// después, los cambios del servidor caerían en otro sitio.
    Rename(Vec<(u64, u64)>),
    /// Arreglos de una línea: para la bombilla, o para enseñarlos ya (Ctrl+.).
    Actions { doc: u64, version: u64, line: usize, menu: bool },
    Resolve,
    Hints { doc: u64, version: u64 },
    /// Las referencias de una función, para «N referencias».
    Refs { doc: u64, version: u64, line: usize, path: PathBuf },
    /// La jerarquía de llamadas: primero qué función hay, luego sus llamadas.
    CallPrepare { incoming: bool, key: String, word: String },
    Calls { incoming: bool, key: String, name: String, item: serde_json::Value },
    /// Lo ha pedido el agente de IA (ver `edmcp.rs`).
    Mcp,
}

#[derive(Default)]
pub struct CodeState {
    pub index: Option<Index>,
    worker: Option<crate::index::Worker>,
    pub diags: HashMap<PathBuf, Vec<Diag>>,
    /// Cuándo llegaron los últimos de cada fichero.
    pub(crate) diag_at: HashMap<PathBuf, Instant>,
    pub(crate) wait: HashMap<i64, Wait>,
    /// La bombilla: (documento, versión, línea, sus arreglos).
    pub bulb: Option<(u64, u64, usize, Vec<crate::lsp::CodeAction>)>,
    pub(crate) bulb_asked: Option<(u64, u64, usize)>,
    pub(crate) caret_since: Option<((u64, usize), Instant)>,
    /// Los arreglos del menú que se ve.
    pub(crate) menu_actions: Vec<crate::lsp::CodeAction>,
    /// Las pistas en línea: (documento, versión, las pistas).
    pub hints: Option<(u64, u64, Vec<crate::lsp::Hint>)>,
    pub peek: Option<Peek>,
    pub(crate) hints_asked: Option<(u64, u64)>,
    /// Sobre qué está parado el ratón: fichero, posición, desde cuándo y si ya se ha preguntado.
    rest: Option<(u64, usize, Instant, bool)>,
    /// La nota que se ve junto al ratón.
    pub tip: Option<(Pos2, String, u8)>,
    /// La firma de la función que se está escribiendo, y en qué línea.
    pub sig: Option<(String, u64, usize)>,
    synced: (u64, u64),
    sync_at: Option<Instant>,
}

/// La columna en caracteres de una columna UTF-16 de esa línea.
pub fn col_chars(text: &str, col16: usize) -> usize {
    let mut n16 = 0;
    for (i, c) in text.chars().enumerate() {
        if n16 >= col16 {
            return i;
        }
        n16 += c.len_utf16();
    }
    text.chars().count()
}

fn col16(text: &str, col: usize) -> usize {
    text.chars().take(col).map(|c| c.len_utf16()).sum()
}

/// La palabra que hay en `pos` (o justo antes).
pub fn word_at(doc: &Doc, pos: usize) -> Option<(usize, usize, String)> {
    let n = doc.buf.len_chars();
    let pos = pos.min(n);
    let (mut a, mut b) = (pos, pos);
    // (algo de miles de letras seguidas, como un base64, no es una palabra)
    let (lo, n) = (pos.saturating_sub(1000), n.min(pos + 1000));
    while a > lo && doc.buf.char_at(a - 1).is_some_and(is_word) {
        a -= 1;
    }
    while b < n && doc.buf.char_at(b).is_some_and(is_word) {
        b += 1;
    }
    (b > a).then(|| (a, b, doc.buf.slice(a, b)))
}

/// Dónde aparece la palabra entera en el proyecto (se busca aquí mismo).
pub(crate) fn rg_word(root: &Path, word: &str) -> Vec<(PathBuf, usize, usize)> {
    let Ok(re) = regex::Regex::new(&format!(r"\b{}\b", regex::escape(word))) else { return vec![] };
    crate::psearch::native_grep(root, &re, 2000)
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, ':');
            let (file, line, body) = (it.next()?, it.next()?.parse::<usize>().ok()?, it.next()?);
            let col = re.find(body).map(|m| body[..m.start()].chars().count()).unwrap_or(0);
            Some((root.join(file), line.saturating_sub(1), col))
        })
        .collect()
}

impl App {
    // ---- el índice del proyecto ----

    pub fn start_index(&mut self) {
        self.code.worker = Some(crate::index::Worker::spawn(self.root.clone(), self.ctx.clone()));
    }

    pub fn index_changed(&mut self, path: &Path) {
        if path.starts_with(&self.root) && !self.code.worker.as_mut().is_some_and(|worker| worker.changed(path)) {
            self.start_index();
        }
    }

    fn poll_index(&mut self) {
        if let Some(index) = self.code.worker.as_ref().and_then(|worker| worker.poll()) {
            if index.root == self.root {
                self.code.index = Some(index);
            }
        }
    }

    /// Las funciones y tipos del proyecto que empiezan así, para el autocompletado.
    pub fn index_items(&self, prefix: &str) -> Vec<Item> {
        let Some(index) = &self.code.index else { return vec![] };
        if prefix.chars().count() < 2 {
            return vec![];
        }
        index
            .starting(prefix, 40)
            .into_iter()
            .map(|s| {
                let file = index.path(s).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Item { label: s.name.clone(), insert: s.name.clone(), detail: format!("{} · {file}", crate::i18n::tr(if s.kind == 2 { "tipo" } else { "función" })), snippet: None }
            })
            .collect()
    }

    // ---- hablar con el servidor ----

    /// El servidor del fichero que se ve, con su texto al día, y dónde está `pos`.
    pub(crate) fn lsp_at(&mut self, pos: usize) -> Option<(String, PathBuf, usize, usize)> {
        let ctx = self.ctx.clone();
        let doc = self.docs.get(self.active)?;
        if doc.is_media() || doc.big() || doc.buf.len_chars() > 2_000_000 {
            return None;
        }
        let path = doc.path.clone()?;
        let syntax = self.syn.set.syntaxes()[doc.syn.syntax].name.clone();
        let (key, lang) = self.lsp_key(&syntax, &ctx)?;
        let doc = &self.docs[self.active];
        let (line, col) = doc.buf.line_col(pos.min(doc.buf.len_chars()));
        let c16 = col16(&doc.buf.line_text(line), col);
        let l = self.lsps.get_mut(&key)?;
        l.sync(&path, lang, doc.buf.version(), || doc.buf.text());
        self.code.synced = (doc.id, doc.buf.version());
        Some((key, path, line, c16))
    }

    /// Mantiene al servidor al tanto del texto (para sus errores y avisos),
    /// un momento después de dejar de escribir.
    fn sync_lsp(&mut self) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let now = (doc.id, doc.buf.version());
        if now == self.code.synced || doc.path.is_none() || doc.is_media() {
            self.code.sync_at = None;
            return;
        }
        match self.code.sync_at {
            None => {
                self.code.sync_at = Some(Instant::now() + Duration::from_millis(400));
                self.ctx.request_repaint_after(Duration::from_millis(420));
            }
            Some(at) if Instant::now() >= at => {
                self.code.sync_at = None;
                let caret = doc.caret;
                if self.lsp_at(caret).is_none() {
                    self.code.synced = now;
                }
            }
            Some(_) => self.ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }

    /// Un documento abierto y el disco vuelven a decir lo mismo (se ha guardado,
    /// o se ha vuelto a leer): que lo sepan los servidores.
    pub(crate) fn lsp_saved(&mut self, path: &Path) {
        self.disk.ours(path);
        if self.lsps.is_empty() {
            return;
        }
        let Some(doc) = self.docs.iter().find(|d| d.path.as_deref() == Some(path) && !d.is_media()) else { return };
        for l in self.lsps.values_mut() {
            l.disk_changed(&[(path.to_path_buf(), crate::disk::Change::Changed)]);
            if l.is_open(path) {
                let text = doc.buf.text();
                l.sync(path, "", doc.buf.version(), || text.clone());
                l.saved(path, &text);
            }
        }
        self.lsp_recheck(&[path]);
    }

    /// Ha cambiado algo fuera del editor. Lo que esté abierto se avisa al
    /// volver a leerlo (`files_tick`).
    pub(crate) fn lsp_disk_changed(&mut self, changes: &[(PathBuf, crate::disk::Change)]) {
        for l in self.lsps.values_mut() {
            l.disk_changed(changes);
        }
        let closed: Vec<&Path> = changes.iter().map(|c| c.0.as_path()).filter(|p| !self.docs.iter().any(|d| d.path.as_deref() == Some(*p))).collect();
        self.lsp_recheck(&closed);
    }

    /// Que vuelvan a comprobar por unos ficheros que no tienen abiertos: los
    /// que lo hacen al guardar no se mueven si no se les dice que se ha
    /// guardado alguno de los suyos.
    fn lsp_recheck(&mut self, paths: &[&Path]) {
        for (key, l) in self.lsps.iter_mut() {
            let theirs = paths.iter().filter(|p| !l.is_open(p)).any(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let syntax = &self.syn.set.syntaxes()[self.syn.detect(&name, "")].name;
                crate::lsp::server_for(syntax).is_some_and(|(cmds, _)| cmds.iter().any(|c| c[0] == key))
            });
            if !theirs {
                continue;
            }
            let open = self.docs.iter().filter(|d| !d.dirty() && !d.is_media()).find_map(|d| d.path.as_ref().filter(|p| l.is_open(p)).map(|p| (d, p)));
            if let Some((d, p)) = open {
                let text = d.buf.text();
                l.sync(p, "", d.buf.version(), || text.clone());
                l.saved(p, &text);
            }
        }
    }

    pub fn poll_lsp(&mut self) {
        self.poll_index();
        self.sync_lsp();
        self.actions_tick();
        self.lens_tick();
        let mut events = Vec::new();
        for l in self.lsps.values_mut() {
            events.extend(l.poll());
        }
        for ev in events {
            match ev {
                Event::Completion(id, items) => self.completion_arrived(id, items),
                Event::Diagnostics(path, list) => {
                    self.code.diag_at.insert(path.clone(), Instant::now());
                    if list.is_empty() {
                        self.code.diags.remove(&path);
                    } else {
                        self.code.diags.insert(path, list);
                    }
                }
                Event::Locations(id, locs) => {
                    let w = self.code.wait.remove(&id);
                    if let Some(Wait::Mcp) = w {
                        self.edmcp.got.insert(id, crate::edmcp::Got::Places(locs));
                        continue;
                    }
                    if let Some(Wait::Refs { doc, version, line, path }) = &w {
                        self.refs_arrived(*doc, *version, *line, path, &locs);
                    }
                    if let Some(Wait::Goto { what, word }) = w {
                        let mut cache: HashMap<PathBuf, Vec<String>> = HashMap::new();
                        let list: Vec<(PathBuf, usize, usize)> = locs
                            .into_iter()
                            .map(|l| {
                                let text = self.line_of_file(&l.path, l.line, &mut cache);
                                let col = col_chars(&text, l.col16);
                                (l.path, l.line, col)
                            })
                            .collect();
                        if list.is_empty() {
                            self.goto_fallback(what, &word);
                        } else {
                            self.show_locations(what, &word, list);
                        }
                    }
                }
                Event::Hover(id, text) => {
                    if let Some(Wait::Hover { doc, pos, at }) = self.code.wait.remove(&id) {
                        let still = self.code.rest.is_some_and(|(d, p, _, _)| d == doc && p == pos);
                        if still && !text.is_empty() {
                            self.code.tip = Some((at, text, 0));
                        }
                    }
                }
                Event::Signature(id, label) => {
                    if let Some(Wait::Signature { doc, line }) = self.code.wait.remove(&id) {
                        self.code.sig = (!label.is_empty()).then_some((label, doc, line));
                    }
                }
                Event::Actions(id, list) => self.actions_arrived(id, list),
                Event::Resolved(id, action) => {
                    if let Some(Wait::Resolve) = self.code.wait.remove(&id) {
                        self.run_resolved(action);
                    }
                }
                Event::ApplyEdit(files) => {
                    let (f, e) = self.apply_edits(files);
                    if e > 0 {
                        self.say(format!("{e} {} {f} {}", crate::i18n::tr("cambios en"), crate::i18n::tr("ficheros (sin guardar)")), false);
                    }
                }
                Event::Hints(id, list) => {
                    if let Some(Wait::Hints { doc, version }) = self.code.wait.remove(&id) {
                        self.code.hints = Some((doc, version, list));
                    }
                }
                Event::CallItems(id, items) => {
                    if let Some(Wait::CallPrepare { incoming, key, word }) = self.code.wait.remove(&id) {
                        self.call_items_arrived(incoming, key, word, items);
                    }
                }
                Event::Calls(id, list) => {
                    if let Some(Wait::Calls { incoming, key, name, item }) = self.code.wait.remove(&id) {
                        self.calls_arrived(incoming, key, name, item, list);
                    }
                }
                Event::Rename(id, files) if matches!(self.code.wait.get(&id), Some(Wait::Mcp)) => {
                    self.code.wait.remove(&id);
                    self.edmcp.got.insert(id, crate::edmcp::Got::Edits(files));
                }
                Event::Rename(id, files) => {
                    if let Some(Wait::Rename(versions)) = self.code.wait.remove(&id) {
                        let changed = versions.iter().any(|(doc, v)| self.docs.iter().any(|d| d.id == *doc && d.buf.version() != *v));
                        if changed {
                            self.say("El texto ha cambiado mientras se renombraba: no se ha tocado nada, vuelve a intentarlo", true);
                        } else {
                            self.apply_rename(files);
                        }
                    }
                }
                Event::Failed(id) => {
                    match self.code.wait.remove(&id) {
                        Some(Wait::Mcp) => {
                            self.edmcp.got.insert(id, crate::edmcp::Got::Failed);
                        }
                        Some(Wait::Goto { what, word }) => self.goto_fallback(what, &word),
                        Some(Wait::Rename(_)) => self.say("El servidor no ha podido renombrarlo", true),
                        Some(Wait::Actions { menu: true, .. }) => self.say(crate::i18n::tr("No hay arreglos ni refactorizaciones aquí"), false),
                        Some(Wait::Refs { .. }) => self.refs_failed(),
                        Some(Wait::CallPrepare { .. } | Wait::Calls { .. }) => self.say("El servidor de lenguaje no sabe hacer la jerarquía de llamadas", true),
                        _ => {}
                    }
                }
            }
        }
    }

    /// La línea `line` de un fichero: del que está abierto o del disco.
    pub(crate) fn line_of_file(&self, path: &Path, line: usize, cache: &mut HashMap<PathBuf, Vec<String>>) -> String {
        if let Some(d) = self.docs.iter().find(|d| d.path.as_deref() == Some(path)) {
            return if line < d.buf.len_lines() { d.buf.line_text(line) } else { String::new() };
        }
        let lines = cache
            .entry(path.to_path_buf())
            .or_insert_with(|| std::fs::read_to_string(path).map(|t| t.lines().map(|l| l.to_string()).collect()).unwrap_or_default());
        lines.get(line).cloned().unwrap_or_default()
    }

    // ---- ir a la definición, a la declaración, a los usos ----

    pub fn goto(&mut self, what: Goto) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let caret = doc.caret;
        let Some((_, _, word)) = word_at(doc, caret) else {
            self.say("No hay un nombre bajo el cursor", true);
            return;
        };
        if let Some((key, path, line, c16)) = self.lsp_at(caret) {
            if let Some(l) = self.lsps.get_mut(&key) {
                let method = match what {
                    Goto::Definition => "definition",
                    Goto::Declaration => "declaration",
                    Goto::Implementation => "implementation",
                    Goto::References => "references",
                    Goto::Peek => "definition",
                };
                let id = l.locations(method, &path, line, c16);
                self.code.wait.insert(id, Wait::Goto { what, word });
                return;
            }
        }
        self.goto_fallback(what, &word);
    }

    /// Sin servidor (o sin respuesta): el índice del proyecto, o buscar la palabra.
    fn goto_fallback(&mut self, what: Goto, word: &str) {
        let here = self.doc().and_then(|d| d.path.clone().map(|p| (p, d.buf.line_of(d.caret.min(d.buf.len_chars())))));
        let mut list: Vec<(PathBuf, usize, usize)> = Vec::new();
        if what == Goto::References {
            list = rg_word(&self.root, word);
        } else if let Some(index) = &self.code.index {
            let syms = index.find(word);
            let want_decl = what == Goto::Declaration;
            let pick = |decl: bool| -> Vec<(PathBuf, usize, usize)> {
                syms.iter().filter(|s| s.decl == decl).map(|s| (index.path(s).to_path_buf(), s.line as usize, 0)).collect()
            };
            list = pick(want_decl);
            if list.is_empty() {
                list = pick(!want_decl);
            }
            // Donde ya se está no es adonde se quiere ir.
            if list.len() > 1 {
                if let Some((p, l)) = &here {
                    list.retain(|(fp, fl, _)| !(fp == p && fl == l));
                }
            }
            let mut cache = HashMap::new();
            for item in list.iter_mut() {
                let text = self.line_of_file(&item.0, item.1, &mut cache);
                item.2 = text.find(word).map(|b| text[..b].chars().count()).unwrap_or(0);
            }
        }
        if list.is_empty() {
            let what = match what {
                Goto::Definition => "la definición",
                Goto::Declaration => "la declaración",
                Goto::Implementation => "la implementación",
                Goto::References => "usos",
                Goto::Peek => "la definición",
            };
            self.say(format!("No se ha encontrado {what} de «{word}»"), true);
        } else {
            self.show_locations(what, word, list);
        }
    }

    /// Uno: se va; varios: se eligen de una lista.
    fn show_locations(&mut self, what: Goto, word: &str, mut list: Vec<(PathBuf, usize, usize)>) {
        list.dedup();
        if what == Goto::Peek {
            let (p, l, c) = list.remove(0);
            let mut cache = HashMap::new();
            let first = l.saturating_sub(3);
            let lines: Vec<String> = (first..first + 16).map(|i| self.line_of_file(&p, i, &mut cache)).collect();
            // Sin las líneas vacías del final.
            let keep = lines.iter().rposition(|x| !x.trim().is_empty()).map(|i| i + 1).unwrap_or(0).max(l - first + 1);
            let rel = p.strip_prefix(&self.root).unwrap_or(&p).to_string_lossy().into_owned();
            self.code.peek = Some(Peek { title: format!("{rel}:{}", l + 1), path: p, line: l, col: c, first, lines: lines[..keep.min(lines.len())].to_vec() });
            return;
        }
        if what == Goto::References && list.len() > 1 {
            self.show_usages(word, list);
            return;
        }
        if list.len() == 1 && what != Goto::References {
            let (p, l, c) = list.remove(0);
            self.actions.push(Action::OpenAt(p, l, c));
            return;
        }
        let mut cache = HashMap::new();
        let items = list
            .into_iter()
            .take(1000)
            .map(|(p, l, c)| {
                let rel = p.strip_prefix(&self.root).unwrap_or(&p).to_string_lossy().into_owned();
                let text = self.line_of_file(&p, l, &mut cache);
                let text: String = text.trim().chars().take(90).collect();
                (format!("{rel}:{}    {text}", l + 1), Action::OpenAt(p, l, c))
            })
            .collect();
        let title = match what {
            Goto::Definition => format!("Definiciones de «{word}»"),
            Goto::Declaration => format!("Declaraciones de «{word}»"),
            Goto::Implementation => format!("Implementaciones de «{word}»"),
            Goto::References => format!("Usos de «{word}»"),
            Goto::Peek => String::new(),
        };
        self.dialog = Some(Dialog::picker(&title, items));
    }

    pub fn open_at(&mut self, path: &Path, line: usize, col: usize) {
        self.open_path(path);
        if let Some(d) = self.doc_mut() {
            if d.path.as_deref().is_some_and(|p| p.file_name() == path.file_name()) && !d.is_media() {
                let line = line.min(d.buf.len_lines().saturating_sub(1));
                let pos = d.buf.line_start(line) + col.min(d.buf.line_len(line));
                d.set_caret(pos, false);
                d.center = true;
            }
        }
        self.focus = Focus::Editor;
    }

    // ---- renombrar ----

    pub fn rename_prompt(&mut self) {
        let Some(doc) = self.docs.get(self.active) else { return };
        match word_at(doc, doc.caret) {
            Some((_, _, word)) => self.dialog = Some(Dialog::prompt("Renombrar en todo el proyecto", word, PromptKind::RenameSymbol)),
            None => self.say("No hay un nombre bajo el cursor", true),
        }
    }

    pub fn rename_to(&mut self, new_name: &str) {
        let Some(caret) = self.doc().map(|d| d.caret) else { return };
        match self.lsp_at(caret) {
            Some((key, path, line, c16)) => {
                if let Some(l) = self.lsps.get_mut(&key) {
                    let id = l.rename(&path, line, c16, new_name);
                    let versions = self.docs.iter().map(|d| (d.id, d.buf.version())).collect();
                    self.code.wait.insert(id, Wait::Rename(versions));
                }
            }
            None => self.say("Para renombrar hace falta el servidor LSP del lenguaje", true),
        }
    }

    fn apply_rename(&mut self, files: Vec<(PathBuf, Vec<TextEdit>)>) {
        let (n_files, n_edits) = self.apply_edits(files);
        self.say(format!("Renombrado: {n_edits} cambios en {n_files} ficheros (sin guardar)"), false);
    }

    /// Aplica los cambios que manda el servidor, fichero a fichero (abriéndolos
    /// si hace falta). Devuelve cuántos ficheros y cuántos cambios.
    pub(crate) fn apply_edits(&mut self, files: Vec<(PathBuf, Vec<TextEdit>)>) -> (usize, usize) {
        let back = self.doc().map(|d| d.id);
        let (mut n_files, mut n_edits) = (0, 0);
        for (path, edits) in files {
            if edits.is_empty() {
                continue;
            }
            self.open_path(&path);
            // El fichero de verdad (la misma ruta), no otro que se llame igual
            // (mod.rs, index.ts…) si no se ha podido abrir.
            let same = |p: &std::path::Path| p == path || std::fs::canonicalize(p).ok().is_some_and(|c| std::fs::canonicalize(&path).ok().as_ref() == Some(&c));
            let Some(i) = self.docs.iter().position(|d| d.path.as_deref().is_some_and(same)) else { continue };
            let Some(doc) = self.docs.get_mut(i) else { continue };
            let at = |doc: &Doc, line: usize, c16: usize| -> usize {
                let line = line.min(doc.buf.len_lines().saturating_sub(1));
                doc.buf.line_start(line) + col_chars(&doc.buf.line_text(line), c16)
            };
            let mut ranges: Vec<(usize, usize, String, usize)> =
                edits.into_iter().enumerate().map(|(k, e)| (at(doc, e.line, e.col16), at(doc, e.end_line, e.end_col16), e.text, k)).collect();
            // De atrás adelante; los que van en el mismo sitio, el último
            // primero, para que queden en el orden en que vienen.
            ranges.sort_by_key(|r| (std::cmp::Reverse(r.0), std::cmp::Reverse(r.3)));
            doc.buf.break_group();
            doc.buf.hold = true;
            for (a, b, text, _) in &ranges {
                doc.replace_range(*a, *b, text);
            }
            doc.buf.hold = false;
            doc.buf.break_group();
            n_files += 1;
            n_edits += ranges.len();
        }
        if let Some(i) = back.and_then(|id| self.docs.iter().position(|d| d.id == id)) {
            self.active = i;
        }
        (n_files, n_edits)
    }

    // ---- errores y avisos ----

    pub fn diags_of(&self, doc: &Doc) -> &[Diag] {
        doc.path.as_ref().and_then(|p| self.code.diags.get(p)).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn show_problems(&mut self) {
        let Some(doc) = self.doc() else { return };
        let Some(path) = doc.path.clone() else { return };
        let items: Vec<(String, Action)> = self
            .diags_of(doc)
            .iter()
            .map(|d| {
                let kind = match d.severity {
                    1 => "error",
                    2 => "aviso",
                    _ => "nota",
                };
                let text = doc.buf.line_text(d.line.min(doc.buf.len_lines().saturating_sub(1)));
                let msg = d.message.lines().next().unwrap_or("");
                (format!("{}  {kind}: {msg}", d.line + 1), Action::OpenAt(path.clone(), d.line, col_chars(&text, d.col16)))
            })
            .collect();
        if !items.is_empty() {
            self.dialog = Some(Dialog::picker("Errores y avisos", items));
        }
    }

    // ---- al pasar el ratón ----

    /// `hover`: la posición del texto bajo el ratón parado y dónde está en pantalla.
    pub fn hover_tick(&mut self, hover: Option<(usize, Pos2)>) {
        let Some((pos, at)) = hover else {
            self.code.rest = None;
            self.code.tip = None;
            return;
        };
        let Some(doc) = self.docs.get(self.active) else { return };
        let id = doc.id;
        match self.code.rest {
            Some((d, p, _, _)) if d == id && p == pos => {}
            _ => {
                self.code.rest = Some((id, pos, Instant::now(), false));
                self.code.tip = None;
            }
        }
        let Some((_, _, since, asked)) = self.code.rest else { return };
        if asked {
            return;
        }
        let waited = since.elapsed();
        // Un error o un aviso ahí: se dice enseguida.
        let (line, col) = doc.buf.line_col(pos.min(doc.buf.len_chars()));
        let c16 = col16(&doc.buf.line_text(line), col);
        let diag = self
            .diags_of(doc)
            .iter()
            .find(|d| (d.line, d.col16) <= (line, c16) && (line, c16) <= (d.end_line, d.end_col16.max(d.col16 + 1)))
            .map(|d| (d.message.clone(), d.severity));
        if waited < Duration::from_millis(if diag.is_some() { 250 } else { 550 }) {
            self.ctx.request_repaint_after(Duration::from_millis(120));
            return;
        }
        if let Some(r) = self.code.rest.as_mut() {
            r.3 = true;
        }
        if let Some((msg, sev)) = diag {
            self.code.tip = Some((at, msg, sev));
            return;
        }
        // La cobertura: por qué no está cubierta del todo esta línea.
        if let Some(note) = self.coverage_note(line).filter(|n| n.contains('\n')) {
            self.code.tip = Some((at, note, 2));
            self.ctx.request_repaint();
            return;
        }
        if word_at(doc, pos).is_none() {
            return;
        }
        if let Some((key, path, line, c16)) = self.lsp_at(pos) {
            if let Some(l) = self.lsps.get_mut(&key) {
                let rid = l.hover(&path, line, c16);
                self.code.wait.insert(rid, Wait::Hover { doc: id, pos, at });
            }
        }
    }

    /// Tras escribir: la firma de la función cuyos argumentos se están poniendo.
    pub fn signature_tick(&mut self) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let (id, caret) = (doc.id, doc.caret);
        let line = doc.buf.line_of(caret.min(doc.buf.len_chars()));
        let before = caret.checked_sub(1).and_then(|p| doc.buf.char_at(p));
        match before {
            Some('(') | Some(',') => {
                if let Some((key, path, l, c16)) = self.lsp_at(caret) {
                    if let Some(s) = self.lsps.get_mut(&key) {
                        let rid = s.signature(&path, l, c16);
                        self.code.wait.insert(rid, Wait::Signature { doc: id, line });
                    }
                }
            }
            Some(')') | Some(';') | Some('}') => self.code.sig = None,
            _ => {}
        }
    }

    /// Dibuja la nota del ratón y la firma, por encima de todo.
    pub fn draw_code_tips(&mut self, ui: &mut Ui, full: Rect, lk: &Look) {
        let t = &lk.t;
        let font = mono(self.settings.font_size * 0.94);
        let boxed = |ui: &mut Ui, anchor: Pos2, above: bool, text: &str, edge: egui::Color32| {
            let text: String = text.lines().take(18).collect::<Vec<_>>().join("\n");
            let galley = ui.painter().layout(text, font.clone(), t.fg, 620.0f32.min(full.width() - 40.0));
            let size = galley.size() + vec2(20.0, 14.0);
            let mut min = if above { pos2(anchor.x, anchor.y - size.y - 4.0) } else { pos2(anchor.x, anchor.y + 6.0) };
            if min.y < full.top() + 4.0 {
                min.y = anchor.y + 26.0;
            }
            min.x = min.x.min(full.right() - size.x - 6.0).max(full.left() + 6.0);
            min.y = min.y.min(full.bottom() - size.y - 6.0);
            let r = Rect::from_min_size(min, size);
            let p = ui.painter();
            p.rect_filled(r.translate(vec2(0.0, 3.0)).expand(2.0), lk.radius + 2.0, alpha(egui::Color32::BLACK, if t.light { 0.10 } else { 0.25 }));
            p.rect_filled(r, lk.radius, t.raised);
            p.rect_stroke(r, lk.radius, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
            p.galley(r.min + vec2(10.0, 7.0), galley, t.fg);
        };
        if self.menu.is_some() || self.dialog.is_some() {
            return;
        }
        self.draw_peek(ui, full, lk);
        if let Some((at, text, sev)) = &self.code.tip {
            let edge = match sev {
                1 => t.red,
                2 => t.warn,
                _ => t.border,
            };
            boxed(ui, pos2(at.x, at.y + 14.0), false, text, edge);
        }
        if let (Some((label, doc, line)), Some(caret)) = (&self.code.sig, self.caret_screen) {
            let here = self.doc().is_some_and(|d| d.id == *doc && d.buf.line_of(d.caret.min(d.buf.len_chars())) == *line);
            if here && self.popup.is_none() {
                let lh = self.settings.font_size * 1.6;
                boxed(ui, pos2(caret.x, caret.y - lh), true, label, t.accent);
            } else if !here {
                self.code.sig = None;
            }
        }
    }
}

impl App {
    /// La ventanita con la definición, bajo el cursor. Esc, escribir o pulsar
    /// fuera la cierran; pulsar dentro lleva allí.
    fn draw_peek(&mut self, ui: &mut Ui, full: Rect, lk: &Look) {
        let Some(pk) = &self.code.peek else { return };
        let Some(caret) = self.caret_screen else {
            self.code.peek = None;
            return;
        };
        let t = &lk.t;
        let font = mono(self.settings.font_size * 0.92);
        let (cw, lh) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font) * 1.15));
        let head = (lk.size * 2.2).round();
        let digits = (pk.first + pk.lines.len()).to_string().len() as f32;
        let w = (full.width() * 0.62).clamp(360.0, 860.0);
        let h = head + lh * pk.lines.len() as f32 + 10.0;
        let mut min = pos2(caret.x - 40.0, caret.y + 4.0);
        if min.y + h > full.bottom() - 6.0 {
            min.y = (caret.y - lh * 1.3 - h).max(full.top() + 6.0);
        }
        min.x = min.x.min(full.right() - w - 6.0).max(full.left() + 6.0);
        let r = Rect::from_min_size(min, vec2(w, h));
        let p = ui.painter();
        p.rect_filled(r.translate(vec2(0.0, 4.0)).expand(2.0), lk.radius + 2.0, alpha(egui::Color32::BLACK, if t.light { 0.12 } else { 0.3 }));
        p.rect_filled(r, lk.radius, t.surface);
        p.rect_stroke(r, lk.radius, Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
        let hr = Rect::from_min_max(r.min, pos2(r.right(), r.top() + head));
        p.rect_filled(hr.shrink(1.5), lk.radius, t.raised);
        p.text(pos2(r.left() + 12.0, hr.center().y), egui::Align2::LEFT_CENTER, &pk.title, crate::widgets::ui_bold(lk.size * 0.95), t.fg);
        p.text(
            pos2(r.right() - 12.0, hr.center().y),
            egui::Align2::RIGHT_CENTER,
            crate::i18n::tr("clic: ir allí · Esc: cerrar"),
            crate::widgets::ui_font(lk.size * 0.85),
            t.muted,
        );
        let body = Rect::from_min_max(pos2(r.left(), hr.bottom() + 4.0), r.max);
        let bp = ui.painter_at(body.shrink2(vec2(2.0, 0.0)));
        for (i, text) in pk.lines.iter().enumerate() {
            let n = pk.first + i;
            let y = body.top() + i as f32 * lh;
            if n == pk.line {
                bp.rect_filled(Rect::from_min_size(pos2(body.left() + 2.0, y), vec2(body.width() - 4.0, lh)), 0.0, alpha(t.accent, 0.14));
            }
            bp.text(pos2(body.left() + 10.0 + digits * cw, y + lh * 0.5), egui::Align2::RIGHT_CENTER, (n + 1).to_string(), font.clone(), t.muted);
            let shown: String = text.replace('\t', "    ");
            bp.text(pos2(body.left() + 22.0 + digits * cw, y + lh * 0.5), egui::Align2::LEFT_CENTER, shown, font.clone(), if n == pk.line { t.fg } else { alpha(t.fg, 0.85) });
        }
        let resp = ui.interact(r, egui::Id::unique("peek-def"), egui::Sense::click());
        let (esc, typed, pressed, pos) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { pressed: true, key: egui::Key::Enter | egui::Key::Backspace, .. })),
                i.pointer.any_pressed(),
                i.pointer.interact_pos(),
            )
        });
        if resp.clicked() {
            let (path, line, col) = (pk.path.clone(), pk.line, pk.col);
            self.code.peek = None;
            self.actions.push(Action::OpenAt(path, line, col));
        } else if esc || typed || (pressed && pos.is_some_and(|p| !r.contains(p))) {
            self.code.peek = None;
        }
    }
}

/// Lo que cuesta un fichero en errores y avisos, para la línea de estado.
pub fn count(diags: &[Diag]) -> (usize, usize) {
    (diags.iter().filter(|d| d.severity == 1).count(), diags.iter().filter(|d| d.severity == 2).count())
}

/// Ejecutar con cargo test --locked medir_guardado -- --ignored --nocapture.
#[test]
#[ignore = "crea hasta 10 000 archivos y requiere rustfmt"]
fn medir_guardado() {
    use std::time::Duration;
    assert!(crate::fsutil::have("rustfmt"));
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    for n in [100, 1000, 10000] {
        let root = std::env::temp_dir().join(format!("cid-medidas-{}-{n}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for j in 0..n {
            let dir = root.join(format!("d{}", j / 100));
            if j % 100 == 0 {
                std::fs::create_dir(&dir).unwrap();
            }
            std::fs::write(dir.join(format!("f{j}.rs")), format!("fn original_{j}() {{}}\n")).unwrap();
        }
        let path = root.join("d0/f0.rs");
        let ctx = egui::Context::default();
        let start = Instant::now();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.trust = Some(true);
        app.settings.local_history = false;
        app.settings.trim_on_save = false;
        app.docs = vec![crate::doc::Doc::open(1, &path, &app.syn).unwrap()];
        app.active = 0;
        while app.code.index.is_none() {
            assert!(start.elapsed().as_secs() < 60);
            app.poll_index();
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("apertura {n} {:.2} ms", ms(start.elapsed()));
        for format in [false, true] {
            app.settings.format_on_save = format;
            for k in 0..3 {
                let name = format!("nuevo_{format}_{k}");
                let d = &mut app.docs[0];
                d.replace_range(0, d.buf.len_chars(), &format!("fn {name}(){{}}\n"));
                let start = Instant::now();
                app.run(Action::Save, &ctx);
                let mut pause = start.elapsed();
                let mut written = None;
                loop {
                    let tick = Instant::now();
                    app.format_tick();
                    app.poll_index();
                    pause = pause.max(tick.elapsed());
                    if !app.docs[0].dirty() && written.is_none() {
                        written = Some(start.elapsed());
                    }
                    if app.code.index.as_ref().is_some_and(|ix| !ix.find(&name).is_empty()) {
                        break;
                    }
                    assert!(start.elapsed().as_secs() < 60);
                    std::thread::sleep(Duration::from_millis(1));
                }
                println!("medida {n} {format} {k} {:.2} {:.2} {:.2} {}", ms(written.unwrap()), ms(start.elapsed()), ms(pause), app.code.index.as_ref().unwrap().scanned);
                let disk = std::fs::read_to_string(&path).unwrap();
                assert!(disk.contains(&name) && (!format || disk.contains("() {}")));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
