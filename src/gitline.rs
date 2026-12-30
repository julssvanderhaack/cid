//! Git dentro del editor: las marcas de lo cambiado desde el último commit
//! (con ver y revertir cada cambio), el autor de la línea del cursor y los
//! conflictos de una fusión (quedarse con lo mío, lo suyo o ambos).

use crate::app::App;
use crate::i18n::tr;
use crate::job::{self, Job};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HunkKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hunk {
    /// La primera línea (de ahora) del cambio; en un borrado, la de después.
    pub start: usize,
    /// Cuántas líneas de ahora ocupa (0 en un borrado).
    pub len: usize,
    /// La primera línea del cambio en el último commit.
    pub from: usize,
    /// Lo que había en el último commit.
    pub old: Vec<String>,
    pub kind: HunkKind,
}

/// Un conflicto: las líneas de `<<<<<<<`, `=======` y `>>>>>>>`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Conflict {
    pub start: usize,
    pub mid: usize,
    pub end: usize,
}

#[derive(Default)]
pub struct DocGit {
    /// El fichero tal como está en HEAD (None: fuera de git o nuevo).
    pub base: Option<Arc<str>>,
    pub asked: Option<Instant>,
    pub hunks: Vec<Hunk>,
    pub conflicts: Vec<Conflict>,
    /// De qué versión del texto son (y si se querían las marcas). Entre medias
    /// se corren con lo que se escribe.
    key: Option<(u64, bool)>,
    /// Lo último que se ha visto: la versión, sus líneas y desde cuándo.
    seen: Option<(u64, usize, Instant)>,
}

/// Lo que se espera sin escribir antes de volver a comparar.
const REST: Duration = Duration::from_millis(200);
/// Lo más que se compara: en otro hilo, y al pulsar una marca (que se espera).
const SLOW: Duration = Duration::from_millis(500);
const FAST: Duration = Duration::from_millis(60);

type Marks = (Vec<Hunk>, Vec<Conflict>);

fn marks(base: Option<&str>, text: &str, limit: Duration) -> Marks {
    let hunks = base.map(|b| hunks_within(b, text, limit)).unwrap_or_default();
    (hunks, if text.contains("<<<<<<<") { conflicts(text) } else { vec![] })
}

impl DocGit {
    /// Han entrado (o salido) `d` líneas con el cursor en `caret`: las marcas
    /// van detrás de su texto hasta que se vuelva a comparar.
    fn shift(&mut self, caret: usize, d: isize) {
        let at = if d > 0 { caret.saturating_sub(d as usize) } else { caret };
        let mv = |l: usize| if l > at { l.saturating_add_signed(d).max(at) } else { l };
        for h in &mut self.hunks {
            let end = mv(h.start + h.len);
            h.start = mv(h.start);
            h.len = if h.len == 0 { 0 } else { end.saturating_sub(h.start) };
        }
        // Una marca a la que no le quedan líneas no es un borrado.
        self.hunks.retain(|h| h.len > 0 || h.kind == HunkKind::Deleted);
        for c in &mut self.conflicts {
            *c = Conflict { start: mv(c.start), mid: mv(c.mid), end: mv(c.end) };
        }
    }

    /// Antes de tocar el texto por una marca: que sea la de ahora. Si al
    /// comparar ya no es la que se veía, no se toca nada.
    pub(crate) fn settle(&mut self, text: &crate::buffer::Buffer, on: bool) {
        let key = (text.version(), on);
        if self.key != Some(key) {
            (self.hunks, self.conflicts) = marks(self.base.as_deref().filter(|_| on), &text.text(), FAST);
            self.key = Some(key);
        }
    }
}

pub fn hunks(base: &str, now: &str) -> Vec<Hunk> {
    hunks_within(base, now, FAST)
}

fn hunks_within(base: &str, now: &str, limit: Duration) -> Vec<Hunk> {
    use similar::{DiffOp, TextDiff};
    let diff = TextDiff::configure().deadline(Instant::now() + limit).diff_lines(base, now);
    let old: Vec<&str> = base.lines().collect();
    let mut out = Vec::new();
    let mut from = 0;
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete { old_index, old_len, new_index } => out.push(Hunk {
                start: new_index,
                len: 0,
                old: old.iter().skip(old_index).take(old_len).map(|s| s.to_string()).collect(),
                from,
                kind: HunkKind::Deleted,
            }),
            DiffOp::Insert { new_index, new_len, .. } => out.push(Hunk { start: new_index, len: new_len, from, old: vec![], kind: HunkKind::Added }),
            DiffOp::Replace { old_index, old_len, new_index, new_len } => out.push(Hunk {
                start: new_index,
                len: new_len,
                old: old.iter().skip(old_index).take(old_len).map(|s| s.to_string()).collect(),
                from,
                kind: HunkKind::Modified,
            }),
        }
        from += op.old_range().len();
    }
    out
}

