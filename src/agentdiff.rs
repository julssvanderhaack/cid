//! Lo que el agente va cambiando, como en la extensión de VS Code: la cifra
//! de líneas añadidas y quitadas (+12 −3) en la barra de abajo, al lado de
//! su botón, y al pulsarla una pestaña con los ficheros cambiados a un lado
//! y, del elegido, el antes y el ahora en paralelo (el comparador de
//! `diff.rs`). Se compara cómo estaba cada fichero antes de su primer cambio
//! en la conversación (`AgentState::changes`) con lo que hay en el disco; la
//! cuenta se hace en otro hilo, y la pestaña se pone al día sola.

use crate::agent::Change;
use crate::app::{Action, App, Focus};
use crate::diff::DiffView;
use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::widgets::{elide, text_w, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use similar::{DiffOp, TextDiff};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Cada cuánto se mira si los ficheros han cambiado en el disco.
const EVERY: Duration = Duration::from_millis(500);

/// Un fichero cambiado: cómo estaba, cómo está y cuántas líneas van.
#[derive(Clone, Debug, PartialEq)]
pub struct FileDiff {
    pub path: PathBuf,
    /// `None`: no existía (lo ha creado el agente).
    pub before: Option<String>,
    /// `None`: ya no existe.
    pub now: Option<String>,
    pub added: usize,
    pub deleted: usize,
}

/// Cómo está cada fichero, para saber si hay que volver a contar: cuál, su
/// texto de antes (dónde está en memoria y lo que mide) y la fecha y el
/// tamaño del disco.
type Stamp = Vec<(PathBuf, Option<(usize, usize)>, Option<(SystemTime, u64)>)>;

/// La cuenta al día y la pestaña que la enseña.
#[derive(Default)]
pub struct Live {
    pub files: Arc<Vec<FileDiff>>,
    stamp: Stamp,
    rx: Option<Receiver<Vec<FileDiff>>>,
    last: Option<Instant>,
    doc: Option<u64>,
}

impl Live {
    /// (añadidas, quitadas) en total.
    pub fn totals(&self) -> (usize, usize) {
        totals(&self.files)
    }
}

fn totals(files: &[FileDiff]) -> (usize, usize) {
    files.iter().fold((0, 0), |t, f| (t.0 + f.added, t.1 + f.deleted))
}

/// El primer cambio de cada fichero: el que dice cómo estaba al empezar.
fn firsts(changes: &[Change]) -> Vec<&Change> {
    let mut out: Vec<&Change> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for c in changes {
        if seen.insert(&c.path) {
            out.push(c);
        }
    }
    out
}

fn stamp(changes: &[Change]) -> Stamp {
    firsts(changes)
        .into_iter()
        .map(|c| {
            let disk = std::fs::metadata(&c.path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
            (c.path.clone(), c.before.as_ref().map(|b| (b.as_ptr() as usize, b.len())), disk)
        })
        .collect()
}

/// Las líneas añadidas y quitadas, como las cuenta git (una cambiada es una
/// quitada y otra añadida).
fn count(before: &str, now: &str) -> (usize, usize) {
    let norm = |s: &str| s.strip_prefix('\u{feff}').unwrap_or(s).replace("\r\n", "\n").replace('\r', "\n");
    let (before, now) = (norm(before), norm(now));
    let diff = TextDiff::configure().timeout(Duration::from_millis(500)).diff_lines(&before[..], &now[..]);
    diff.ops().iter().filter(|op| !matches!(op, DiffOp::Equal { .. })).fold((0, 0), |t, op| (t.0 + op.new_range().len(), t.1 + op.old_range().len()))
}

/// Lee cómo están ahora los ficheros (`before`: cómo estaban) y cuenta. Los
/// que han vuelto a quedar como antes no salen.
fn collect(before: Vec<(PathBuf, Option<String>)>) -> Vec<FileDiff> {
    let mut out: Vec<FileDiff> = before
        .into_iter()
        .filter_map(|(path, before)| {
            let now = std::fs::read(&path).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
            if before == now {
                return None;
            }
            let (added, deleted) = count(before.as_deref().unwrap_or(""), now.as_deref().unwrap_or(""));
            Some(FileDiff { path, before, now, added, deleted })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn befores(changes: &[Change]) -> Vec<(PathBuf, Option<String>)> {
    firsts(changes).into_iter().map(|c| (c.path.clone(), c.before.clone())).collect()
}

/// La barra de la izquierda de la pestaña: los ficheros y el que se ve.
pub struct FileList {
    files: Arc<Vec<FileDiff>>,
    root: PathBuf,
    current: PathBuf,
    width: f32,
}

impl FileList {
    /// Dibuja la lista; devuelve lo que queda para la comparación y lo que
    /// se ha pedido.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) -> (Rect, Option<Action>) {
        let (t, s) = (&lk.t, lk.size);
        let mut action = None;
        let w = self.width.min(rect.width() * 0.5).max(60.0).round();
        let side = Rect::from_min_max(rect.min, pos2(rect.left() + w, rect.bottom()));
        let rest = Rect::from_min_max(pos2(side.right() + 1.0, rect.top()), rect.max);
        let base = ui.scope_id().with("agent-diff");
        let p = ui.painter_at(rect);
        p.rect_filled(side, 0.0, t.bg);
        // La cabecera: cuántos y el total.
        let head = Rect::from_min_size(side.min, vec2(w, (s * 2.9).round()));
        let right = counts(&p, pos2(head.right() - 12.0, head.center().y), totals(&self.files), s, lk);
        let n = self.files.len();
        let title = if n == 1 { tr("1 fichero cambiado").into_owned() } else { tr(&format!("{n} ficheros cambiados")).into_owned() };
        let title = elide(&p, &title, ui_bold(s * 0.95), (right - head.left() - 22.0).max(0.0));
        p.text(pos2(head.left() + 12.0, head.center().y), Align2::LEFT_CENTER, title, ui_bold(s * 0.95), t.fg);
        p.hline(side.x_range(), head.bottom(), egui::Stroke::new(1.0, t.border));
        // Los ficheros: el nombre, su carpeta y sus líneas.
        let body = Rect::from_min_max(pos2(side.left(), head.bottom() + 1.0), side.max);
        let row_h = (s * 3.0).round();
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("agent-diff-files").max_rect(body));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        egui::ScrollArea::vertical().id_salt("agent-diff-scroll").auto_shrink([false, false]).show_rows(&mut child, row_h, n, |ui, range| {
            for f in &self.files[range] {
                let (r, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                let resp = ui.interact(r, base.with(&f.path), Sense::click());
                let on = f.path == self.current;
                let p = ui.painter_at(r);
                if on || resp.hovered() {
                    p.rect_filled(r.shrink2(vec2(4.0, 1.0)), lk.radius.min(6.0), if on { alpha(t.accent, 0.2) } else { t.raised });
                }
                let name = f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dir = f.path.strip_prefix(&self.root).unwrap_or(&f.path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                // Nuevo en verde y borrado en rojo, como en git.
                let (color, state) = match (&f.before, &f.now) {
                    (None, _) => (t.green, "nuevo"),
                    (_, None) => (t.red, "borrado"),
                    _ => (t.fg, ""),
                };
                let two = !dir.is_empty() || !state.is_empty();
                let y = if two { r.top() + row_h * 0.33 } else { r.center().y };
                let left = counts(&p, pos2(r.right() - 12.0, r.center().y), (f.added, f.deleted), s * 0.9, lk);
                let room = (left - r.left() - 20.0).max(0.0);
                p.text(pos2(r.left() + 12.0, y), Align2::LEFT_CENTER, elide(&p, &name, ui_bold(s * 0.95), room), ui_bold(s * 0.95), color);
                if two {
                    let st = tr(state);
                    let sub = if state.is_empty() { dir } else if dir.is_empty() { st.into_owned() } else { format!("{st} · {dir}") };
                    p.text(pos2(r.left() + 12.0, r.top() + row_h * 0.71), Align2::LEFT_CENTER, elide(&p, &sub, ui_font(s * 0.82), room), ui_font(s * 0.82), t.muted);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.double_clicked() && f.now.is_some() {
                    action = Some(Action::OpenLink(f.path.to_string_lossy().into_owned()));
                } else if resp.clicked() && !on {
                    action = Some(Action::AgentShowChange(f.path.clone()));
                }
                resp.on_hover_text(format!("{}\n{}", f.path.display(), tr("Doble clic: abrir el fichero")));
            }
        });
        // El borde se arrastra para cambiar el ancho.
        let grip = Rect::from_min_max(pos2(side.right() - 3.0, rect.top()), pos2(side.right() + 4.0, rect.bottom()));
        let g = ui.interact(grip, base.with("grip"), Sense::drag());
        if g.hovered() || g.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if g.dragged() {
            self.width = (w + g.drag_delta().x).clamp(140.0, (rect.width() * 0.5).max(140.0));
        }
        ui.painter_at(rect).vline(side.right(), rect.y_range(), egui::Stroke::new(1.0, if g.hovered() || g.dragged() { t.accent } else { t.border }));
        (rest, action)
    }
}

/// «+12 −3» acabando en `at`; devuelve dónde empieza.
fn counts(p: &egui::Painter, at: egui::Pos2, (added, deleted): (usize, usize), s: f32, lk: &Look) -> f32 {
    let font = ui_bold(s * 0.92);
    let (a, d) = (format!("+{added}"), format!("−{deleted}"));
    let dx = at.x - text_w(p, &d, font.clone());
    let ax = dx - s * 0.5 - text_w(p, &a, font.clone());
    p.text(pos2(ax, at.y), Align2::LEFT_CENTER, a, font.clone(), lk.t.green);
    p.text(pos2(dx, at.y), Align2::LEFT_CENTER, d, font, lk.t.red);
    ax
}

impl App {
    /// En cada vuelta: si lo cambiado por el agente ya no es lo contado, se
    /// vuelve a contar (en otro hilo) y se pone al día la pestaña.
    pub fn agent_diff_tick(&mut self, ctx: &egui::Context) {
        let live = &mut self.agent.live;
        if let Some(rx) = &live.rx {
            match rx.try_recv() {
                Ok(files) => {
                    live.rx = None;
                    self.agent_diff_arrived(files);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => live.rx = None,
            }
        }
        let a = &mut self.agent;
        if a.changes.is_empty() && a.live.stamp.is_empty() {
            return;
        }
        let wait = a.live.last.map(|t| EVERY.saturating_sub(t.elapsed())).unwrap_or_default();
        if !wait.is_zero() {
            if a.running {
                ctx.request_repaint_after(wait);
            }
            return;
        }
        a.live.last = Some(Instant::now());
        let now = stamp(&a.changes);
        if now == a.live.stamp {
            return;
        }
        a.live.stamp = now;
        let before = befores(&a.changes);
        let (tx, rx) = channel();
        a.live.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(collect(before));
            ctx.request_repaint();
        });
    }

    fn agent_diff_arrived(&mut self, files: Vec<FileDiff>) {
        let files = Arc::new(files);
        self.agent.live.files = files.clone();
        let Some(id) = self.agent.live.doc else { return };
        let Some(dv) = self.docs.iter_mut().find(|d| d.id == id).and_then(|d| d.diff.as_mut()) else {
            // Se cerró la pestaña.
            self.agent.live.doc = None;
            return;
        };
        let Some(list) = dv.files.as_mut() else { return };
        let of = |v: &[FileDiff], p: &Path| v.iter().find(|f| f.path == p).cloned();
        let cur = list.current.clone();
        let same = of(&list.files, &cur) == of(&files, &cur);
        list.files = files;
        // Solo si ha cambiado el que se ve se vuelve a comparar.
        if !same {
            self.agent_diff_load(id, cur);
        }
    }

    /// Pone en la pestaña el fichero `path` (si ya no está entre los
    /// cambiados, el primero).
    fn agent_diff_load(&mut self, id: u64, path: PathBuf) {
        let files = self.agent.live.files.clone();
        let f = files.iter().find(|f| f.path == path).or_else(|| files.first());
        let path = f.map(|f| f.path.clone()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (before, now) = f.map(|f| (f.before.as_deref().unwrap_or(""), f.now.as_deref().unwrap_or(""))).unwrap_or_default();
        let side = |gone: bool, when: &str| if name.is_empty() { String::new() } else { format!("{name} ({})", tr(if gone { "no existe" } else { when })) };
        let left = side(f.is_some_and(|f| f.before.is_none()), "antes");
        let right = side(f.is_some_and(|f| f.now.is_none()), "ahora");
        let mut view = DiffView::new(&left, before, &right, now);
        let first = before.lines().next().or_else(|| now.lines().next()).unwrap_or("");
        view.colorize(&self.syn, self.syn.detect(&name, first), before, now);
        let root = self.root.clone();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
        let old = d.diff.take();
        let width = old.as_ref().and_then(|o| o.files.as_ref()).map_or(250.0, |l| l.width);
        let same = old.as_ref().and_then(|o| o.files.as_ref()).is_some_and(|l| l.current == path);
        view.like(old.as_deref(), same, true);
        view.files = Some(Box::new(FileList { files: files.clone(), root, current: path, width }));
        d.diff = Some(Box::new(view));
    }

    /// Abre (o trae delante) la pestaña de los cambios del agente, en el
    /// fichero `path` o en el que estuviera.
    pub fn agent_diff_open(&mut self, path: Option<PathBuf>) {
        // Al día ya, sin esperar al otro hilo.
        let live = &mut self.agent.live;
        live.rx = None;
        live.stamp = stamp(&self.agent.changes);
        let files = collect(befores(&self.agent.changes));
        self.agent_diff_arrived(files);
        let open = self.agent.live.doc.and_then(|id| self.docs.iter().position(|d| d.id == id && d.diff.is_some()));
        if self.agent.live.files.is_empty() && open.is_none() {
            self.say(tr(&format!("{} no ha cambiado ningún fichero en esta conversación", self.agent.name())).into_owned(), false);
            return;
        }
        let id = match open {
            Some(i) => {
                // Si ya se ve al lado, en la vista partida, se queda ahí.
                if self.split.view != Some(crate::split::Split::Doc(self.docs[i].id)) {
                    self.active = i;
                }
                self.docs[i].id
            }
            None => {
                self.new_doc();
                self.untitled -= 1;
                let name = tr(&format!("Cambios de {}", self.agent.name())).into_owned();
                let Some(d) = self.docs.last_mut() else { return };
                d.name = name;
                d.temp = true;
                self.agent.live.doc = Some(d.id);
                d.id
            }
        };
        self.focus = Focus::Editor;
        if let Some(path) = path.or_else(|| open.is_none().then(PathBuf::new)) {
            self.agent_diff_load(id, path);
        }
    }

    /// En la barra de abajo, acabando en `right`: las líneas que lleva el
    /// agente. Devuelve dónde empieza (o `right`, si no ha cambiado nada).
    pub(crate) fn agent_diff_status(&mut self, ui: &mut Ui, right: f32, bar: Rect, lk: &Look) -> f32 {
        let files = &self.agent.live.files;
        if files.is_empty() {
            return right;
        }
        let (t, s) = (&lk.t, lk.size);
        let total = self.agent.live.totals();
        let p = ui.painter_at(bar);
        let font = ui_bold(s * 0.92);
        let w = text_w(&p, &format!("+{}", total.0), font.clone()) + text_w(&p, &format!("−{}", total.1), font) + s * 0.5 + 16.0;
        let r = Rect::from_min_max(pos2(right - w, bar.top() + 3.0), pos2(right, bar.bottom() - 2.0));
        let resp = ui.interact(r, Id::unique("status-agent-diff"), Sense::click());
        p.rect_filled(r, lk.radius.min(r.height() * 0.5), if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
        counts(&p, pos2(r.right() - 8.0, r.center().y), total, s, lk);
        if resp.clicked() {
            self.actions.push(Action::AgentSessionDiff);
        }
        let n = files.len();
        let what = if n == 1 { tr("1 fichero cambiado") } else { tr(&format!("{n} ficheros cambiados")).into_owned().into() };
        resp.on_hover_text(format!("{}: {what}\n{}", self.agent.name(), tr("Clic: ver los cambios, fichero a fichero")));
        r.left() - 8.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuenta_como_git() {
        assert_eq!(count("a\nb\nc\n", "a\nB\nc\nd\n"), (2, 1));
        assert_eq!(count("a\r\nb\r\n", "a\nb\n"), (0, 0), "los finales de línea no cuentan");
        assert_eq!(count("", "x\ny\n"), (2, 0));
    }

    #[test]
    fn desde_el_primer_cambio() {
        let dir = std::env::temp_dir().join(format!("cid-agentdiff-{}", crate::agent::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = |n: &str| dir.join(n);
        std::fs::write(f("a.txt"), "uno\ndos\ntres\n").unwrap();
        std::fs::write(f("igual.txt"), "como antes\n").unwrap();
        std::fs::write(f("nuevo.txt"), "").unwrap();
        let c = |n: &str, before: Option<&str>| Change { turn: 0, path: f(n), before: before.map(str::to_string) };
        let changes = [c("nuevo.txt", None), c("a.txt", Some("uno\n")), c("a.txt", Some("uno\ndos\n")), c("igual.txt", Some("como antes\n")), c("borrado.txt", Some("x\ny\n"))];
        let got: Vec<(String, usize, usize)> = collect(befores(&changes)).iter().map(|d| (d.path.file_name().unwrap().to_string_lossy().into_owned(), d.added, d.deleted)).collect();
        // El primero de «a.txt» manda, el que está igual no sale y el nuevo, aunque vacío, sí.
        assert_eq!(got, vec![("a.txt".into(), 2, 0), ("borrado.txt".into(), 0, 2), ("nuevo.txt".into(), 0, 0)]);
        let was = stamp(&changes);
        assert_eq!(was, stamp(&changes));
        std::fs::write(f("a.txt"), "otra cosa más larga\n").unwrap();
        assert_ne!(was, stamp(&changes));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
