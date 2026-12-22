//! Lo que el agente ha cambiado, marcado en el editor: cada bloque se
//! conserva o se deshace, uno a uno o todos, como en VS Code. El agente ya lo
//! ha escrito en el disco; «Conservar» solo quita la marca y «Deshacer»
//! vuelve a poner lo de antes. Lo que cambies tú encima cuenta como tuyo.

use crate::app::{Action, App};
use crate::doc::Doc;
use crate::i18n::tr;
use egui::{FontId, RichText};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Un bloque: dónde está en el editor y en los textos de antes y de después.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub start: usize,
    pub len: usize,
    pub old: Vec<String>,
    base: (usize, usize),
    after: (usize, usize),
}

/// Un fichero cambiado: cómo estaba y cómo lo ha dejado el agente.
#[derive(Debug)]
struct Mark {
    base: String,
    after: String,
}

#[derive(Default)]
pub struct Marks {
    files: BTreeMap<PathBuf, Mark>,
    /// Hasta qué cambio de la conversación se ha mirado.
    pub seen: usize,
    /// Los bloques del documento activo: (documento, versión, vez), sus bloques.
    cache: (u64, u64, u64, Vec<Block>),
    /// Cuántas veces han cambiado las marcas.
    n: u64,
    /// Se ve lo que había antes del bloque de ahora.
    show_old: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkAct {
    Keep,
    Undo,
    KeepAll,
    UndoAll,
    Next(bool),
    NextFile,
}

fn norm(s: &str) -> String {
    s.strip_prefix('\u{feff}').unwrap_or(s).replace("\r\n", "\n")
}

fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

type Span = (usize, usize);

/// Lo que cambia de `a` a `b`: (de, hasta) en cada uno, por líneas.
fn ranges(a: &str, b: &str) -> Vec<(Span, Span)> {
    let diff = similar::TextDiff::configure().deadline(std::time::Instant::now() + std::time::Duration::from_millis(80)).diff_lines(a, b);
    diff.ops()
        .iter()
        .filter(|o| o.tag() != similar::DiffTag::Equal)
        .map(|o| {
            let (x, y) = (o.old_range(), o.new_range());
            ((x.start, x.end), (y.start, y.end))
        })
        .collect()
}

fn splice(text: &str, at: Span, with: &[&str]) -> String {
    let l = lines(text);
    l[..at.0].iter().chain(with).chain(&l[at.1..]).copied().collect()
}

impl Mark {
    /// Los bloques que siguen como los dejó el agente en `now`.
    fn blocks(&self, now: &str) -> Vec<Block> {
        let base = lines(&self.base);
        let mine = if now == self.after { vec![] } else { ranges(&self.after, now) };
        ranges(&self.base, &self.after)
            .into_iter()
            .filter_map(|(o, n)| {
                let mut start = n.0 as isize;
                for (u, v) in &mine {
                    if u.1 <= n.0 && !(u.0 == u.1 && u.0 == n.0 && n.0 == n.1) {
                        start += (v.1 - v.0) as isize - (u.1 - u.0) as isize;
                    } else if u.0 < n.1 || (n.0 == n.1 && u.0 <= n.0) {
                        // Se ha escrito encima: ya es del usuario.
                        return None;
                    }
                }
                Some(Block { start: start.max(0) as usize, len: n.1 - n.0, old: base[o.0..o.1].iter().map(|s| s.to_string()).collect(), base: o, after: n })
            })
            .collect()
    }

    fn keep(&mut self, b: &Block) {
        self.base = splice(&self.base, b.base, &lines(&self.after)[b.after.0..b.after.1]);
    }

    fn undo(&mut self, b: &Block) {
        self.after = splice(&self.after, b.after, &lines(&self.base)[b.base.0..b.base.1]);
    }
}

impl Marks {
    pub fn clear(&mut self) {
        self.files.clear();
        self.n += 1;
    }

    /// Los bloques del documento (los del último fotograma en que se miraron).
    pub fn blocks_of(&self, d: &Doc) -> &[Block] {
        if (self.cache.0, self.cache.1) == (d.id, d.buf.version()) { &self.cache.3 } else { &[] }
    }