pub fn conflicts(text: &str) -> Vec<Conflict> {
    let mut out = Vec::new();
    let (mut start, mut mid) = (None, None);
    for (i, l) in text.lines().enumerate() {
        if l.starts_with("<<<<<<<") {
            start = Some(i);
            mid = None;
        } else if l.starts_with("=======") && start.is_some() {
            mid = Some(i);
        } else if l.starts_with(">>>>>>>") {
            if let (Some(s), Some(m)) = (start, mid) {
                out.push(Conflict { start: s, mid: m, end: i });
            }
            start = None;
            mid = None;
        }
    }
    out
}

/// El estado de las peticiones a git que van en otros hilos.
#[derive(Default)]
pub struct GitLine {
    /// Lo del último commit de cada documento (por su número).
    bases: Vec<Job<Option<String>, u64>>,
    /// Las marcas que se están calculando: (documento, versión y si se quieren).
    marking: Option<Job<Marks, (u64, (u64, bool))>>,
    /// El autor de una línea: (documento, línea, versión).
    blaming: Option<Job<Option<String>, (u64, usize, u64)>>,
    /// Para qué (documento, línea, versión) es `blame`, y su texto.
    pub blame_key: (u64, usize, u64),
    pub blame: Option<(usize, String)>,
    caret_at: Option<(u64, usize, Instant)>,
    /// El cambio que se está viendo: (documento, índice, dónde).
    pub view: Option<(u64, usize, egui::Pos2)>,
    /// De ese cambio: si queda algo por preparar y si algo ya lo está.
    pub can: (bool, bool),
}

fn ago(secs: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - secs).max(0);
    let (n, unit) = if d < 3600 {
        ((d / 60).max(1), "min")
    } else if d < 86400 {
        (d / 3600, "h")
    } else if d < 86400 * 60 {
        (d / 86400, "d")
    } else if d < 86400 * 730 {
        (d / (86400 * 30), "mes.")
    } else {
        (d / (86400 * 365), "años")
    };
    tr(&format!("hace {n} {unit}")).into_owned()
}

fn blame_line(root: &Path, path: &Path, line: usize, text: String) -> Option<String> {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let mut child = crate::sys::command("git")
        .args(["blame", "--porcelain", "--contents", "-", "-L"])
        .arg(format!("{},{}", line + 1, line + 1))
        .arg("--")
        .arg(rel)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let hash = s.split_whitespace().next()?;
    if hash.chars().all(|c| c == '0') {
        return Some(tr("Tú, aún sin confirmar").into_owned());
    }
    let field = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string());
    let author = field("author ")?;
    let when = field("author-time ").and_then(|t| t.parse::<i64>().ok()).map(ago).unwrap_or_default();
    let summary = field("summary ").unwrap_or_default();
    Some(format!("{author}, {when} · {summary}"))
}

