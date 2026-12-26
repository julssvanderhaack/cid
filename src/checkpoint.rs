//! Puntos de control: al empezar cada turno del agente se guarda cómo está
//! el proyecto entero, para poder volver ahí. «Deshacer los cambios desde
//! aquí» solo conoce los ficheros que el agente cambia con sus herramientas;
//! esto también lo que cambian las órdenes que lanza (un `sed`, un
//! generador, un `rm`).
//!
//! La foto la hace git con un índice aparte: queda como un árbol suelto en
//! el almacén del repositorio, sin rama, ni commit, ni tocar lo preparado, y
//! git lo limpia solo a las semanas. Entra lo que git ve: lo ignorado
//! (`target/`, `node_modules/`…) y los ficheros enormes, no.

use crate::app::App;
use crate::i18n::tr;
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use crate::job::{self, Job};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Los ficheros nuevos de más tamaño no van en la foto.
const BIG: u64 = 10 << 20;
/// Ni se hace con tantos ficheros nuevos (falta un .gitignore).
const MANY: usize = 20_000;
const TIMEOUT: Duration = Duration::from_secs(60);

/// Un índice de git de usar y tirar.
struct Index(PathBuf);

impl Index {
    fn new() -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        Index(std::env::temp_dir().join(format!("cid-foto-{}-{}.idx", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))))
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("idx.lock"));
    }
}

/// git con ese índice, en `dir`; `input` va por la entrada.
fn git(dir: &Path, index: &Index, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = crate::sys::command("git");
    c.args(["-c", "core.quotePath=false", "-c", "core.fsmonitor=false", "-c", "core.safecrlf=false", "-c", "advice.addEmbeddedRepo=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_INDEX_FILE", &index.0)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("git: {e}"))?;
    if let Some(mut si) = child.stdin.take() {
        let data = input.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    let read = |r: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut v);
            }
            v
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|o| Box::new(o) as _));
    let start = Instant::now();
    let st = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git ha tardado demasiado".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(e.to_string()),
        }
    };
    if !st.success() {
        return Err(String::from_utf8_lossy(&err.join().unwrap_or_default()).trim().to_string());
    }
    Ok(out.join().unwrap_or_default())
}

/// Una foto del proyecto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Photo {
    /// El árbol de git.
    pub tree: String,
    /// Los ficheros que en el disco están tal como los guarda git, si git
    /// cambia los finales de línea por su cuenta (`eol_changes`): al volver se
    /// escriben así. Si no, uno con LF volvería con CRLF.
    exact: Option<Arc<HashSet<PathBuf>>>,
}

/// Si git escribe los ficheros con otros finales de línea que los que guarda:
/// en Windows, lo normal (`core.autocrlf`, o `text=auto` en `.gitattributes`).
fn eol_changes(dir: &Path) -> bool {
    let set = || crate::git::git(dir, &["config", "core.autocrlf"]).unwrap_or_default();
    cfg!(windows) || !matches!(set().trim().to_lowercase().as_str(), "" | "false" | "no" | "off" | "0")
}

/// Los ficheros de la foto que ocupan en el disco lo mismo que en git.
fn exact(dir: &Path, index: &Index, tree: &str) -> Result<HashSet<PathBuf>, String> {
    let list = git(dir, index, &["ls-tree", "-r", "-l", "-z", tree, "--", "."], b"")?;
    let same = |l: &[u8]| {
        // «modo tipo objeto tamaño<tabulador>nombre»
        let tab = l.iter().position(|b| *b == b'\t')?;
        let size: u64 = std::str::from_utf8(&l[..tab]).ok()?.split_whitespace().nth(3)?.parse().ok()?;
        let path = crate_path(&l[tab + 1..]);
        std::fs::symlink_metadata(dir.join(&path)).is_ok_and(|m| m.len() == size).then_some(path)
    };
    Ok(list.split(|b| *b == 0).filter_map(same).collect())
}