    /// El agente ha cambiado un fichero: `before` es como estaba justo antes
    /// y `now` como está ya (puede llevar cambios suyos posteriores).
    fn add(&mut self, path: &Path, before: String, now: String) {
        self.n += 1;
        let keep = self.files.get(path).filter(|m| m.after == before || m.after == now).map(|m| m.base.clone());
        // Si entre medias lo ha cambiado el usuario, se empieza de nuevo
        // desde ahí: lo suyo no se marca como del agente.
        let base = keep.unwrap_or(before);
        if base == now {
            self.files.remove(path);
        } else {
            self.files.insert(path.to_path_buf(), Mark { base, after: now });
        }
    }
}

impl App {
    /// Cada fotograma: apunta lo nuevo que ha cambiado el agente y pone al
    /// día los bloques del documento activo.
    pub fn marks_tick(&mut self) {
        let total = self.agent.changes.len();
        if total < self.marks.seen || !self.settings.agent_hunks {
            // Se ha deshecho algo o es otra conversación.
            self.marks.clear();
            self.marks.seen = total;
        }
        let new: Vec<(PathBuf, String)> = self.agent.changes[self.marks.seen..].iter().map(|c| (c.path.clone(), norm(c.before.as_deref().unwrap_or("")))).collect();
        self.marks.seen = total;
        for (path, before) in new {
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 2_000_000);
            match std::fs::read_to_string(&path).ok().filter(|_| small && before.len() < 2_000_000) {
                Some(now) => self.marks.add(&path, before, norm(&now)),
                None => drop(self.marks.files.remove(&path)),
            }
        }
        let Some(d) = self.docs.get(self.active) else { return };
        let key = (d.id, d.buf.version(), self.marks.n);
        if (self.marks.cache.0, self.marks.cache.1, self.marks.cache.2) == key {
            return;
        }
        let mark = d.path.as_ref().filter(|_| !d.is_media()).and_then(|p| self.marks.files.get(p));
        let list = match mark {
            Some(m) => {
                let now = d.buf.text();
                // Aún no se ha vuelto a leer del disco: se enseñará al leerlo.
                if now == m.base { vec![] } else { m.blocks(&now) }
            }
            None => vec![],
        };
        self.marks.cache = (key.0, key.1, key.2, list);
    }

    fn mark_now(&self) -> usize {
        let Some(d) = self.doc() else { return 0 };
        let line = d.buf.line_of(d.caret.min(d.buf.len_chars()));
        self.marks.blocks_of(d).iter().rposition(|b| b.start <= line).unwrap_or(0)
    }

    pub fn mark_act(&mut self, act: MarkAct) {
        let i = self.active;
        let cur = self.mark_now();
        let Some(d) = self.docs.get(i) else { return };
        let blocks = self.marks.blocks_of(d).to_vec();
        let path = d.path.clone().unwrap_or_default();
        match act {
            MarkAct::NextFile => {
                let files: Vec<&PathBuf> = self.marks.files.keys().collect();
                let next = files.iter().find(|p| ***p > path).or(files.first()).filter(|p| ***p != path).map(|p| p.to_path_buf());
                if let Some(p) = next {
                    let m = &self.marks.files[&p];
                    let line = ranges(&m.base, &m.after).first().map_or(0, |r| r.1 .0);
                    self.actions.push(Action::OpenAt(p, line, 0));
                }
            }
            MarkAct::Next(down) => {
                if blocks.is_empty() {
                    return self.mark_act(MarkAct::NextFile);
                }
                let k = if down { (cur + 1) % blocks.len() } else { (cur + blocks.len() - 1) % blocks.len() };
                let line = blocks[k].start;
                self.actions.push(Action::OpenAt(path, line, 0));
            }
            MarkAct::Keep | MarkAct::KeepAll => {
                self.marks.n += 1;
                if act == MarkAct::KeepAll {
                    self.marks.files.remove(&path);
                } else if let (Some(m), Some(b)) = (self.marks.files.get_mut(&path), blocks.get(cur)) {
                    m.keep(b);
                    if m.base == m.after {
                        self.marks.files.remove(&path);
                    }
                }
            }
            MarkAct::Undo | MarkAct::UndoAll => {
                let list: Vec<Block> = if act == MarkAct::UndoAll { blocks } else { blocks.get(cur).cloned().into_iter().collect() };
                if list.is_empty() {
                    return;
                }
                let clean = !d.buf.dirty();
                let d = &mut self.docs[i];
                d.buf.break_group();
                d.buf.hold = true;
                // De abajo arriba: así no se mueve lo que falta.
                for b in list.iter().rev() {
                    let n = d.buf.len_lines();
                    let at = |l: usize| if l < n { d.buf.line_start(l) } else { d.buf.len_chars() };
                    let (x, y) = (at(b.start), at(b.start + b.len));
                    d.replace_range(x, y, &b.old.concat());
                    if let Some(m) = self.marks.files.get_mut(&path) {
                        m.undo(b);
                    }
                }
                d.buf.hold = false;
                d.buf.break_group();
                self.marks.n += 1;
                if self.marks.files.get(&path).is_some_and(|m| m.base == m.after) {
                    self.marks.files.remove(&path);
                }
                // Si no había nada sin guardar, se guarda ya: el agente lee el disco.
                if clean {
                    self.save_doc_pub(i);
                }
                let rel = path.strip_prefix(&self.root).unwrap_or(&path).to_string_lossy().into_owned();
                let note = format!("El usuario ha deshecho {} de tus cambios en {rel}: vuelve a leerlo antes de tocarlo y no los repitas.", if act == MarkAct::UndoAll { "todos los que quedaban".to_string() } else { "uno".to_string() });
                let old = self.agent.note_next.take().filter(|o| *o != note);
                self.agent.note_next = Some(old.map(|o| format!("{o}\n{note}")).unwrap_or(note));
            }
        }
    }