impl App {
    /// Pone al día las marcas de git y el autor de la línea del documento activo.
    pub fn gitline_tick(&mut self, ctx: &egui::Context) {
        // Las versiones de HEAD que han llegado.
        for (id, base) in job::drain(&mut self.gitline.bases) {
            let Ok(base) = base else { continue };
            if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
                let base = base.map(|b| Arc::from(b.replace("\r\n", "\n")));
                if d.git.base != base {
                    d.git.base = base;
                    d.git.key = None;
                    // Lo que se esté calculando es con la de antes.
                    self.gitline.marking = None;
                }
            }
        }
        // En un documento grande, ni marcas ni autor: compararlo entero cuesta.
        if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.big()) {
            d.git = Default::default();
            self.gitline.blame = None;
            return;
        }
        let Some(repo) = self.git.repo.clone() else { return };
        let on = self.settings.git_gutter;
        // Fuera del repositorio no hay autor de la línea (ni el de otro fichero).
        if self.docs.get(self.active).is_none_or(|d| d.is_media() || d.temp || !d.path.as_ref().is_some_and(|p| p.starts_with(&repo))) {
            self.gitline.blame = None;
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let Some(path) = doc.path.clone().filter(|p| p.starts_with(&repo)) else { return };
        // Pedir la versión de HEAD (y otra vez cada 10 s, por si hubo un commit).
        if on && doc.git.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            doc.git.asked = Some(Instant::now());
            let rel: PathBuf = path.strip_prefix(&repo).unwrap_or(&path).to_path_buf();
            let root = repo.clone();
            self.gitline.bases.push(Job::keyed("git: versión de HEAD", doc.id, ctx, move |_| {
                let spec = format!("HEAD:{}", rel.to_string_lossy().replace('\\', "/"));
                crate::git::git(&root, &["show", &spec]).ok()
            }));
        }
        // Las marcas y los conflictos, cuando cambia el texto.
        let ver = doc.buf.version();
        let lines = doc.buf.len_lines();
        let key = (ver, on);
        let mine = (doc.id, key);
        if let Some(r) = job::take_for(&mut self.gitline.marking, &mine) {
            (doc.git.hunks, doc.git.conflicts) = r.unwrap_or_default();
            doc.git.key = Some(key);
        }
        match doc.git.seen {
            Some((v, ..)) if v == ver => {}
            before => {
                if let Some((_, n, _)) = before.filter(|b| b.1 != lines) {
                    let caret = doc.buf.line_of(doc.caret.min(doc.buf.len_chars()));
                    doc.git.shift(caret, lines as isize - n as isize);
                }
                doc.git.seen = Some((ver, lines, Instant::now()));
            }
        }
        if doc.git.key != Some(key) && lines < 100_000 && self.gitline.marking.as_ref().is_none_or(|j| j.key != mine) {
            // La primera vez, ya; al escribir, cuando se para un momento.
            let rested = doc.git.seen.map_or(REST, |s| s.2.elapsed());
            if doc.git.key.is_none() || rested >= REST {
                let (base, rope) = (doc.git.base.clone().filter(|_| on), doc.buf.rope().clone());
                self.gitline.marking = Some(Job::keyed("git: marcas", mine, ctx, move |_| marks(base.as_deref(), &rope.to_string(), SLOW)));
            } else {
                ctx.request_repaint_after(REST - rested);
            }
        }
        // El autor de la línea, cuando el cursor se queda quieto en ella.
        if !self.settings.inline_blame {
            self.gitline.blame = None;
            return;
        }
        let asked = self.gitline.blame_key;
        if let Some(Ok(Some(text))) = job::take_for(&mut self.gitline.blaming, &asked) {
            self.gitline.blame = Some((asked.1, text));
        }
        let line = doc.buf.line_of(doc.caret.min(doc.buf.len_chars()));
        let key = (doc.id, line, ver);
        if key == self.gitline.blame_key {
            return;
        }
        let still = match self.gitline.caret_at {
            Some((id, l, t)) if id == doc.id && l == line => t.elapsed() > Duration::from_millis(350),
            _ => {
                self.gitline.caret_at = Some((doc.id, line, Instant::now()));
                self.gitline.blame = None;
                false
            }
        };
        if !still {
            ctx.request_repaint_after(Duration::from_millis(400));
            return;
        }
        self.gitline.blame_key = key;
        let text = doc.buf.text();
        self.gitline.blaming = Some(Job::keyed("git: autor de la línea", key, ctx, move |_| blame_line(&repo, &path, line, text)));
    }

    /// Deja la parte de un conflicto que se elija: 0 la mía, 1 la suya, 2 ambas, 3 compararlas.
    pub fn resolve_conflict(&mut self, idx: usize, choice: u8) {
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let Some(c) = doc.git.conflicts.get(idx).copied() else { return };
        doc.git.settle(&doc.buf, self.settings.git_gutter);
        if doc.git.conflicts.get(idx) != Some(&c) {
            return;
        }
        let lines = |a: usize, b: usize| -> String { (a..b).map(|l| doc.buf.line_text(l).to_string() + "\n").collect() };
        let ours = lines(c.start + 1, c.mid);
        let theirs = lines(c.mid + 1, c.end);
        if choice == 4 {
            self.open_merge();
            return;
        }
        if choice == 3 {
            let (o, t) = (ours, theirs);
            self.open_diff(&tr("Lo mío"), &o, &tr("Lo suyo"), &t);
            return;
        }
        let keep = match choice {
            0 => ours,
            1 => theirs,
            _ => ours + &theirs,
        };
        let a = doc.buf.line_start(c.start);
        let n = doc.buf.len_lines();
        let b = if c.end + 1 < n { doc.buf.line_start(c.end + 1) } else { doc.buf.len_chars() };
        doc.replace_range(a, b, &keep);
        doc.git.key = None;
    }

    /// Vuelve a dejar un cambio como estaba en el último commit.
    pub fn revert_hunk(&mut self, idx: usize) {
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let Some(h) = doc.git.hunks.get(idx).cloned() else { return };
        doc.git.settle(&doc.buf, self.settings.git_gutter);
        if doc.git.hunks.get(idx) != Some(&h) {
            return;
        }
        let n = doc.buf.len_lines();
        let total = doc.buf.len_chars();
        let a = if h.start < n { doc.buf.line_start(h.start) } else { total };
        let b = if h.start + h.len < n { doc.buf.line_start(h.start + h.len) } else { total };
        let mut text: String = h.old.iter().map(|l| format!("{l}\n")).collect();
        // Al final del fichero sin salto de línea.
        if b == total && h.len > 0 && !doc.buf.text().ends_with('\n') {
            text.pop();
        }
        if a == total && !text.is_empty() && total > 0 && !doc.buf.text().ends_with('\n') {
            text = format!("\n{}", text.trim_end_matches('\n'));
        }
        doc.replace_range(a, b, &text);
        doc.git.key = None;
        self.gitline.view = None;
    }

    /// La ventanita con un cambio: lo de antes, lo de ahora y Revertir.
    pub fn hunk_view_ui(&mut self, ctx: &egui::Context) {
        let Some((doc_id, idx, at)) = self.gitline.view else { return };
        let Some(doc) = self.docs.get(self.active).filter(|d| d.id == doc_id) else {
            self.gitline.view = None;
            return;
        };
        let Some(h) = doc.git.hunks.get(idx).cloned() else {
            self.gitline.view = None;
            return;
        };
        let now: Vec<String> = (h.start..h.start + h.len).take(30).map(|l| doc.buf.line_text(l).to_string()).collect();
        let t = self.theme.clone();
        let font = egui::FontId::new(self.settings.font_size * 0.95, egui::FontFamily::Monospace);
        let mut revert = false;
        let mut stage = None;
        let (can_stage, can_unstage) = self.gitline.can;
        let mut close = false;
        let resp = egui::Area::new(egui::Id::unique("cid-hunk")).order(egui::Order::Foreground).fixed_pos(at + egui::vec2(8.0, 6.0)).show(ctx, |ui| {
            egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_max_width(640.0);
                let title = match h.kind {
                    HunkKind::Added => tr("Líneas nuevas"),
                    HunkKind::Modified => tr("Líneas cambiadas"),
                    HunkKind::Deleted => tr("Líneas borradas"),
                };
                ui.label(egui::RichText::new(title).color(t.fg).strong());
                ui.add_space(4.0);
                for l in h.old.iter().take(30) {
                    ui.label(egui::RichText::new(format!("- {l}")).font(font.clone()).color(t.red).background_color(crate::theme::alpha(t.red, 0.10)));
                }
                for l in &now {
                    ui.label(egui::RichText::new(format!("+ {l}")).font(font.clone()).color(t.green).background_color(crate::theme::alpha(t.green, 0.10)));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (can, what, label) in [(can_stage, true, "Preparar para el commit"), (can_unstage, false, "Quitar del commit")] {
                        if can && ui.button(egui::RichText::new(tr(label)).color(t.fg)).clicked() {
                            stage = Some(what);
                        }
                    }
                    if ui.button(egui::RichText::new(tr("Revertir este cambio")).color(t.fg)).clicked() {
                        revert = true;
                    }
                    if ui.button(egui::RichText::new(tr("Cerrar")).color(t.fg)).clicked() {
                        close = true;
                    }
                });
            });
        });
        if let Some(what) = stage {
            self.hunk_stage(idx, what);
            return;
        }
        if revert {
            self.revert_hunk(idx);
            return;
        }
        let (pressed, esc, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
        if close || esc || (pressed && pos.is_some_and(|p| !resp.response.rect.contains(p) && p != at)) {
            self.gitline.view = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_and_conflicts() {
        let h = hunks("a\nb\nc\nd\n", "a\nB\nc\nnueva\nd\n");
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].start, h[0].len, h[0].kind), (1, 1, HunkKind::Modified));
        assert_eq!(h[0].old, vec!["b"]);
        assert_eq!((h[1].start, h[1].len, h[1].kind), (3, 1, HunkKind::Added));
        let d = hunks("a\nb\nc\n", "a\nc\n");
        assert_eq!((d[0].start, d[0].len, d[0].kind), (1, 0, HunkKind::Deleted));
        let c = conflicts("x\n<<<<<<< HEAD\nmio\n=======\nsuyo\n>>>>>>> rama\ny\n");
        assert_eq!((c[0].start, c[0].mid, c[0].end), (1, 3, 5));
    }

    /// Mientras se escribe, las marcas siguen a su texto; al parar, se vuelve
    /// a comparar en otro hilo.
    #[test]
    fn las_marcas_siguen_al_texto_y_se_calculan_aparte() {
        let root = std::env::temp_dir().join(format!("cid-marcas-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a.txt");
        std::fs::write(&file, "a\nb\nC\nd\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.git_gutter = true;
        app.settings.inline_blame = false;
        app.git.repo = Some(root.clone());
        let mut d = crate::doc::Doc::open(1, &file, &app.syn).unwrap();
        d.git.base = Some("a\nb\nc\nd\n".into());
        d.git.asked = Some(Instant::now());
        app.docs = vec![d];
        app.active = 0;
        let settle = |app: &mut App| {
            let t = Instant::now();
            while app.docs[0].git.key != Some((app.docs[0].buf.version(), true)) {
                assert!(t.elapsed() < Duration::from_secs(10), "no llegan las marcas");
                app.gitline_tick(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let seen = |app: &App| app.docs[0].git.hunks.iter().map(|h| (h.start, h.len, h.kind)).collect::<Vec<_>>();
        settle(&mut app);
        assert_eq!(seen(&app), vec![(2, 1, HunkKind::Modified)]);

        // Una línea nueva arriba: la marca baja en el acto, sin comparar.
        app.docs[0].set_caret(1, false);
        app.docs[0].insert_text("\n");
        app.gitline_tick(&ctx);
        assert!(app.gitline.marking.is_none());
        assert_eq!(seen(&app), vec![(3, 1, HunkKind::Modified)]);

        // Aún no se ha comparado: la que se ve ya no es la misma, y no se toca.
        let before = app.docs[0].buf.text();
        app.revert_hunk(0);
        assert_eq!(app.docs[0].buf.text(), before);
        assert_eq!(seen(&app), vec![(1, 1, HunkKind::Added), (3, 1, HunkKind::Modified)]);
        app.revert_hunk(1);
        assert_eq!(app.docs[0].buf.text(), "a\n\nb\nc\nd\n");
        settle(&mut app);
        assert_eq!(seen(&app), vec![(1, 1, HunkKind::Added)]);

        // Y se quitan al apagarlas.
        app.settings.git_gutter = false;
        let t = Instant::now();
        while !app.docs[0].git.hunks.is_empty() {
            assert!(t.elapsed() < Duration::from_secs(10));
            app.gitline_tick(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// La versión de HEAD llega cuando ya se estaban calculando las marcas sin
    /// ella: ese resultado, vacío, no vale.
    #[test]
    fn la_version_de_head_llega_a_medias() {
        let root = std::env::temp_dir().join(format!("cid-marcas-head-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a.txt");
        std::fs::write(&file, "a\nB\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.git_gutter = true;
        app.settings.inline_blame = false;
        app.git.repo = Some(root.clone());
        let mut d = crate::doc::Doc::open(1, &file, &app.syn).unwrap();
        d.git.asked = Some(Instant::now());
        app.docs = vec![d];
        app.active = 0;
        app.gitline_tick(&ctx);
        assert!(app.gitline.marking.is_some());
        app.gitline.bases.push(Job::keyed("git: versión de HEAD", 1, &ctx, |_| Some("a\nb\n".into())));
        // Los dos han acabado antes de volver a mirar.
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        while app.docs[0].git.hunks.is_empty() {
            assert!(t.elapsed() < Duration::from_secs(5), "se han quedado sin marcas");
            app.gitline_tick(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&root);
    }
}