/// El árbol de una foto con ese fichero (desde `dir`) como está ahora en el
/// disco, y lo demás igual.
pub fn with_file(dir: &Path, tree: &str, file: &str) -> Result<String, String> {
    let index = Index::new();
    git(dir, &index, &["read-tree", tree], b"")?;
    git(dir, &index, &["add", "--", file], b"")?;
    Ok(String::from_utf8_lossy(&git(dir, &index, &["write-tree"], b"")?).trim().to_string())
}

/// La foto de lo que hay en `dir` (la raíz del proyecto, dentro de un
/// repositorio).
pub fn take(dir: &Path) -> Result<Photo, String> {
    let index = Index::new();
    let own = crate::git::git(dir, &["rev-parse", "--git-path", "index"])?;
    let own = dir.join(own.trim());
    // Partiendo del índice de verdad, solo se leen los ficheros cambiados.
    if own.exists() {
        std::fs::copy(&own, &index.0).map_err(|e| e.to_string())?;
        // Con su fecha: git mira con más cuidado lo cambiado en el mismo
        // segundo que el índice, y una copia más nueva se lo escondería
        // (guardaría lo de antes si el fichero mide lo mismo).
        let at = std::fs::metadata(&own).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        std::fs::File::options().write(true).open(&index.0).and_then(|f| f.set_modified(at)).map_err(|e| e.to_string())?;
    }
    // En un repositorio recién hecho no hay nada que mirar, y git se queja.
    if !git(dir, &index, &["ls-files", "-z", "--", "."], b"")?.is_empty() {
        git(dir, &index, &["add", "-u", "--", "."], b"")?;
    }
    let new = git(dir, &index, &["ls-files", "--others", "--exclude-standard", "-z"], b"")?;
    let mut list = Vec::new();
    let mut n = 0;
    for f in new.split(|b| *b == 0).filter(|f| !f.is_empty()) {
        // Otro repositorio dentro de este: no es cosa suya.
        if f.ends_with(b"/") {
            continue;
        }
        n += 1;
        if n > MANY {
            return Err("hay demasiados ficheros nuevos sin .gitignore".into());
        }
        if std::fs::symlink_metadata(dir.join(crate_path(f))).is_ok_and(|m| (m.is_file() && m.len() <= BIG) || m.file_type().is_symlink()) {
            list.extend_from_slice(f);
            list.push(0);
        }
    }
    if !list.is_empty() {
        git(dir, &index, &["update-index", "--add", "-z", "--stdin"], &list)?;
    }
    let tree = git(dir, &index, &["write-tree"], b"")?;
    let tree = String::from_utf8_lossy(&tree).trim().to_string();
    let exact = if eol_changes(dir) { Some(Arc::new(exact(dir, &index, &tree)?)) } else { None };
    Ok(Photo { tree, exact })
}

fn crate_path(b: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(b))
    }
    #[cfg(not(unix))]
    PathBuf::from(String::from_utf8_lossy(b).into_owned())
}

/// Lo que habría que hacer para volver a una foto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// La foto a la que se vuelve y la de ahora (para arrepentirse).
    pub to: Photo,
    pub now: Photo,
    /// Ficheros que se vuelven a escribir y los que se borran.
    pub write: Vec<PathBuf>,
    pub delete: Vec<PathBuf>,
}

pub fn plan(dir: &Path, to: &Photo) -> Result<Plan, String> {
    let now = take(dir)?;
    let index = Index::new();
    let out = git(dir, &index, &["diff-tree", "-r", "-z", "--name-status", "--no-renames", "--relative", &now.tree, &to.tree, "--", "."], b"")?;
    let mut p = Plan { to: to.clone(), now, ..Default::default() };
    let mut it = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let (Some(st), Some(f)) = (it.next(), it.next()) {
        let f = crate_path(f);
        match st[0] {
            b'D' => p.delete.push(f),
            b'A' => p.write.push(f),
            _ => p.write.push(f),
        }
    }
    Ok(p)
}