    /// La barra de abajo del editor, con los bloques de este fichero.
    pub fn marks_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = self.docs.get(self.active) else { return };
        let n = self.marks.blocks_of(d).len();
        let Some(ed) = self.ai_rows.ed.filter(|_| n > 0 && self.ai_rows.doc == d.id && self.menu.is_none() && self.dialog.is_none()) else { return };
        let cur = self.mark_now().min(n - 1);
        let b = self.marks.blocks_of(d)[cur].clone();
        let files = self.marks.files.len();
        let t = self.theme.clone();
        let s = self.settings.ui_font_size * 0.95;
        let code = self.settings.font_size * 0.9;
        let mut act = None;
        let mut old = self.marks.show_old;
        crate::aiedit::card(ctx, "marks", None, ed, &t, 760.0, |ui| {
            use crate::{aiedit::{cbtn, ibtn}, widgets::Icon};
            if old && !b.old.is_empty() {
                egui::ScrollArea::both().max_height(ed.height() * 0.35).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for l in b.old.iter().take(200) {
                        let l = l.trim_end_matches('\n').replace('\t', "    ");
                        ui.add(egui::Label::new(RichText::new(format!("- {l}")).font(FontId::monospace(code)).color(t.red)).wrap_mode(egui::TextWrapMode::Extend));
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{} {} {} {n}", tr("Cambio del agente"), cur + 1, tr("de"))).font(FontId::proportional(s)).color(t.muted));
                if n > 1 {
                    if ibtn(ui, Icon::Up, &t, s) {
                        act = Some(MarkAct::Next(false));
                    }
                    if ibtn(ui, Icon::Down, &t, s) {
                        act = Some(MarkAct::Next(true));
                    }
                } else if ibtn(ui, Icon::Down, &t, s) {
                    act = Some(MarkAct::Next(true));
                }
                if !b.old.is_empty() && cbtn(ui, if old { "Ocultar lo de antes" } else { "Ver lo de antes" }, &t, s, false, true) {
                    old = !old;
                }
                if cbtn(ui, "Conservar", &t, s, true, true) {
                    act = Some(MarkAct::Keep);
                }
                if cbtn(ui, "Deshacer", &t, s, false, true) {
                    act = Some(MarkAct::Undo);
                }
                if n > 1 {
                    if cbtn(ui, "Conservar todo", &t, s, false, true) {
                        act = Some(MarkAct::KeepAll);
                    }
                    if cbtn(ui, "Deshacer todo", &t, s, false, true) {
                        act = Some(MarkAct::UndoAll);
                    }
                }
                if files > 1 && cbtn(ui, "Otro fichero", &t, s, false, true) {
                    act = Some(MarkAct::NextFile);
                }
            });
        });
        self.marks.show_old = old;
        if let Some(a) = act {
            self.mark_act(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\n";
    const AFTER: &str = "a\nB\nc\nd\nnueva\ne\n";

    #[test]
    fn bloques_y_lo_que_cambia_el_usuario() {
        let m = Mark { base: BASE.into(), after: AFTER.into() };
        let b = m.blocks(AFTER);
        assert_eq!(b.iter().map(|b| (b.start, b.len, b.old.concat())).collect::<Vec<_>>(), vec![(1, 1, "b\n".into()), (4, 1, String::new())]);
        // Dos líneas suyas arriba: los bloques bajan con ellas.
        assert_eq!(m.blocks("x\ny\na\nB\nc\nd\nnueva\ne\n").iter().map(|b| b.start).collect::<Vec<_>>(), vec![3, 6]);
        // Escribe encima del primero: ya solo queda el otro.
        assert_eq!(m.blocks("a\nBB\nc\nd\nnueva\ne\n").iter().map(|b| b.start).collect::<Vec<_>>(), vec![4]);
        // Un borrado del agente.
        let d = Mark { base: "a\nb\nc\n".into(), after: "a\nc\n".into() };
        assert_eq!(d.blocks("a\nc\n").iter().map(|b| (b.start, b.len)).collect::<Vec<_>>(), vec![(1, 0)]);
        assert!(d.blocks("a\nmio\nc\n").is_empty());
    }

    #[test]
    fn conservar_y_deshacer() {
        let mut m = Mark { base: BASE.into(), after: AFTER.into() };
        let b = m.blocks(AFTER);
        m.keep(&b[0]);
        assert_eq!(m.base, "a\nB\nc\nd\ne\n");
        let b = m.blocks(AFTER);
        assert_eq!(b.len(), 1);
        m.undo(&b[0]);
        assert_eq!(m.after, m.base);
    }

    #[test]
    fn no_marca_lo_del_usuario() {
        let p = Path::new("/x");
        let mut m = Marks::default();
        m.add(p, "a\n".into(), "a\nb\n".into());
        // Sigue el agente: desde el principio.
        m.add(p, "a\nb\n".into(), "a\nb\nc\n".into());
        assert_eq!(m.files[p].base, "a\n");
        // Dos cambios seguidos leídos a la vez: el disco ya tiene el último.
        m.add(p, "a\nb\n".into(), "a\nb\nc\n".into());
        assert_eq!(m.files[p].base, "a\n");
        // Entre medias lo cambia el usuario.
        m.add(p, "mio\na\nb\nc\n".into(), "mio\na\nb\nc\nd\n".into());
        assert_eq!(m.files[p].base, "mio\na\nb\nc\n");
        // Lo deja como estaba: sin marcas.
        m.add(p, "mio\na\nb\nc\nd\n".into(), "mio\na\nb\nc\n".into());
        assert!(m.files.is_empty());
    }

    #[test]
    fn en_un_fichero_de_verdad() {
        let dir = std::env::temp_dir().join(format!("cid-marks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, AFTER).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.local_history = false;
        app.open_path(&f);
        app.agent.changes.push(crate::agent::Change { turn: 0, path: f.clone(), before: Some(BASE.into()) });
        app.marks_tick();
        let d = &mut app.docs[app.active];
        let at = d.buf.line_start(4);
        d.set_caret(at, false);
        assert_eq!(app.mark_now(), 1);
        app.mark_act(MarkAct::Undo);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "a\nB\nc\nd\ne\n");
        assert!(app.agent.note_next.is_some());
        app.marks_tick();
        assert_eq!(app.marks.blocks_of(&app.docs[app.active]).len(), 1);
        app.mark_act(MarkAct::KeepAll);
        app.marks_tick();
        assert!(app.marks.files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Con el fichero abierto y sin tocar, el agente lo cambia en el disco: las
    /// marcas salen al releerlo (antes su versión volvía a ser la misma).
    #[test]
    fn salen_al_releer() {
        let dir = std::env::temp_dir().join(format!("cid-marks-r-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, BASE).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.open_path(&f);
        std::fs::write(&f, AFTER).unwrap();
        app.agent.changes.push(crate::agent::Change { turn: 0, path: f.clone(), before: Some(BASE.into()) });
        app.marks_tick();
        assert!(app.marks.blocks_of(&app.docs[app.active]).is_empty());
        let (id, v) = (app.docs[app.active].id, app.docs[app.active].buf.version());
        app.reload_doc(id);
        assert!(app.docs[app.active].buf.version() > v && !app.docs[app.active].buf.dirty());
        app.marks_tick();
        assert_eq!(app.marks.blocks_of(&app.docs[app.active]).len(), Mark { base: BASE.into(), after: AFTER.into() }.blocks(AFTER).len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
