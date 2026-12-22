//! Git, desde el panel de la barra lateral: qué ha cambiado, preparar y
//! descartar, commit (y enmendar), traer / bajar / subir, ramas, fusionar,
//! rebase, stash, y el historial con los ficheros de cada commit: sus cambios
//! en el comparador y el fichero tal como estaba entonces. Todo lo hace el
//! `git` del sistema, en otro hilo.

use crate::app::{Action, App, SideTab};
use crate::dialogs::{Dialog, Menu, MenuItem, PromptKind};
use crate::i18n::tr;
use crate::theme::mix;
use crate::widgets::{button, checkbox, draw_icon, elide, field, icon_button, mono, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Key, Rect, Sense, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct GFile {
    pub path: String,
    pub orig: Option<String>,
    pub x: char, // en el índice (preparado)
    pub y: char, // en la carpeta
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    pub date: String,
    pub refs: String,
}

#[derive(Default)]
struct Snapshot {
    repo: Option<PathBuf>,
    branch: String,
    upstream: bool,
    ahead: usize,
    behind: usize,
    files: Vec<GFile>,
    log: Vec<Commit>,
    stashes: usize,
    doing: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAsk {
    NewBranch(Option<String>),
    NewTag(Option<String>),
    Command,
}

#[derive(Clone, Debug)]
pub enum GitOp {
    Refresh,
    Stage(String),
    Unstage(String),
    StageAll,
    UnstageAll,
    AskDiscard(String, bool),
    Discard(String, bool),
    AskDiscardAll,
    DiscardAll,
    Commit,
    Fetch,
    Pull,
    Push,
    Stash,
    StashPop,
    BranchMenu(&'static str),
    Switch(String),
    Merge(String),
    Rebase(String),
    DeleteBranch(String),
    Ask(GitAsk),
    Checkout(String),
    Revert(String),
    CherryPick(String),
    AskReset(String),
    Reset(String, &'static str),
    UndoCommit,
    Continue,
    Abort,
    Init,
    Run(Vec<String>),
    DiffFile(String, bool),
    CommitFile(String, String, Option<String>),
    FileAt(String, String),
    ShowCommit(String),
    FileHistory(Option<String>),
    Blame,
    CompareHead,
    Ignore(String),
    More,
    OpenFile(String),
}

pub struct GitState {
    pub repo: Option<PathBuf>,
    pub branch: String,
    upstream: bool,
    ahead: usize,
    behind: usize,
    files: Vec<GFile>,
    log: Vec<Commit>,
    stashes: usize,
    doing: &'static str,
    history: bool,
    pub msg: String,
    amend: bool,
    rx: Option<Receiver<Snapshot>>,
    op: Option<(String, Receiver<Result<String, String>>)>,
    /// Lo que se va a enseñar en una pestaña (log, show, blame…), en marcha.
    views: Vec<Receiver<(String, Result<String, String>)>>,
    refreshed: Option<Instant>,
    loaded: bool,
    scroll: [f32; 2],
    /// El commit desplegado en el historial y sus ficheros.
    open: Option<(String, Vec<(char, String, Option<String>)>)>,
    /// El historial es solo el de este fichero.
    log_file: Option<String>,
}

impl Default for GitState {
    fn default() -> Self {
        Self {
            repo: None,
            branch: String::new(),
            upstream: false,
            ahead: 0,
            behind: 0,
            files: vec![],
            log: vec![],
            stashes: 0,
            doing: "",
            history: false,
            msg: String::new(),
            amend: false,
            rx: None,
            op: None,
            views: vec![],
            refreshed: None,
            loaded: false,
            scroll: [0.0; 2],
            open: None,
            log_file: None,
        }
    }
}

pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with(dir, args, std::time::Duration::from_secs(120))
}

/// Sin tiempo máximo: las órdenes que lanza uno (push, pull, clone…), que por
/// una red lenta pueden tardar lo que tarden.
fn git_long(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with(dir, args, std::time::Duration::from_secs(60 * 60 * 24))
}

fn git_with(dir: &Path, args: &[&str], timeout: std::time::Duration) -> Result<String, String> {
    let mut c = crate::sys::command("git");
    c
        // Los nombres con tildes, tal cual (no «a\303\261o.txt»); y sin el
        // programa que el repositorio diga en `core.fsmonitor`: git se llama
        // solo, cada pocos segundos, en cualquier carpeta que se abra.
        .args(["-c", "core.quotePath=false", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .stdin(std::process::Stdio::null());
    // Nunca para siempre (una carpeta de red que no contesta, un repositorio
    // roto): pasados 2 minutos se para.
    let (out, late) = crate::sys::output_limited(&mut c, timeout, 512 << 20).map_err(|e| format!("git: {e}"))?;
    if late {
        return Err(tr("parada: tardaba más de 2 minutos").into_owned());
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { stdout.trim().to_string() } else { err })
    }
}

/// `git` con tope: como mucho 60 s y 32 MB de salida (lo que se abre en una
/// pestaña: más no se puede leer y llenaría la memoria).
fn git_limited(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = crate::sys::command("git");
    c.args(["-c", "core.quotePath=false", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .stdin(std::process::Stdio::null());
    let (out, timed_out) = crate::sys::output_limited(&mut c, std::time::Duration::from_secs(60), 32 << 20).map_err(|e| format!("git: {e}"))?;
    let mut stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if timed_out {
        stdout.push_str(&format!("\n[{}]\n", tr("parada: tardaba más de un minuto")));
        return Ok(stdout);
    }
    if out.stdout.len() >= 32 << 20 {
        stdout.push_str(&format!("\n[{}]\n", tr("cortado: la salida era demasiado larga")));
    }
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { stdout.trim().to_string() } else { err })
    }
}

fn unquote(p: &str) -> String {
    p.strip_prefix('"').and_then(|s| s.strip_suffix('"')).map(|s| s.replace("\\\"", "\"").replace("\\\\", "\\")).unwrap_or_else(|| p.to_string())
}

fn snapshot(root: &Path, log_file: Option<&str>) -> Snapshot {
    let mut s = Snapshot::default();
    let Ok(top) = git(root, &["rev-parse", "--show-toplevel"]) else { return s };
    let repo = PathBuf::from(top.trim());
    if let Ok(status) = git(&repo, &["status", "--porcelain=v2", "--branch"]) {
        for l in status.lines() {
            if let Some(h) = l.strip_prefix("# branch.head ") {
                s.branch = h.to_string();
            } else if l.starts_with("# branch.upstream ") {
                s.upstream = true;
            } else if let Some(ab) = l.strip_prefix("# branch.ab ") {
                let mut it = ab.split(' ');
                s.ahead = it.next().and_then(|a| a.trim_start_matches('+').parse().ok()).unwrap_or(0);
                s.behind = it.next().and_then(|a| a.trim_start_matches('-').parse().ok()).unwrap_or(0);
            } else if let Some(p) = l.strip_prefix("? ") {
                s.files.push(GFile { path: unquote(p), orig: None, x: '?', y: '?' });
            } else if l.starts_with("1 ") || l.starts_with("2 ") || l.starts_with("u ") {
                let kind = l.as_bytes()[0];
                let n = match kind {
                    b'1' => 9,
                    b'2' => 10,
                    _ => 11,
                };
                let parts: Vec<&str> = l.splitn(n, ' ').collect();
                if parts.len() < n {
                    continue;
                }
                let xy: Vec<char> = parts[1].chars().collect();
                let (mut x, mut y) = (xy[0], xy[1]);
                let rest = parts[n - 1];
                let (path, orig) = match rest.split_once('\t') {
                    Some((p, o)) => (unquote(p), Some(unquote(o))),
                    None => (unquote(rest), None),
                };
                if kind == b'u' {
                    (x, y) = ('.', 'U');
                }
                s.files.push(GFile { path, orig, x, y });
            }
        }
    }
    let mut args = vec!["log", "-n", "400", "--pretty=format:%H%x1f%h%x1f%s%x1f%an%x1f%ar%x1f%D"];
    if let Some(f) = log_file {
        args.extend(["--follow", "--", f]);
    }
    if let Ok(log) = git(&repo, &args) {
        for l in log.lines() {
            let p: Vec<&str> = l.split('\x1f').collect();
            if p.len() == 6 {
                s.log.push(Commit { hash: p[0].into(), short: p[1].into(), subject: p[2].into(), author: p[3].into(), date: p[4].into(), refs: p[5].into() });
            }
        }
    }
    s.stashes = git(&repo, &["stash", "list"]).map(|o| o.lines().count()).unwrap_or(0);
    let gd = git(&repo, &["rev-parse", "--absolute-git-dir"]).map(|d| PathBuf::from(d.trim())).unwrap_or_else(|_| repo.join(".git"));
    s.doing = if gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists() {
        "rebase"
    } else if gd.join("MERGE_HEAD").exists() {
        "merge"
    } else if gd.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick"
    } else if gd.join("REVERT_HEAD").exists() {
        "revert"
    } else {
        ""
    };
    s.repo = Some(repo);
    s
}

fn status_color(c: char, lk: &Look) -> Color32 {
    let t = &lk.t;
    match c {
        'M' | 'T' => t.warn,
        'A' | '?' => t.green,
        'D' | 'U' => t.red,
        'R' | 'C' => t.blue,
        _ => t.muted,
    }
}

enum Row {
    Head(bool, usize),
    File(usize, bool),
}

impl App {
    pub fn git_refresh(&mut self) {
        if self.git.rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.git.rx = Some(rx);
        self.git.refreshed = Some(Instant::now());
        let root = self.root.clone();
        let file = self.git.log_file.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(snapshot(&root, file.as_deref()));
            ctx.request_repaint();
        });
    }

    /// Cada cuadro: recoge lo que traen los hilos y refresca de vez en cuando.
    pub fn git_tick(&mut self) {
        if let Some(rx) = &self.git.rx {
            if let Ok(s) = rx.try_recv() {
                let g = &mut self.git;
                g.rx = None;
                g.loaded = true;
                if g.repo != s.repo {
                    g.open = None;
                }
                g.repo = s.repo;
                g.branch = s.branch;
                g.upstream = s.upstream;
                g.ahead = s.ahead;
                g.behind = s.behind;
                g.files = s.files;
                g.log = s.log;
                g.stashes = s.stashes;
                g.doing = s.doing;
            }
        }
        // Las vistas que ya han llegado, a su pestaña.
        let mut ready = Vec::new();
        self.git.views.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                ready.push(r);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (name, res) in ready {
            match res {
                Ok(out) if out.trim().is_empty() => self.say(format!("{name}: {}", tr("sin salida")), false),
                Ok(out) => self.open_scratch(&name, &out),
                Err(e) if e.lines().count() > 1 => self.dialog = Some(Dialog::confirm(format!("{name}\n\n{e}"), vec![])),
                Err(e) => self.say(e, true),
            }
        }
        if !self.git.views.is_empty() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut done = None;
        if let Some((label, rx)) = &self.git.op {
            if let Ok(res) = rx.try_recv() {
                done = Some((label.clone(), res));
            }
        }
        if let Some((label, res)) = done {
            self.git.op = None;
            match res {
                Ok(out) => {
                    if label == "commit" {
                        self.git.msg.clear();
                        self.git.amend = false;
                    }
                    let line = out.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
                    let line: String = line.chars().take(120).collect();
                    self.say(if line.is_empty() { format!("git {label}: {}", tr("hecho")) } else { format!("git {label}: {line}") }, false);
                }
                Err(e) => {
                    if e.lines().count() > 1 || e.chars().count() > 90 {
                        let text: String = e.lines().take(18).collect::<Vec<_>>().join("\n");
                        self.dialog = Some(Dialog::confirm(format!("git {label}\n\n{text}"), vec![]));
                    } else {
                        self.say(format!("git {label}: {e}"), true);
                    }
                }
            }
            self.git.open = None;
            self.git.rx = None;
            self.git_refresh();
            self.reload_changed();
            self.explorer.refresh();
        }
        let shown = self.settings.sidebar && self.side == SideTab::Git;
        let every = if shown { 3.0 } else { 20.0 };
        if self.git.refreshed.is_none_or(|at| at.elapsed().as_secs_f32() > every) {
            self.git_refresh();
        }
        if shown || self.git.op.is_some() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(if self.git.op.is_some() { 150 } else { 3100 }));
        }
    }

    /// Los ficheros abiertos sin cambios que han cambiado en el disco se vuelven a leer.
    pub fn reload_changed(&mut self) {
        let syn = &self.syn;
        for doc in &mut self.docs {
            let Some(p) = doc.path.clone() else { continue };
            if doc.is_media() || doc.temp || doc.buf.dirty() {
                continue;
            }
            let Ok(m) = std::fs::metadata(&p).and_then(|m| m.modified()) else { continue };
            if Some(m) == doc.mtime {
                continue;
            }
            if let Ok(mut fresh) = crate::doc::Doc::open(doc.id, &p, syn) {
                fresh.buf.follow(&doc.buf);
                fresh.preview = doc.preview.take();
                fresh.top = doc.top;
                let pos = doc.caret.min(fresh.buf.len_chars());
                fresh.caret = pos;
                fresh.anchor = pos;
                *doc = fresh;
            }
        }
    }

    /// Lanza una o varias órdenes de git, una tras otra, en otro hilo.
    fn git_run(&mut self, label: &str, cmds: Vec<Vec<String>>) {
        let Some(repo) = self.git.repo.clone().or_else(|| (label == "init").then(|| self.root.clone())) else { return };
        if self.git.op.is_some() {
            self.say("Git está ocupado con otra orden", true);
            return;
        }
        let (tx, rx) = channel();
        self.git.op = Some((label.to_string(), rx));
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut last = Ok(String::new());
            for c in cmds {
                let args: Vec<&str> = c.iter().map(String::as_str).collect();
                last = git_long(&repo, &args);
                if last.is_err() {
                    break;
                }
            }
            let _ = tx.send(last);
            ctx.request_repaint();
        });
    }

    /// Una orden de git que solo consulta, en segundo plano: lo que saca se
    /// abre en la pestaña `name` cuando llega (con un `git log` o un `blame`
    /// en un repositorio enorme, la ventana se quedaba congelada esperando).
    fn git_view(&mut self, name: String, args: Vec<String>) {
        let Some(repo) = self.git.repo.clone() else { return };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = tx.send((name, git_limited(&repo, &a)));
            ctx.request_repaint();
        });
        self.git.views.push(rx);
    }

    pub(crate) fn git_show(&self, spec: &str) -> String {
        self.git.repo.as_ref().and_then(|r| git(r, &["show", spec]).ok()).unwrap_or_default()
    }

    /// La ruta del fichero activo dentro del repositorio.
    pub(crate) fn git_rel(&self) -> Option<String> {
        let repo = self.git.repo.as_ref()?;
        let p = self.doc()?.path.as_ref()?;
        p.strip_prefix(repo).ok().map(|r| r.to_string_lossy().into_owned())
    }

    /// Una pestaña de solo lectura con un texto (una versión antigua, un parche...).
    pub fn open_scratch(&mut self, name: &str, text: &str) {
        self.new_doc();
        self.untitled -= 1;
        let syn = &self.syn;
        if let Some(d) = self.docs.last_mut() {
            *d = crate::doc::Doc::scratch(d.id, name, text, syn);
        }
    }

    fn branch_menu(&mut self, what: &'static str) {
        let Some(repo) = self.git.repo.clone() else { return };
        let all = what == "switch";
        let args: &[&str] = if all { &["branch", "-a", "--format=%(refname:short)"] } else { &["branch", "--format=%(refname:short)"] };
        let list = git(&repo, args).unwrap_or_default();
        let cur = self.git.branch.clone();
        let items: Vec<(String, Action)> = list
            .lines()
            .map(str::trim)
            .filter(|b| !b.is_empty() && *b != cur && !b.ends_with("/HEAD") && !b.starts_with('('))
            .map(|b| {
                let op = match what {
                    "switch" => GitOp::Switch(b.to_string()),
                    "merge" => GitOp::Merge(b.to_string()),
                    "rebase" => GitOp::Rebase(b.to_string()),
                    _ => GitOp::DeleteBranch(b.to_string()),
                };
                (b.to_string(), Action::Git(op))
            })
            .collect();
        if items.is_empty() {
            self.say("No hay otras ramas", true);
            return;
        }
        let title = match what {
            "switch" => "Cambiar a la rama",
            "merge" => "Fusionar en la rama actual",
            "rebase" => "Rebase de la rama actual sobre",
            _ => "Borrar la rama",
        };
        self.dialog = Some(Dialog::picker(title, items));
    }

    pub fn git_ask_done(&mut self, ask: GitAsk, value: String) {
        match ask {
            GitAsk::NewBranch(at) => {
                let mut c = vec!["switch".to_string(), "-c".into(), value];
                c.extend(at);
                self.git_run("switch", vec![c]);
            }
            GitAsk::NewTag(at) => {
                let mut c = vec!["tag".to_string(), value];
                c.extend(at);
                self.git_run("tag", vec![c]);
            }
            GitAsk::Command => {
                let args: Vec<String> = value.split_whitespace().skip_while(|w| *w == "git").map(String::from).collect();
                if !args.is_empty() {
                    self.git_op(GitOp::Run(args));
                }
            }
        }
    }

    pub fn git_op(&mut self, op: GitOp) {
        let sv = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        match op {
            GitOp::Refresh => {
                self.git.rx = None;
                self.git_refresh();
            }
            GitOp::Stage(p) => self.git_run("add", vec![sv(&["add", "-A", "--", &p])]),
            GitOp::Unstage(p) => self.git_run("reset", vec![sv(&["reset", "-q", "HEAD", "--", &p])]),
            GitOp::StageAll => self.git_run("add", vec![sv(&["add", "-A"])]),
            GitOp::UnstageAll => self.git_run("reset", vec![sv(&["reset", "-q"])]),
            GitOp::AskDiscard(p, untracked) => {
                let text = if untracked { format!("¿Borrar «{p}»? No está en git: no se podrá recuperar.") } else { format!("¿Descartar los cambios de «{p}»? No se podrán recuperar.") };
                let label = if untracked { "Borrar" } else { "Descartar" };
                self.dialog = Some(Dialog::confirm(text, vec![(label.into(), Action::Git(GitOp::Discard(p, untracked)), true)]));
            }
            GitOp::Discard(p, untracked) => {
                if untracked {
                    self.git_run("clean", vec![sv(&["clean", "-fd", "--", &p])]);
                } else {
                    self.git_run("restore", vec![sv(&["restore", "--staged", "--worktree", "--source=HEAD", "--", &p])]);
                }
            }
            GitOp::AskDiscardAll => {
                self.dialog = Some(Dialog::confirm(
                    "¿Descartar todos los cambios y volver al último commit? No se podrán recuperar.".to_string(),
                    vec![("Descartar todo".into(), Action::Git(GitOp::DiscardAll), true)],
                ));
            }
            GitOp::DiscardAll => self.git_run("reset", vec![sv(&["reset", "--hard"])]),
            GitOp::Commit => {
                let msg = self.git.msg.trim().to_string();
                let staged = self.git.files.iter().any(|f| f.x != '.' && f.x != '?');
                if msg.is_empty() && !self.git.amend {
                    self.say("Escribe el mensaje del commit", true);
                    return;
                }
                let mut cmds = Vec::new();
                // Sin nada preparado, el commit lleva todos los cambios.
                if !staged && !self.git.amend {
                    if self.git.files.is_empty() {
                        self.say("No hay cambios que guardar en un commit", true);
                        return;
                    }
                    cmds.push(sv(&["add", "-A"]));
                }
                let mut c = sv(&["commit"]);
                if self.git.amend {
                    c.push("--amend".into());
                }
                if msg.is_empty() {
                    c.push("--no-edit".into());
                } else {
                    c.extend(["-m".to_string(), msg]);
                }
                cmds.push(c);
                self.git_run("commit", cmds);
            }
            GitOp::Fetch => self.git_run("fetch", vec![sv(&["fetch", "--all", "--prune"])]),
            GitOp::Pull => self.git_run("pull", vec![sv(&["pull"])]),
            GitOp::Push => {
                let c = if self.git.upstream { sv(&["push"]) } else { sv(&["push", "-u", "origin", "HEAD"]) };
                self.git_run("push", vec![c]);
            }
            GitOp::Stash => self.git_run("stash", vec![sv(&["stash", "push", "-u"])]),
            GitOp::StashPop => self.git_run("stash pop", vec![sv(&["stash", "pop"])]),
            GitOp::BranchMenu(what) => self.branch_menu(what),
            GitOp::Switch(b) => {
                // Una rama remota (origin/x) se sigue con una local del mismo nombre.
                let c = match b.split_once('/') {
                    Some((remote, name)) if git(self.git.repo.as_deref().unwrap_or(Path::new(".")), &["remote"]).is_ok_and(|r| r.lines().any(|l| l == remote)) => {
                        sv(&["switch", name])
                    }
                    _ => sv(&["switch", &b]),
                };
                self.git_run("switch", vec![c]);
            }
            GitOp::Merge(b) => self.git_run("merge", vec![sv(&["merge", "--no-edit", &b])]),
            GitOp::Rebase(b) => self.git_run("rebase", vec![sv(&["rebase", &b])]),
            GitOp::DeleteBranch(b) => self.git_run("branch", vec![sv(&["branch", "-d", &b])]),
            GitOp::Ask(ask) => {
                let title = match &ask {
                    GitAsk::NewBranch(_) => "Nombre de la rama nueva",
                    GitAsk::NewTag(_) => "Nombre de la etiqueta",
                    GitAsk::Command => "Orden de git (p. ej. remote -v)",
                };
                self.dialog = Some(Dialog::prompt(title, String::new(), PromptKind::Git(ask)));
            }
            GitOp::Checkout(h) => self.git_run("checkout", vec![sv(&["checkout", &h])]),
            GitOp::Revert(h) => self.git_run("revert", vec![sv(&["revert", "--no-edit", &h])]),
            GitOp::CherryPick(h) => self.git_run("cherry-pick", vec![sv(&["cherry-pick", &h])]),
            GitOp::AskReset(h) => {
                let short: String = h.chars().take(7).collect();
                self.dialog = Some(Dialog::confirm(
                    format!("Llevar la rama «{}» al commit {short}.\n\nConservando: los commits posteriores se deshacen y sus cambios quedan en la carpeta.\nDescartando: se pierden esos cambios y los que haya sin guardar en un commit.", self.git.branch),
                    vec![
                        ("Conservando los cambios".into(), Action::Git(GitOp::Reset(h.clone(), "--mixed")), true),
                        ("Descartando todo".into(), Action::Git(GitOp::Reset(h, "--hard")), false),
                    ],
                ));
            }
            GitOp::Reset(h, mode) => self.git_run("reset", vec![sv(&["reset", mode, &h])]),
            GitOp::UndoCommit => self.git_run("reset", vec![sv(&["reset", "--soft", "HEAD~1"])]),
            GitOp::Continue => {
                let d = self.git.doing;
                if !d.is_empty() {
                    self.git_run(d, vec![sv(&[d, "--continue"])]);
                }
            }
            GitOp::Abort => {
                let d = self.git.doing;
                if !d.is_empty() {
                    self.git_run(d, vec![sv(&[d, "--abort"])]);
                }
            }
            GitOp::Init => self.git_run("init", vec![sv(&["init"])]),
            GitOp::Run(args) => {
                // Lo que solo consulta se enseña en una pestaña.
                let reads = ["log", "show", "diff", "status", "blame", "remote", "branch", "tag", "stash", "reflog", "shortlog", "describe", "config", "ls-files", "help", "version"];
                let quiet = args.first().is_some_and(|a| reads.contains(&a.as_str()));
                if quiet {
                    let name = if matches!(args[0].as_str(), "diff" | "show") { format!("git {}.diff", args[0]) } else { format!("git {}", args.join(" ")) };
                    self.git_view(name, args);
                } else {
                    let label = args.first().cloned().unwrap_or_default();
                    self.git_run(&label, vec![args]);
                }
            }
            GitOp::DiffFile(p, staged) => {
                let Some(repo) = self.git.repo.clone() else { return };
                let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                if staged {
                    let (old, new) = (self.git_show(&format!("HEAD:{p}")), self.git_show(&format!(":{p}")));
                    self.open_diff(&format!("{name} (HEAD)"), &old, &format!("{name} ({})", tr("preparado")), &new);
                } else {
                    let full = repo.join(&p);
                    let tracked = self.git.files.iter().any(|f| f.path == p && f.x != '?');
                    if !tracked || full.is_dir() {
                        self.open_path(&full);
                        return;
                    }
                    let old = self.git_show(&format!(":{p}"));
                    let new = self.docs.iter().find(|d| d.path.as_deref() == Some(full.as_path())).map(|d| d.buf.text()).unwrap_or_else(|| std::fs::read(&full).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
                    self.open_diff(&format!("{name} ({})", tr("antes")), &old, &name, &new);
                }
            }
            GitOp::CommitFile(h, p, orig) => {
                let short: String = h.chars().take(7).collect();
                let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                let old = self.git_show(&format!("{h}^:{}", orig.as_deref().unwrap_or(&p)));
                let new = self.git_show(&format!("{h}:{p}"));
                self.open_diff(&format!("{name} ({})", tr("antes")), &old, &format!("{name} @ {short}"), &new);
            }
            GitOp::FileAt(h, p) => {
                let short: String = h.trim_end_matches('^').chars().take(7).collect();
                let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                let Some(repo) = self.git.repo.clone() else { return };
                match git(&repo, &["show", &format!("{h}:{p}")]) {
                    Ok(text) => {
                        let (stem, ext) = match name.rsplit_once('.') {
                            Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                            _ => (name.clone(), String::new()),
                        };
                        let mark = if h.ends_with('^') { format!("{} {short}", tr("antes de")) } else { short };
                        self.open_scratch(&format!("{stem} @ {mark}{ext}"), &text);
                    }
                    Err(_) => self.say("El fichero no existía en ese commit", true),
                }
            }
            GitOp::ShowCommit(h) => {
                let short: String = h.chars().take(7).collect();
                self.git_view(format!("{short}.diff"), vec!["show".into(), "--stat".into(), "--patch".into(), h]);
            }
            GitOp::FileHistory(p) => {
                let p = match p {
                    Some(p) if p.is_empty() => None,
                    Some(p) => Some(p),
                    None => match self.git_rel() {
                        Some(r) => Some(r),
                        None => {
                            self.say("Este fichero no está en un repositorio git", true);
                            return;
                        }
                    },
                };
                self.git.log_file = p;
                self.git.history = true;
                self.git.open = None;
                self.git.scroll[1] = 0.0;
                self.settings.sidebar = true;
                self.side = SideTab::Git;
                self.git_op(GitOp::Refresh);
            }
            GitOp::Blame => {
                let (Some(repo), Some(rel)) = (self.git.repo.clone(), self.git_rel()) else {
                    self.say("Este fichero no está en un repositorio git", true);
                    return;
                };
                let _ = repo;
                let name = format!("{} (blame)", rel.rsplit('/').next().unwrap_or(&rel));
                self.git_view(name, vec!["blame".into(), "--date=short".into(), "--".into(), rel]);
            }
            GitOp::CompareHead => {
                let (Some(rel), Some(doc)) = (self.git_rel(), self.doc()) else {
                    self.say("Este fichero no está en un repositorio git", true);
                    return;
                };
                let (name, text) = (doc.name.clone(), doc.buf.text());
                let old = self.git_show(&format!("HEAD:{rel}"));
                self.open_diff(&format!("{name} (HEAD)"), &old, &name, &text);
            }
            GitOp::Ignore(p) => {
                let Some(repo) = self.git.repo.clone() else { return };
                let file = repo.join(".gitignore");
                // Se añade al final, sin reescribir lo que hay: si no se
                // pudiera leer (otra codificación), no se pierde.
                let old = std::fs::read(&file).unwrap_or_default();
                let mut line = String::new();
                if !old.is_empty() && !old.ends_with(b"\n") {
                    line.push('\n');
                }
                line.push_str(&format!("/{p}\n"));
                let res = std::fs::OpenOptions::new().append(true).create(true).open(&file).and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
                match res {
                    Ok(()) => self.git_op(GitOp::Refresh),
                    Err(e) => self.say(e.to_string(), true),
                }
            }
            GitOp::OpenFile(p) => {
                if let Some(repo) = self.git.repo.clone() {
                    self.open_path(&repo.join(p));
                }
            }
            GitOp::More => {}
        }
    }

    pub fn more_menu(&self, at: egui::Pos2) -> Menu {
        let g = |label: &str, op: GitOp| MenuItem::new(label, "", Action::Git(op));
        let mut items = vec![
            g("Cambiar de rama…", GitOp::BranchMenu("switch")),
            g("Rama nueva…", GitOp::Ask(GitAsk::NewBranch(None))),
            g("Fusionar una rama…", GitOp::BranchMenu("merge")),
            g("Rebase sobre una rama…", GitOp::BranchMenu("rebase")),
            g("Borrar una rama…", GitOp::BranchMenu("delete")),
            g("Etiqueta nueva…", GitOp::Ask(GitAsk::NewTag(None))),
            g("Guardar los cambios aparte (stash)", GitOp::Stash).sep().enabled(!self.git.files.is_empty()),
            g(&format!("{} ({})", tr("Recuperar lo guardado aparte"), self.git.stashes), GitOp::StashPop).enabled(self.git.stashes > 0),
            g("Deshacer el último commit", GitOp::UndoCommit).sep().enabled(!self.git.log.is_empty()),
            g("Descartar todos los cambios…", GitOp::AskDiscardAll).enabled(!self.git.files.is_empty()),
        ];
        if !self.git.doing.is_empty() {
            items.push(g(&format!("{} {}", tr("Continuar el"), self.git.doing), GitOp::Continue).sep());
            items.push(g(&format!("{} {}", tr("Abortar el"), self.git.doing), GitOp::Abort));
        }
        items.push(g("Historial de este fichero", GitOp::FileHistory(None)).sep());
        items.push(g("Comparar este fichero con el último commit", GitOp::CompareHead));
        items.push(g("Quién cambió cada línea (blame)", GitOp::Blame));
        items.push(g("Orden de git…", GitOp::Ask(GitAsk::Command)).sep());
        items.push(g("Actualizar", GitOp::Refresh));
        Menu::new(at, items)
    }

    // ---- el panel ----

    pub fn git_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let x = rect.left() + 14.0;
        let w = rect.width() - 28.0;
        let modal = self.menu.is_some() || self.dialog.is_some();
        let what = if self.git.repo.is_none() {
            String::new()
        } else if self.git.doing.is_empty() {
            self.git.branch.clone()
        } else {
            format!("{} · {}", self.git.branch, self.git.doing)
        };
        let mut y = self.panel_header(ui, rect, lk, "Git", &what);
        let bh = (s * 2.2).round();
        if self.git.repo.is_none() {
            let msg = if self.git.loaded { "Esta carpeta no es un repositorio de git" } else { "Mirando…" };
            ui.painter().text(pos2(x + 2.0, y + s), Align2::LEFT_CENTER, tr(msg), ui_font(s), t.muted);
            if self.git.loaded {
                let label = "Crear un repositorio (git init)";
                let bw = (text_w(ui.painter(), &tr(label), ui_font(s)) + 26.0).min(w);
                if button(ui, Rect::from_min_size(pos2(x, y + s * 2.4), vec2(bw, bh)), Id::unique("git-init"), label, lk, true, false).clicked() {
                    self.actions.push(Action::Git(GitOp::Init));
                }
            }
            return;
        }

        // Traer, bajar, subir y lo demás.
        let busy = self.git.op.is_some();
        let pull = if self.git.behind > 0 { format!("{} ({})", tr("Bajar"), self.git.behind) } else { tr("Bajar").into_owned() };
        let push = if self.git.ahead > 0 { format!("{} ({})", tr("Subir"), self.git.ahead) } else { tr("Subir").into_owned() };
        let mut bx = x;
        for (k, (label, op, tip)) in [
            (tr("Traer").into_owned(), GitOp::Fetch, "Traer lo nuevo del remoto, sin tocar tu rama (fetch)"),
            (pull, GitOp::Pull, "Traer y fusionar en tu rama (pull)"),
            (push, GitOp::Push, "Enviar tus commits al remoto (push)"),
            (tr("Más").into_owned(), GitOp::More, "Ramas, stash, deshacer, historial del fichero…"),
        ]
        .into_iter()
        .enumerate()
        {
            let bw = text_w(ui.painter(), &label, ui_font(s)) + 20.0;
            if bx + bw > rect.right() - 8.0 {
                bx = x;
                y += bh + 4.0;
            }
            let r = Rect::from_min_size(pos2(bx, y), vec2(bw, bh));
            let resp = button(ui, r, Id::unique(("git-top", k)), &label, lk, !busy || k == 3, false);
            if resp.clicked() {
                if k == 3 {
                    self.menu = Some(self.more_menu(r.left_bottom() + vec2(0.0, 4.0)));
                } else {
                    self.actions.push(Action::Git(op));
                }
            }
            resp.on_hover_text(tr(tip));
            bx += bw + 4.0;
        }
        y += bh + 8.0;

        // Cambios / Historial.
        let n_changes = self.git.files.len();
        let half = ((w - 4.0) * 0.5).floor();
        for (k, (label, hist)) in [(format!("{} ({n_changes})", tr("Cambios")), false), (tr("Historial").into_owned(), true)].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(x + k as f32 * (half + 4.0), y), vec2(half, bh));
            if button(ui, r, Id::unique(("git-tab", k)), &label, lk, true, self.git.history == hist).clicked() {
                self.git.history = hist;
            }
        }
        y += bh + 10.0;
        if busy {
            let label = self.git.op.as_ref().map(|(l, _)| format!("git {l}…")).unwrap_or_default();
            ui.painter().text(pos2(rect.right() - 14.0, rect.top() + s * 1.5), Align2::RIGHT_CENTER, label, ui_font(s * 0.92), t.warn);
        }
        if self.git.history {
            self.git_history(ui, Rect::from_min_max(pos2(rect.left(), y), rect.max), lk, modal);
            return;
        }

        // El mensaje y el commit.
        let fh = (s * 2.6).round();
        let mid = Id::unique("git-msg");
        // A su derecha, la chispa: que lo escriba la IA.
        let ai_w = if self.settings.agent_panel { fh * 0.8 + 6.0 } else { 0.0 };
        let writing = self.quick.commit.is_some();
        let resp = field(ui, Rect::from_min_size(pos2(x, y), vec2(w - ai_w, fh)), mid, &mut self.git.msg, if writing { "La IA lo está escribiendo…" } else { "Mensaje del commit" }, lk, false);
        if ai_w > 0.0 {
            let r = Rect::from_center_size(pos2(x + w - ai_w * 0.5 + 3.0, y + fh * 0.5), vec2(fh * 0.8, fh * 0.8));
            let b = icon_button(ui, r, Id::unique("git-ai-msg"), if writing { Icon::Stop } else { Icon::Spark }, lk, writing, writing || n_changes > 0 || self.git.amend);
            if b.on_hover_text(tr(if writing { "Dejarlo" } else { "Que la IA escriba el mensaje del commit" })).clicked() {
                self.actions.push(Action::AiCommitMessage(self.git.amend));
            }
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if resp.lost_focus() && enter && !busy {
            self.actions.push(Action::Git(GitOp::Commit));
        }
        y += fh + 6.0;
        let staged_n = self.git.files.iter().filter(|f| f.x != '.' && f.x != '?').count();
        let label = if staged_n == 0 && !self.git.amend { "Commit de todo" } else { "Commit" };
        let cw = text_w(ui.painter(), &tr(label), ui_font(s)) + 26.0;
        let can = !busy && (self.git.amend || (!self.git.msg.trim().is_empty() && n_changes > 0));
        if button(ui, Rect::from_min_size(pos2(x, y), vec2(cw, bh)), Id::unique("git-commit"), label, lk, can, can).clicked() {
            self.actions.push(Action::Git(GitOp::Commit));
        }
        let mut amend = self.git.amend;
        // Si no cabe al lado del botón, va debajo.
        let aw = text_w(ui.painter(), &tr("Enmendar el último"), ui_font(s)) + 34.0;
        let apos = if x + cw + 12.0 + aw <= rect.right() - 6.0 {
            pos2(x + cw + 12.0, y)
        } else {
            y += bh + 4.0;
            pos2(x, y)
        };
        if checkbox(ui, apos, bh, Id::unique("git-amend"), "Enmendar el último", &mut amend, lk).0 {
            self.git.amend = amend;
            if amend && self.git.msg.is_empty() {
                self.git.msg = self.git.log.first().map(|c| c.subject.clone()).unwrap_or_default();
            }
        }
        y += bh + 10.0;
        if self.settings.agent_panel && (n_changes > 0 || self.ai_review.job.is_some()) {
            let on = self.ai_review.job.is_some();
            let label = if on { "Revisando… (parar)" } else { "Revisar con IA" };
            let rw = text_w(ui.painter(), &tr(label), ui_font(s)) + 26.0;
            if button(ui, Rect::from_min_size(pos2(x, y - 4.0), vec2(rw, bh)), Id::unique("git-ai-review"), label, lk, !busy, false).on_hover_text(tr("La IA mira lo que va en el commit y deja notas en sus líneas")).clicked() {
                self.actions.push(Action::AiReview);
            }
            y += bh + 6.0;
        }

        // Preparados y cambios.
        let mut rows: Vec<Row> = Vec::new();
        let staged: Vec<usize> = (0..n_changes).filter(|i| self.git.files[*i].x != '.' && self.git.files[*i].x != '?').collect();
        let unstaged: Vec<usize> = (0..n_changes).filter(|i| self.git.files[*i].y != '.').collect();
        if !staged.is_empty() {
            rows.push(Row::Head(true, staged.len()));
            rows.extend(staged.iter().map(|i| Row::File(*i, true)));
        }
        rows.push(Row::Head(false, unstaged.len()));
        rows.extend(unstaged.iter().map(|i| Row::File(*i, false)));
        let list = Rect::from_min_max(pos2(rect.left(), y), rect.max);
        let row_h = (s * 1.95).round();
        if !modal && ui.rect_contains_pointer(list) {
            self.git.scroll[0] -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.git.scroll[0] = self.git.scroll[0].clamp(0.0, (rows.len() as f32 * row_h - list.height() + 8.0).max(0.0));
        let scroll = self.git.scroll[0];
        let p = ui.painter_at(list);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        for (k, row) in rows.iter().enumerate() {
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top() + k as f32 * row_h - scroll), vec2(list.width() - 16.0, row_h));
            if r.bottom() < list.top() || r.top() > list.bottom() {
                continue;
            }
            let hovered = !modal && pointer.is_some_and(|pp| r.contains(pp) && list.contains(pp));
            let small = vec2(row_h - 4.0, row_h - 4.0);
            match row {
                Row::Head(is_staged, n) => {
                    let label = format!("{} ({n})", tr(if *is_staged { "Preparados" } else { "Cambios" }));
                    p.text(pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s * 0.95), t.muted);
                    if *n > 0 {
                        let b = Rect::from_center_size(pos2(r.right() - small.x * 0.5 - 2.0, r.center().y), small);
                        let resp = icon_button(ui, b.intersect(list), Id::unique(("git-all", *is_staged)), if *is_staged { Icon::Minimize } else { Icon::Plus }, lk, false, true);
                        if resp.clicked() && !busy {
                            self.actions.push(Action::Git(if *is_staged { GitOp::UnstageAll } else { GitOp::StageAll }));
                        }
                        resp.on_hover_text(tr(if *is_staged { "Quitar todos de preparados" } else { "Preparar todos" }));
                    }
                }
                Row::File(i, is_staged) => {
                    let f = self.git.files[*i].clone();
                    let st = if *is_staged { f.x } else { f.y };
                    let untracked = f.x == '?';
                    let resp = ui.interact(r.intersect(list), Id::unique(("git-file", *i, *is_staged)), Sense::click());
                    if hovered {
                        p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.7));
                    }
                    let color = status_color(st, lk);
                    p.text(pos2(r.left() + 12.0, r.center().y), Align2::CENTER_CENTER, if untracked { 'N' } else { st }, mono(s * 0.95), color);
                    let (dir, name) = match f.path.trim_end_matches('/').rfind('/') {
                        Some(k) => (&f.path[..k], &f.path[k + 1..]),
                        None => ("", f.path.as_str()),
                    };
                    let room = r.width() - 28.0 - if hovered { small.x * 2.0 + 8.0 } else { 0.0 };
                    let name = elide(&p, name, ui_font(s), room);
                    let nw = text_w(&p, &name, ui_font(s));
                    p.text(pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, name, ui_font(s), if st == 'D' { t.muted } else { t.fg });
                    if room - nw > 40.0 && !dir.is_empty() {
                        let dir = elide(&p, dir, ui_font(s * 0.9), room - nw - 8.0);
                        p.text(pos2(r.left() + 32.0 + nw, r.center().y), Align2::LEFT_CENTER, dir, ui_font(s * 0.9), t.muted);
                    }
                    if hovered {
                        let b1 = Rect::from_center_size(pos2(r.right() - small.x * 0.5 - 2.0, r.center().y), small);
                        let resp1 = icon_button(ui, b1.intersect(list), Id::unique(("git-b1", *i, *is_staged)), if *is_staged { Icon::Minimize } else { Icon::Plus }, lk, false, true);
                        if resp1.clicked() && !busy {
                            self.actions.push(Action::Git(if *is_staged { GitOp::Unstage(f.path.clone()) } else { GitOp::Stage(f.path.clone()) }));
                        }
                        resp1.on_hover_text(tr(if *is_staged { "Quitar de preparados" } else { "Preparar para el commit" }));
                        if !*is_staged {
                            let b2 = b1.translate(vec2(-small.x - 2.0, 0.0));
                            let resp2 = icon_button(ui, b2.intersect(list), Id::unique(("git-b2", *i)), Icon::Undo, lk, false, true);
                            if resp2.clicked() && !busy {
                                self.actions.push(Action::Git(GitOp::AskDiscard(f.path.clone(), untracked)));
                            }
                            resp2.on_hover_text(tr(if untracked { "Borrar el fichero" } else { "Descartar los cambios" }));
                        }
                    }
                    if resp.clicked() {
                        self.actions.push(Action::Git(GitOp::DiffFile(f.path.clone(), *is_staged)));
                    }
                    if resp.secondary_clicked() {
                        let at = pointer.unwrap_or(r.center());
                        let g = |label: &str, op: GitOp| MenuItem::new(label, "", Action::Git(op));
                        let mut items = vec![g("Ver los cambios", GitOp::DiffFile(f.path.clone(), *is_staged)), g("Abrir el fichero", GitOp::OpenFile(f.path.clone())).enabled(st != 'D')];
                        if *is_staged {
                            items.push(g("Quitar de preparados", GitOp::Unstage(f.path.clone())).sep());
                        } else {
                            items.push(g("Preparar para el commit", GitOp::Stage(f.path.clone())).sep());
                            items.push(g(if untracked { "Borrar el fichero…" } else { "Descartar los cambios…" }, GitOp::AskDiscard(f.path.clone(), untracked)));
                            if untracked {
                                items.push(g("Añadir a .gitignore", GitOp::Ignore(f.path.clone())));
                            }
                        }
                        if !untracked {
                            items.push(g("Historial del fichero", GitOp::FileHistory(Some(f.path.clone()))).sep());
                            items.push(g("Ver como estaba en el último commit", GitOp::FileAt("HEAD".into(), f.orig.clone().unwrap_or(f.path.clone()))));
                        }
                        self.menu = Some(Menu::new(at, items));
                    }
                }
            }
        }
        if n_changes == 0 {
            p.text(pos2(list.left() + 16.0, list.top() + row_h * 1.6), Align2::LEFT_CENTER, tr("No hay cambios: todo está en el último commit"), ui_font(s), t.muted);
        }
    }

    fn git_history(&mut self, ui: &mut Ui, mut list: Rect, lk: &Look, modal: bool) {
        let t = lk.t.clone();
        let s = lk.size;
        // Si es el historial de un fichero, se dice y se puede quitar.
        if let Some(f) = self.git.log_file.clone() {
            let h = (s * 2.0).round();
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top()), vec2(list.width() - 16.0, h));
            ui.painter().rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.accent, 0.14));
            let name = elide(ui.painter(), &format!("{} {f}", tr("Solo")), ui_font(s * 0.95), r.width() - 40.0);
            ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, name, ui_font(s * 0.95), t.fg);
            let close = Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), vec2(20.0, 20.0));
            if icon_button(ui, close, Id::unique("git-log-file"), Icon::Close, lk, false, true).clicked() {
                self.actions.push(Action::Git(GitOp::FileHistory(Some(String::new()))));
            }
            list.min.y += h + 6.0;
        }
        let row_h = (s * 3.3).round();
        let file_h = (s * 1.9).round();
        // Dónde cae cada commit, contando los ficheros del que está abierto.
        let open = self.git.open.clone();
        let open_idx = open.as_ref().and_then(|(h, _)| self.git.log.iter().position(|c| &c.hash == h));
        let extra = open.as_ref().map(|(_, f)| f.len() as f32 * file_h + 6.0).unwrap_or(0.0);
        let total = self.git.log.len() as f32 * row_h + extra;
        if !modal && ui.rect_contains_pointer(list) {
            self.git.scroll[1] -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.git.scroll[1] = self.git.scroll[1].clamp(0.0, (total - list.height() + 8.0).max(0.0));
        let scroll = self.git.scroll[1];
        let p = ui.painter_at(list);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let g = |label: &str, op: GitOp| MenuItem::new(label, "", Action::Git(op));
        let mut toggle = None;
        for (i, c) in self.git.log.iter().enumerate() {
            let mut y = list.top() + i as f32 * row_h - scroll;
            if open_idx.is_some_and(|o| i > o) {
                y += extra;
            }
            let r = Rect::from_min_size(pos2(list.left() + 8.0, y), vec2(list.width() - 16.0, row_h - 2.0));
            let is_open = open_idx == Some(i);
            if r.top() <= list.bottom() && r.bottom() >= list.top() {
                let resp = ui.interact(r.intersect(list), Id::unique(("git-commit-row", i)), Sense::click());
                if is_open {
                    p.rect_filled(r, lk.radius.min(6.0), t.raised);
                } else if resp.hovered() {
                    p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.7));
                }
                draw_icon(&p, Rect::from_center_size(pos2(r.left() + 9.0, r.top() + row_h * 0.30), vec2(8.0, 8.0)), if is_open { Icon::ChevronDown } else { Icon::ChevronRight }, t.muted, t.muted);
                let subject = elide(&p, &c.subject, ui_font(s), r.width() - 26.0);
                p.text(pos2(r.left() + 20.0, r.top() + row_h * 0.30), Align2::LEFT_CENTER, subject, ui_font(s), t.fg);
                let mut lx = r.left() + 20.0;
                let ly = r.top() + row_h * 0.68;
                p.text(pos2(lx, ly), Align2::LEFT_CENTER, &c.short, mono(s * 0.88), t.blue);
                lx += text_w(&p, &c.short, mono(s * 0.88)) + 8.0;
                // Las ramas y etiquetas que apuntan aquí.
                for name in c.refs.split(", ").filter(|x| !x.is_empty()).take(3) {
                    let name = name.trim_start_matches("HEAD -> ").trim_start_matches("tag: ");
                    let name = elide(&p, name, ui_font(s * 0.85), 110.0);
                    let cw = text_w(&p, &name, ui_font(s * 0.85)) + 10.0;
                    if lx + cw > r.right() - 60.0 {
                        break;
                    }
                    let chip = Rect::from_min_size(pos2(lx, ly - s * 0.72), vec2(cw, s * 1.44));
                    p.rect_filled(chip, 4.0, mix(t.bg, t.accent, 0.25));
                    p.text(chip.center(), Align2::CENTER_CENTER, name, ui_font(s * 0.85), t.fg);
                    lx += cw + 5.0;
                }
                let meta = elide(&p, &format!("{} · {}", c.date, c.author), ui_font(s * 0.9), (r.right() - lx - 6.0).max(10.0));
                p.text(pos2(lx, ly), Align2::LEFT_CENTER, meta, ui_font(s * 0.9), t.muted);
                if resp.clicked() {
                    toggle = Some(c.hash.clone());
                }
                if resp.secondary_clicked() {
                    let h = c.hash.clone();
                    self.menu = Some(Menu::new(
                        pointer.unwrap_or(r.center()),
                        vec![
                            g("Ver todos sus cambios", GitOp::ShowCommit(h.clone())),
                            MenuItem::new("Copiar su identificador", "", Action::CopyText(h.clone())),
                            g("Rama nueva desde aquí…", GitOp::Ask(GitAsk::NewBranch(Some(h.clone())))).sep(),
                            g("Etiqueta aquí…", GitOp::Ask(GitAsk::NewTag(Some(h.clone())))),
                            g("Ir a este commit (checkout)", GitOp::Checkout(h.clone())),
                            g("Deshacerlo con un commit nuevo (revert)", GitOp::Revert(h.clone())).sep(),
                            g("Traerlo a la rama actual (cherry-pick)", GitOp::CherryPick(h.clone())),
                            g("Llevar la rama a este commit (reset)…", GitOp::AskReset(h)),
                        ],
                    ));
                }
            }
            // Los ficheros que cambió.
            if let (true, Some((hash, files))) = (is_open, &open) {
                for (k, (st, path, orig)) in files.iter().enumerate() {
                    let fr = Rect::from_min_size(pos2(list.left() + 22.0, y + row_h + k as f32 * file_h), vec2(list.width() - 30.0, file_h));
                    if fr.bottom() < list.top() || fr.top() > list.bottom() {
                        continue;
                    }
                    let resp = ui.interact(fr.intersect(list), Id::unique(("git-commit-file", k)), Sense::click());
                    if resp.hovered() {
                        p.rect_filled(fr, lk.radius.min(6.0), mix(t.bg, t.raised, 0.7));
                    }
                    p.text(pos2(fr.left() + 10.0, fr.center().y), Align2::CENTER_CENTER, *st, mono(s * 0.92), status_color(*st, lk));
                    let (dir, name) = match path.rfind('/') {
                        Some(k) => (&path[..k], &path[k + 1..]),
                        None => ("", path.as_str()),
                    };
                    let name = elide(&p, name, ui_font(s * 0.97), fr.width() - 28.0);
                    let nw = text_w(&p, &name, ui_font(s * 0.97));
                    p.text(pos2(fr.left() + 22.0, fr.center().y), Align2::LEFT_CENTER, name, ui_font(s * 0.97), t.fg);
                    if fr.width() - 30.0 - nw > 40.0 && !dir.is_empty() {
                        let dir = elide(&p, dir, ui_font(s * 0.88), fr.width() - 38.0 - nw);
                        p.text(pos2(fr.left() + 30.0 + nw, fr.center().y), Align2::LEFT_CENTER, dir, ui_font(s * 0.88), t.muted);
                    }
                    if resp.clicked() {
                        self.actions.push(Action::Git(GitOp::CommitFile(hash.clone(), path.clone(), orig.clone())));
                    }
                    if resp.secondary_clicked() {
                        let before = orig.clone().unwrap_or(path.clone());
                        self.menu = Some(Menu::new(
                            pointer.unwrap_or(fr.center()),
                            vec![
                                g("Ver lo que cambió", GitOp::CommitFile(hash.clone(), path.clone(), orig.clone())),
                                g("Ver el fichero tal como quedó", GitOp::FileAt(hash.clone(), path.clone())).enabled(*st != 'D'),
                                g("Ver el fichero tal como estaba antes", GitOp::FileAt(format!("{hash}^"), before)).enabled(*st != 'A'),
                                g("Abrir el fichero de ahora", GitOp::OpenFile(path.clone())).sep(),
                                g("Historial del fichero", GitOp::FileHistory(Some(path.clone()))),
                            ],
                        ));
                    }
                }
            }
        }
        if self.git.log.is_empty() {
            p.text(pos2(list.left() + 16.0, list.top() + 14.0), Align2::LEFT_CENTER, tr("Aún no hay commits"), ui_font(s), t.muted);
        }
        if let Some(hash) = toggle {
            if self.git.open.as_ref().is_some_and(|(h, _)| *h == hash) {
                self.git.open = None;
            } else if let Some(repo) = self.git.repo.clone() {
                let out = git(&repo, &["show", "--name-status", "--format=", "-M", &hash]).unwrap_or_default();
                let files = out
                    .lines()
                    .filter_map(|l| {
                        let mut it = l.split('\t');
                        let st = it.next()?.chars().next()?;
                        let a = unquote(it.next()?);
                        Some(match it.next() {
                            Some(b) => (st, unquote(b), Some(a)),
                            None => (st, a, None),
                        })
                    })
                    .collect();
                self.git.open = Some((hash, files));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_repository() {
        let dir = std::env::temp_dir().join(format!("cid-git-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| git(&dir, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "cid@example.com"]);
        run(&["config", "user.name", "Cid"]);
        std::fs::write(dir.join("a.txt"), "uno\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "primero"]);
        std::fs::write(dir.join("a.txt"), "uno\ndos\n").unwrap();
        std::fs::write(dir.join("b con espacio.txt"), "x\n").unwrap();
        let s = snapshot(&dir, None);
        assert_eq!(s.branch, "main");
        assert_eq!(s.log.len(), 1);
        assert_eq!(s.log[0].subject, "primero");
        let a = s.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert_eq!((a.x, a.y), ('.', 'M'));
        let b = s.files.iter().find(|f| f.path == "b con espacio.txt").unwrap();
        assert_eq!(b.x, '?');
        assert_eq!(git(&dir, &["show", "HEAD:a.txt"]).unwrap(), "uno\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