/// Vuelve a la foto. Devuelve lo que no se ha tocado porque el sitio está
/// ocupado por algo que no salía en la foto de ahora (ignorado o enorme).
pub fn restore(dir: &Path, p: &Plan) -> Result<Vec<PathBuf>, String> {
    // Por si algo ha cambiado desde que se enseñó la lista.
    if take(dir)?.tree != p.now.tree {
        return Err(tr("Los ficheros han cambiado mientras tanto: vuelve a pedirlo").into_owned());
    }
    let index = Index::new();
    let known = git(dir, &index, &["ls-tree", "-r", "-z", "--name-only", &p.now.tree, "--", "."], b"")?;
    let known: HashSet<PathBuf> = known.split(|b| *b == 0).filter(|f| !f.is_empty()).map(crate_path).collect();
    let mut busy = Vec::new();
    // Los que se escriben como están en git y los que se escriben a su manera.
    let (mut same, mut own) = (Vec::new(), Vec::new());
    for f in &p.write {
        let there = std::fs::symlink_metadata(dir.join(f)).is_ok();
        if there && !known.contains(f) {
            busy.push(f.clone());
            continue;
        }
        let list = if p.to.exact.as_ref().is_some_and(|e| e.contains(f)) { &mut same } else { &mut own };
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            list.extend_from_slice(f.as_os_str().as_bytes());
        }
        #[cfg(not(unix))]
        list.extend_from_slice(f.to_string_lossy().as_bytes());
        list.push(0);
    }
    git(dir, &index, &["read-tree", &p.to.tree], b"")?;
    // Antes se borra lo que sobra: donde había una carpeta puede ir un fichero.
    for f in &p.delete {
        let full = dir.join(f);
        std::fs::remove_file(&full).map_err(|e| format!("{}: {e}", f.display()))?;
        // Y las carpetas que se quedan vacías.
        let mut up = full.parent();
        while let Some(d) = up.filter(|d| *d != dir && d.starts_with(dir)) {
            if std::fs::remove_dir(d).is_err() {
                break;
            }
            up = d.parent();
        }
    }
    // Cada uno con los finales de línea que tenía.
    let crlf: &[&str] = if p.to.exact.is_some() { &["-c", "core.autocrlf=true"] } else { &[] };
    for (list, eol) in [(&same, &["-c", "core.autocrlf=false", "-c", "core.eol=lf"][..]), (&own, crlf)] {
        if !list.is_empty() {
            git(dir, &index, &[eol, &["checkout-index", "-f", "-z", "--stdin"]].concat(), list)?;
        }
    }
    Ok(busy)
}

/// La foto de un mensaje de la conversación.
pub struct Point {
    pub turn: usize,
    pub photo: Option<Photo>,
    taking: Option<Job<(Result<Photo, String>, Instant)>>,
}

#[derive(Default)]
pub struct Points {
    pub list: Vec<Point>,
    /// Cuándo empezó el agente a hacer algo más que mirar en este turno.
    tool_at: Option<Instant>,
    /// Lo que se va a restaurar, pendiente de confirmar: (mensaje, el plan).
    /// Con `usize::MAX`, volver a como estaba antes de restaurar.
    pub ask: Option<(usize, Option<Result<Plan, String>>)>,
    asking: Option<Job<Result<Plan, String>>>,
    /// Cómo estaba todo antes de la última restauración.
    pub back: Option<Photo>,
}

impl Points {
    /// Aún se está mirando cómo estaba el proyecto en ese mensaje.
    pub fn taking(&self, turn: usize) -> bool {
        self.list.iter().any(|p| p.turn == turn && p.taking.is_some())
    }

    /// El árbol de git de cómo estaba, si se sabe.
    pub fn tree(&self, turn: usize) -> Option<&str> {
        self.list.iter().find(|p| p.turn == turn)?.photo.as_ref().map(|p| p.tree.as_str())
    }
}

impl App {
    /// Si en este proyecto se hacen.
    pub fn checkpoint_on(&self) -> bool {
        self.settings.agent_checkpoints && self.git.repo.as_ref().is_some_and(|r| self.root.starts_with(r))
    }

    /// Al mandar un mensaje que empieza un turno.
    pub fn checkpoint_take(&mut self, ctx: &egui::Context) {
        self.points.tool_at = None;
        self.points.back = None;
        self.agent.acted = false;
        self.agent.ran.clear();
        if !self.checkpoint_on() || self.agent.msgs.is_empty() {
            return;
        }
        let turn = self.agent.msgs.len() - 1;
        let dir = self.root.clone();
        let taking = Job::start("punto de control", ctx, move |_| (take(&dir), Instant::now()));
        self.points.list.retain(|p| p.turn < turn);
        self.points.list.push(Point { turn, photo: None, taking: Some(taking) });
    }

    pub fn checkpoint_tick(&mut self) {
        let ran = std::mem::take(&mut self.agent.ran);
        self.agent.acted |= ran.iter().any(|c| !crate::agentsafe::read_only(c, &self.root));
        if self.agent.running && self.points.tool_at.is_none() && self.agent.acted {
            self.points.tool_at = Some(Instant::now());
        }
        let late = self.points.tool_at;
        for p in &mut self.points.list {
            if let Some((_, r)) = job::take(&mut p.taking) {
                // Si el agente ya había empezado a tocar cosas, la foto no vale.
                p.photo = r.ok().and_then(|(photo, at)| photo.ok().filter(|_| late.is_none_or(|t| at < t)));
            }
        }
        // Otra conversación, o un mensaje que ya no está.
        let msgs = &self.agent.msgs;
        self.points.list.retain(|p| (p.taking.is_some() || p.photo.is_some()) && msgs.get(p.turn).is_some_and(|m| m.role == crate::agent::Role::User));
        if msgs.is_empty() {
            self.points.ask = None;
            self.points.back = None;
        }
        if let Some(r) = job::take_result(&mut self.points.asking) {
            if let Some(a) = &mut self.points.ask {
                a.1 = Some(r);
            }
        }
    }

    /// Mira qué cambiaría al volver a ese mensaje (se confirma después).
    pub fn checkpoint_ask(&mut self, turn: usize, ctx: &egui::Context) {
        if self.agent.running {
            return;
        }
        let photo = if turn == usize::MAX { self.points.back.clone() } else { self.points.list.iter().find(|p| p.turn == turn).and_then(|p| p.photo.clone()) };
        let Some(photo) = photo else { return };
        // Lo que no esté guardado se guarda: así entra en la foto de ahora.
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            if d.dirty() && !d.temp && d.note.is_none() && !d.is_media() && d.path.as_ref().is_some_and(|p| p.starts_with(&self.root)) && !self.save_doc_pub(i) {
                return;
            }
        }
        let dir = self.root.clone();
        self.points.ask = Some((turn, None));
        self.points.asking = Some(Job::start("punto de control: qué cambia", ctx, move |_| plan(&dir, &photo)));
    }

    pub fn checkpoint_restore(&mut self) {
        let Some((turn, Some(Ok(plan)))) = self.points.ask.take() else { return };
        if self.agent.running {
            return;
        }
        use crate::agent::{Msg, Role};
        let info = |role, text| Msg { role, text, streaming: false };
        match restore(&self.root, &plan) {
            Ok(busy) => {
                let n = plan.write.len() + plan.delete.len() - busy.len();
                let mut text = if turn == usize::MAX { tr("El proyecto vuelve a estar como antes de restaurarlo.").into_owned() } else { format!("{} ({n})", tr("El proyecto vuelve a estar como al mandar ese mensaje. Ficheros cambiados:").trim_end_matches(':')) };
                if !busy.is_empty() {
                    text.push_str(&format!("\n{} {}", tr("No se han tocado (hay otro fichero en su sitio):"), busy.iter().map(|b| b.display().to_string()).collect::<Vec<_>>().join(", ")));
                }
                self.agent.msgs.push(info(Role::Info, text));
                self.turn = None;
                self.snaps.forget();
                self.points.back = (turn != usize::MAX).then(|| plan.now.clone());
                self.agent.note_next = Some("El usuario ha devuelto los ficheros del proyecto a como estaban antes (un punto de control): lo que hayas cambiado o leído desde entonces puede no estar. Vuelve a leer lo que vayas a tocar.".into());
                if turn != usize::MAX {
                    self.agent.changes.retain(|c| c.turn < turn);
                }
                self.marks.clear();
                self.marks.seen = self.agent.changes.len();
            }
            Err(e) => {
                // Puede haberse quedado a medias: que se pueda volver.
                self.points.back = Some(plan.now.clone());
                self.agent.msgs.push(info(Role::Error, format!("{} {e}", tr("No se ha podido restaurar:"))));
            }
        }
        self.watch.last_check = None;
        self.explorer.refresh();
    }

    /// Lo que se ve bajo un mensaje: volver a ese punto, o confirmarlo.
    pub fn checkpoint_ui(points: &Points, ui: &mut egui::Ui, turn: usize, running: bool, t: &crate::theme::Theme, s: f32) -> Option<PointAct> {
        use egui::RichText;
        let small = egui::FontId::proportional(s * 0.85);
        let mut act = None;
        match points.ask.as_ref().filter(|a| a.0 == turn) {
            Some((_, None)) => drop(ui.label(RichText::new(tr("Mirando qué ha cambiado desde entonces…")).font(small).color(t.muted))),
            Some((_, Some(r))) => {
                let ready = r.as_ref().is_ok_and(|p| !p.write.is_empty() || !p.delete.is_empty());
                let text = match r {
                    Err(e) => e.clone(),
                    Ok(_) if !ready => tr("No ha cambiado nada desde entonces.").into_owned(),
                    Ok(p) => {
                        let show = |l: &[PathBuf]| {
                            let mut v: Vec<String> = l.iter().take(12).map(|p| p.display().to_string()).collect();
                            if l.len() > 12 {
                                v.push(format!("… (+{})", l.len() - 12));
                            }
                            v.join(", ")
                        };
                        let mut lines = vec![tr("Se devuelve todo el proyecto a este punto, también lo que hayas cambiado tú:").into_owned()];
                        if !p.write.is_empty() {
                            lines.push(format!("{} {}", tr("Vuelven a estar como antes:"), show(&p.write)));
                        }
                        if !p.delete.is_empty() {
                            lines.push(format!("{} {}", tr("Se borran:"), show(&p.delete)));
                        }
                        lines.join("\n")
                    }
                };
                ui.label(RichText::new(text).font(small.clone()).color(if ready { t.warn } else { t.muted }));
                ui.horizontal(|ui| {
                    if ready && ui.add(egui::Button::new(RichText::new(tr("Restaurar")).font(small.clone()).color(egui::Color32::WHITE)).fill(t.red).corner_radius(5.0)).clicked() {
                        act = Some(PointAct::Restore);
                    }
                    if ui.add(egui::Button::new(RichText::new(tr(if ready { "Cancelar" } else { "Vale" })).font(small.clone())).fill(t.surface).corner_radius(5.0)).clicked() {
                        act = Some(PointAct::Cancel);
                    }
                });
            }
            None if !running && (points.list.iter().any(|p| p.turn == turn && p.photo.is_some()) || (turn == usize::MAX && points.back.is_some())) => {
                let label = if turn == usize::MAX { "Volver a como estaba antes de restaurar" } else { "Restaurar el proyecto a este punto" };
                let r = ui.add(egui::Label::new(RichText::new(tr(label)).font(small).color(t.muted)).sense(egui::Sense::click()));
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.clicked() {
                    act = Some(PointAct::Ask(turn));
                }
            }
            None => {}
        }
        act
    }
}

#[derive(Clone, Copy)]
pub enum PointAct {
    Ask(usize),
    Restore,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La foto vale si el agente, hasta tenerla, solo ha mirado.
    #[test]
    fn si_el_agente_se_adelanta() {
        use crate::agent::{Msg, Role};
        let dir = std::env::temp_dir().join(format!("cid-foto-a-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        if crate::git::git(&dir, &["init", "-q"]).is_err() {
            return;
        }
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.git.repo = Some(dir.clone());
        app.settings.agent_checkpoints = true;
        let mut turn = |uses: serde_json::Value| {
            app.agent.msgs.push(Msg { role: Role::User, text: "x".into(), streaming: false });
            app.checkpoint_take(&ctx);
            app.agent.running = true;
            let n = app.agent.msgs.len() - 1;
            // Antes de recoger la foto, el agente ya ha pedido esto.
            app.agent.handle(&serde_json::json!({"type": "assistant", "message": {"content": [uses]}}));
            app.checkpoint_tick();
            while app.points.taking(n) {
                app.checkpoint_tick();
                std::thread::sleep(Duration::from_millis(5));
            }
            app.points.tree(n).is_some()
        };
        let bash = |c: &str| serde_json::json!({"type": "tool_use", "id": "1", "name": "Bash", "input": {"command": c}});
        assert!(turn(serde_json::json!({"type": "tool_use", "id": "1", "name": "Read", "input": {"file_path": "a"}})));
        #[cfg(unix)]
        assert!(turn(bash("ls && git status")));
        assert!(!turn(bash("make")));
        assert!(!turn(serde_json::json!({"type": "tool_use", "id": "1", "name": "Agent", "input": {"description": "x"}})));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cambiar un fichero en el mismo segundo en que se preparó, sin que
    /// cambie de tamaño: la foto lleva lo último.
    #[test]
    fn lo_cambiado_en_el_mismo_segundo() {
        let dir = std::env::temp_dir().join(format!("cid-foto-s-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if crate::git::git(&dir, &["init", "-q"]).is_err() {
            return;
        }
        // Recién hecho y vacío también hay foto, y se ve lo que se crea después.
        let none = take(&dir).unwrap().tree;
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        let now = take(&dir).unwrap().tree;
        assert_eq!(crate::turngit::changed(&dir, &none, &now).unwrap().len(), 1);
        std::fs::remove_file(dir.join("b.txt")).unwrap();
        // Al principio de un segundo, para que quepa todo en él.
        while std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_millis() > 100 {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::write(dir.join("a.txt"), "uno\n").unwrap();
        crate::git::git(&dir, &["add", "a.txt"]).unwrap();
        std::fs::write(dir.join("a.txt"), "dos\n").unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        let tree = take(&dir).unwrap().tree;
        assert_eq!(crate::git::git(&dir, &["show", &format!("{tree}:a.txt")]).unwrap(), "dos\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Con git cambiando los finales de línea, como viene en Windows: cada
    /// fichero vuelve con los que tenía, no con los que pondría git.
    #[test]
    fn los_finales_de_linea_vuelven_igual() {
        for auto in ["true", "input", "false"] {
            let dir = std::env::temp_dir().join(format!("cid-foto-eol-{auto}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("ñ")).unwrap();
            let run = |a: &[&str]| crate::git::git(&dir, a).unwrap();
            if crate::git::git(&dir, &["init", "-q"]).is_err() {
                return;
            }
            run(&["config", "user.email", "x@x"]);
            run(&["config", "user.name", "x"]);
            run(&["config", "core.autocrlf", auto]);
            let files: [(&str, &[u8]); 7] = [
                ("lf.txt", b"uno\ndos\n"),
                ("crlf.txt", b"uno\r\ndos\r\n"),
                ("ñ/lf b.txt", b"tres\n"),
                ("ñ/crlf b.txt", b"tres\r\n"),
                ("bin.dat", b"\0\x01\r\n\n\r\xff"),
                // Estos dos, sin preparar siquiera.
                ("nuevo-lf.txt", b"nuevo\n"),
                ("nuevo-crlf.txt", b"nuevo\r\n"),
            ];
            for (f, t) in &files[..5] {
                std::fs::write(dir.join(f), t).unwrap();
            }
            run(&["-c", "core.safecrlf=false", "add", "."]);
            run(&["commit", "-qm", "x"]);
            for (f, t) in &files[5..] {
                std::fs::write(dir.join(f), t).unwrap();
            }
            let photo = take(&dir).unwrap();
            // Unos los cambia y otros los borra.
            for f in ["lf.txt", "crlf.txt", "bin.dat", "nuevo-lf.txt", "nuevo-crlf.txt"] {
                std::fs::write(dir.join(f), "otra cosa").unwrap();
            }
            std::fs::remove_dir_all(dir.join("ñ")).unwrap();
            let p = plan(&dir, &photo).unwrap();
            assert_eq!(p.write.len(), files.len(), "{auto}");
            assert!(restore(&dir, &p).unwrap().is_empty());
            for (f, t) in &files {
                assert_eq!(std::fs::read(dir.join(f)).unwrap(), *t, "{f} con core.autocrlf={auto}");
            }
            // Y no queda nada por hacer.
            let p = plan(&dir, &photo).unwrap();
            assert!(p.write.is_empty() && p.delete.is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn foto_y_vuelta() {
        let dir = std::env::temp_dir().join(format!("cid-foto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let run = |a: &[&str]| crate::git::git(&dir, a).unwrap();
        if crate::git::git(&dir, &["init", "-q"]).is_err() {
            return;
        }
        run(&["config", "user.email", "x@x"]);
        run(&["config", "user.name", "x"]);
        let w = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
        let r = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
        w("a.txt", "uno\n");
        w("sub/ñ b.txt", "dos\n");
        w(".gitignore", "*.log\n");
        run(&["add", "."]);
        run(&["commit", "-qm", "x"]);
        // Algo preparado, algo sin preparar, algo nuevo y algo ignorado.
        w("a.txt", "preparado\n");
        run(&["add", "a.txt"]);
        w("a.txt", "sin preparar\n");
        w("nuevo.txt", "nuevo\n");
        w("x.log", "uno\n");
        let status = run(&["status", "--porcelain"]);
        let tree = take(&dir).unwrap();
        // El repositorio se queda igual: ni índice, ni ramas, ni commits.
        assert_eq!(run(&["status", "--porcelain"]), status);
        assert_eq!(run(&["log", "--all", "--oneline"]).lines().count(), 1);
        assert_eq!(run(&["show", ":a.txt"]), "preparado\n");
        // El agente cambia, borra y crea con órdenes.
        w("a.txt", "otra cosa\n");
        std::fs::remove_dir_all(dir.join("sub")).unwrap();
        std::fs::remove_file(dir.join("nuevo.txt")).unwrap();
        std::fs::create_dir_all(dir.join("gen/dos")).unwrap();
        w("gen/dos/z.txt", "sobra\n");
        w("x.log", "dos\n");
        let p = plan(&dir, &tree).unwrap();
        assert_eq!((p.write.len(), p.delete.clone()), (3, vec![PathBuf::from("gen/dos/z.txt")]));
        assert!(restore(&dir, &p).unwrap().is_empty());
        assert_eq!((r("a.txt").unwrap(), r("sub/ñ b.txt").unwrap(), r("nuevo.txt").unwrap()), ("sin preparar\n".into(), "dos\n".into(), "nuevo\n".into()));
        assert!(!dir.join("gen").exists());
        // Lo ignorado ni se guarda ni se toca; lo preparado sigue.
        assert_eq!(r("x.log").unwrap(), "dos\n");
        assert_eq!(run(&["show", ":a.txt"]), "preparado\n");
        assert_eq!(run(&["status", "--porcelain"]), status);
        // Y se puede volver a como estaba antes de restaurar.
        let back = plan(&dir, &p.now).unwrap();
        assert!(restore(&dir, &back).unwrap().is_empty());
        assert_eq!(r("gen/dos/z.txt").unwrap(), "sobra\n");
        assert!(r("nuevo.txt").is_none());
        // Un fichero ignorado en el sitio de otro no se pisa.
        w(".gitignore", "*.log\nnuevo.txt\n");
        w("nuevo.txt", "mío\n");
        let p = plan(&dir, &tree).unwrap();
        assert_eq!(restore(&dir, &p).unwrap(), vec![PathBuf::from("nuevo.txt")]);
        assert_eq!(r("nuevo.txt").unwrap(), "mío\n");
        // Si algo cambia entre mirar y restaurar, no se toca nada.
        let p = plan(&dir, &p.now).unwrap();
        w("a.txt", "ahora mismo\n");
        assert!(restore(&dir, &p).is_err());
        assert_eq!(r("a.txt").unwrap(), "ahora mismo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
