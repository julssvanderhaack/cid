//! Preparar (o quitar del commit) un bloque suelto de un fichero, sin tocar lo
//! demás ni el fichero: se rehace el texto que git tiene preparado con ese
//! bloque cambiado y se le da a git ya hecho. Se usa desde las marcas del
//! margen y desde el comparador.

use crate::app::App;
use crate::gitline::Hunk;
use crate::i18n::tr;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Las líneas de un lado y las del otro que cambian juntas.
type Block = (Range<usize>, Range<usize>);

/// De qué fichero son los cambios que enseña el comparador.
#[derive(Clone, Debug)]
pub struct Stage {
    pub rel: String,
    /// Enseña lo preparado (para quitarlo) y no lo que queda por preparar.
    pub staged: bool,
}

/// Una línea sin contar cómo acaba en el disco: en el editor siempre es «\n».
fn plain(l: &str) -> (&str, bool) {
    match l.strip_suffix('\n') {
        Some(b) => (b.strip_suffix('\r').unwrap_or(b), true),
        None => (l, false),
    }
}

fn lines(s: &str) -> Vec<&str> {
    s.strip_prefix('\u{feff}').unwrap_or(s).split_inclusive('\n').collect()
}

fn same(a: &str, b: &str) -> bool {
    lines(a).into_iter().map(plain).eq(lines(b).into_iter().map(plain))
}

fn blocks(a: &str, b: &str) -> Vec<Block> {
    let (a, b): (Vec<_>, Vec<_>) = (lines(a).into_iter().map(plain).collect(), lines(b).into_iter().map(plain).collect());
    let mut out: Vec<Block> = Vec::new();
    let (mut i, mut j, mut open) = (0, 0, false);
    // Las posiciones, por las longitudes (ver `DiffView::new`).
    for op in similar::capture_diff_slices(similar::Algorithm::Myers, &a, &b) {
        let (x, y) = (i..i + op.old_range().len(), j..j + op.new_range().len());
        (i, j) = (x.end, y.end);
        if matches!(op, similar::DiffOp::Equal { .. }) {
            open = false;
            continue;
        }
        match out.last_mut().filter(|_| open) {
            Some(last) => (last.0.end, last.1.end) = (x.end, y.end),
            None => out.push((x, y)),
        }
        open = true;
    }
    out
}

/// `base` con esos bloques como están en `other`; lo demás, letra por letra.
fn weave(base: &str, other: &str, which: &[Block]) -> String {
    let (a, b) = (lines(base), lines(other));
    let crlf = a.first().is_some_and(|l| l.ends_with("\r\n"));
    let mut out = String::with_capacity(base.len() + 256);
    if base.starts_with('\u{feff}') {
        out.push('\u{feff}');
    }
    let mut at = 0;
    for (x, y) in which {
        out.extend(a[at..x.start].iter().copied());
        for l in &b[y.clone()] {
            let (text, end) = plain(l);
            out.push_str(text);
            out.push_str(match (end, crlf) {
                (false, _) => "",
                (true, true) => "\r\n",
                (true, false) => "\n",
            });
        }
        at = x.end;
    }
    out.extend(a[at..].iter().copied());
    out
}

/// Si un bloque es de ese trozo. Lo borrado no ocupa líneas: cuenta si lo toca.
fn touches(a: &Range<usize>, b: &Range<usize>) -> bool {
    if a.is_empty() || b.is_empty() {
        a.start <= b.end && b.start <= a.end
    } else {
        a.start < b.end && b.start < a.end
    }
}

/// git con los bytes tal cual, a la ida y a la vuelta.
fn raw(repo: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = crate::sys::command("git");
    c.args(["-c", "core.quotePath=false", "-c", "core.fsmonitor=false", "--literal-pathspecs"]).args(args).current_dir(repo);
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take();
    let input = input.to_vec();
    // Aparte: si git escribe antes de leerlo todo, no se esperan el uno al otro.
    let feed = std::thread::spawn(move || stdin.as_mut().map(|s| s.write_all(&input)));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = feed.join();
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// El texto de una versión, si es de los que se pueden partir por líneas.
fn blob(repo: &Path, spec: &str) -> Result<String, String> {
    let text = String::from_utf8(raw(repo, &["cat-file", "blob", spec], &[])?).ok().filter(|t| !t.contains('\0'));
    text.filter(|t| !t.replace("\r\n", "").contains('\r')).ok_or_else(|| tr("Este fichero solo se puede preparar entero").into_owned())
}

/// Lo que git tiene de un fichero: en el último commit y preparado (None: no está).
struct Versions {
    repo: PathBuf,
    rel: String,
    mode: String,
    head: Option<String>,
    index: Option<String>,
}

impl Versions {
    fn read(repo: &Path, rel: &str) -> Result<Self, String> {
        let whole = || tr("Este fichero solo se puede preparar entero").into_owned();
        // «modo sha etapa\truta», y en HEAD «modo blob sha\truta».
        let index = String::from_utf8_lossy(&raw(repo, &["ls-files", "-s", "-z", "--", rel], &[])?).into_owned();
        let head = raw(repo, &["ls-tree", "-z", "--full-tree", "HEAD", "--", rel], &[]).map(|o| String::from_utf8_lossy(&o).into_owned()).unwrap_or_default();
        let entry = |s: &str| s.split('\0').next().and_then(|l| l.split_once('\t')).map(|(e, _)| e.split(' ').map(str::to_string).collect::<Vec<_>>());
        let (i, h) = (entry(&index), entry(&head));
        // Con un conflicto a medias hay varias versiones preparadas.
        if i.as_ref().is_some_and(|e| e[2] != "0") {
            return Err(tr("Resuelve antes el conflicto de este fichero").into_owned());
        }
        let mode = i.as_ref().or(h.as_ref()).map(|e| e[0].clone()).ok_or_else(whole)?;
        // Ni enlaces ni submódulos; ni lo que git guarda transformado (LFS…).
        let filter = String::from_utf8_lossy(&raw(repo, &["check-attr", "-z", "filter", "--", rel], &[])?).into_owned();
        if !mode.starts_with("100") || !matches!(filter.split('\0').nth(2), Some("unspecified" | "unset")) {
            return Err(whole());
        }
        let index = i.map(|e| blob(repo, &e[1])).transpose()?;
        let head = h.map(|e| blob(repo, &e[2])).transpose()?;
        Ok(Self { repo: repo.to_path_buf(), rel: rel.to_string(), mode, head, index })
    }

    fn head(&self) -> &str {
        self.head.as_deref().unwrap_or("")
    }

    fn index(&self) -> &str {
        self.index.as_deref().unwrap_or("")
    }

    /// Deja preparado ese texto (None: que el fichero no esté).
    fn write(&self, text: Option<&str>) -> Result<(), String> {
        let Some(text) = text else {
            return raw(&self.repo, &["update-index", "--force-remove", "--", &self.rel], &[]).map(|_| ());
        };
        // Ya está como lo guarda git: sin volver a pasarle sus filtros.
        let sha = raw(&self.repo, &["hash-object", "-w", "--stdin", "--no-filters"], text.as_bytes())?;
        let info = format!("{},{},{}", self.mode, String::from_utf8_lossy(&sha).trim(), self.rel);
        raw(&self.repo, &["update-index", "--add", "--cacheinfo", &info], &[]).map(|_| ())
    }

    /// Prepara esos bloques, que van de lo preparado a `now`.
    fn stage(&self, now: &str, which: &[Block]) -> Result<(), String> {
        let text = weave(self.index(), now, which);
        // Lo último que quedaba de un fichero que ya no existe: se borra.
        let gone = text.is_empty() && !self.repo.join(&self.rel).exists();
        self.write((!gone).then_some(text.as_str()))
    }

    /// Quita del commit esos bloques, que van de lo preparado a HEAD.
    fn unstage(&self, which: &[Block]) -> Result<(), String> {
        let text = weave(self.index(), self.head(), which);
        // Un fichero nuevo sin nada preparado deja de estar en git.
        self.write(Some(&text).filter(|t| self.head.is_some() || !t.is_empty()).map(|t| t.as_str()))
    }

    /// Los bloques de una marca del margen: por preparar y ya preparados.
    fn of_hunk(&self, now: &str, h: &Hunk) -> (Vec<Block>, Vec<Block>) {
        let (new, old) = (h.start..h.start + h.len, h.from..h.from + h.old.len());
        let todo = blocks(self.index(), now).into_iter().filter(|b| touches(&b.1, &new)).collect();
        let done = blocks(self.index(), self.head()).into_iter().filter(|b| touches(&b.1, &old)).collect();
        (todo, done)
    }
}

impl App {
    fn part_versions(&self, path: &Path) -> Result<Versions, String> {
        let repo = self.git.repo.as_ref().ok_or("")?;
        let rel = path.strip_prefix(repo).map_err(|_| String::new())?;
        Versions::read(repo, &rel.to_string_lossy().replace('\\', "/"))
    }

    /// Al pulsar una marca del margen: si queda algo de ella por preparar, y
    /// si algo ya lo está.
    pub fn hunk_can(&self, idx: usize) -> (bool, bool) {
        let Some(doc) = self.docs.get(self.active) else { return (false, false) };
        let (Some(h), Some(path)) = (doc.git.hunks.get(idx), &doc.path) else { return (false, false) };
        let Ok(v) = self.part_versions(path) else { return (false, false) };
        let (todo, done) = v.of_hunk(&doc.buf.text(), h);
        (!todo.is_empty(), !done.is_empty())
    }

    /// Prepara el bloque de una marca del margen, o lo quita del commit.
    pub fn hunk_stage(&mut self, idx: usize, stage: bool) {
        let on = self.settings.git_gutter;
        self.gitline.view = None;
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let Some(h) = doc.git.hunks.get(idx).cloned() else { return };
        doc.git.settle(&doc.buf, on);
        if doc.git.hunks.get(idx) != Some(&h) {
            return;
        }
        let (Some(path), now) = (doc.path.clone(), doc.buf.text()) else { return };
        let done = self.part_versions(&path).and_then(|v| {
            let (todo, done) = v.of_hunk(&now, &h);
            if stage {
                v.stage(&now, &todo)
            } else {
                v.unstage(&done)
            }
        });
        self.part_done(done, stage);
    }

    /// Prepara (o quita) el bloque `k` del comparador que se ve.
    pub fn diff_stage(&mut self, k: usize) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let Some((id, d)) = doc.diff.as_ref().map(|d| (doc.id, d)) else { return };
        let (Some(st), Some((a, b)), Some(repo)) = (d.stage.clone(), d.block(k), self.git.repo.clone()) else { return };
        let (left, right) = d.texts();
        let done = Versions::read(&repo, &st.rel).and_then(|v| {
            // Lo que se ve tiene que ser lo que hay: si no, se vuelve a leer.
            let fresh = if st.staged { same(v.head(), &left) && same(v.index(), &right) } else { same(v.index(), &left) };
            if !fresh {
                return Err(tr("Lo preparado ha cambiado mientras tanto: míralo otra vez").into_owned());
            }
            if st.staged {
                v.unstage(&[(b, a)])
            } else {
                v.stage(&right, &[(a, b)])
            }
        });
        self.part_done(done, !st.staged);
        let (lname, left, rname, right) = self.git_sides(&st.rel, st.staged);
        let mut view = crate::diff::DiffView::new(&lname, &left, &rname, &right);
        let name = st.rel.rsplit('/').next().unwrap_or(&st.rel);
        let syntax = self.syn.detect(name, left.lines().next().or(right.lines().next()).unwrap_or(""));
        view.colorize(&self.syn, syntax, &left, &right);
        view.stage = Some(st);
        if let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) {
            view.like(doc.diff.as_deref(), true);
            doc.diff = Some(Box::new(view));
        }
    }

    fn part_done(&mut self, done: Result<(), String>, stage: bool) {
        match done {
            Ok(()) => self.say(if stage { "Preparado para el commit" } else { "Quitado del commit" }, false),
            Err(e) => self.say(e, true),
        }
        self.git_op(crate::git::GitOp::Refresh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Doc;
    use crate::git::GitOp;

    #[test]
    fn solo_cambia_el_bloque_elegido() {
        // Lo que no se toca, letra por letra: BOM, «\r\n» y el final sin salto.
        let (a, b) = ("\u{feff}uno\r\ndos\r\ntres\r\ncuatro", "UNO\ndos\nTRES\nnueva\ncuatro");
        let bl = blocks(a, b);
        assert_eq!(bl, vec![(0..1, 0..1), (2..3, 2..4)]);
        assert_eq!(weave(a, b, &bl[1..]), "\u{feff}uno\r\ndos\r\nTRES\r\nnueva\r\ncuatro");
        assert!(same(&weave(a, b, &bl), b));
        assert_eq!(weave(a, b, &[]), a);
        assert!(touches(&(3..3), &(1..3)) && !touches(&(3..4), &(1..3)) && !touches(&(5..5), &(1..3)));
    }

    #[test]
    fn prepara_un_bloque_suelto() {
        let dir = std::env::temp_dir().join(format!("cid-gitpart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let run = |args: &[&str]| crate::git::git(&dir, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "cid@example.com"]);
        run(&["config", "user.name", "Cid"]);
        run(&["config", "core.autocrlf", "false"]);
        let head = "uno\ndos\ntres\ncuatro\ncinco\nseis\nsiete\n";
        let now = "UNO\ndos\ntres\ncuatro\nseis\nsiete\nocho\n";
        let (file, extra) = (dir.join("con espacio.txt"), dir.join("nuevo.txt"));
        std::fs::write(&file, head).unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "primero"]);
        std::fs::write(&file, now).unwrap();
        let index = || String::from_utf8(raw(&dir, &["cat-file", "blob", ":con espacio.txt"], &[]).unwrap()).unwrap();

        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.git.repo = Some(dir.clone());
        app.settings.git_gutter = true;
        let mut d = Doc::open(900, &file, &app.syn).unwrap();
        d.git.base = Some(head.into());
        d.git.settle(&d.buf, true);
        assert_eq!(d.git.hunks.len(), 3);
        app.docs = vec![d];
        app.active = 0;

        // Desde el margen: solo lo borrado, y se puede quitar.
        assert_eq!(app.hunk_can(1), (true, false));
        app.hunk_stage(1, true);
        assert_eq!(index(), "uno\ndos\ntres\ncuatro\nseis\nsiete\n");
        assert_eq!((app.hunk_can(0), app.hunk_can(1)), ((true, false), (false, true)));
        app.hunk_stage(0, true);
        app.hunk_stage(1, false);
        assert_eq!(index(), "UNO\ndos\ntres\ncuatro\ncinco\nseis\nsiete\n");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), now);

        // Desde el comparador: lo que queda por preparar.
        app.git_op(GitOp::Refresh);
        let t = std::time::Instant::now();
        while app.git.changed("con espacio.txt").is_none() {
            assert!(t.elapsed().as_secs() < 10);
            app.git_tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.git_op(GitOp::DiffFile("con espacio.txt".into(), false));
        app.active = app.docs.len() - 1;
        assert_eq!(app.docs[app.active].diff.as_ref().unwrap().blocks_len(), 2);
        app.git_op(GitOp::Block(1));
        assert_eq!(index(), "UNO\ndos\ntres\ncuatro\ncinco\nseis\nsiete\nocho\n");
        assert_eq!(app.docs[app.active].diff.as_ref().unwrap().blocks_len(), 1);
        // Si otro ha cambiado lo preparado, no se pisa: se vuelve a leer.
        run(&["reset", "-q"]);
        app.git_op(GitOp::Block(0));
        assert_eq!(index(), head);
        assert_eq!(app.docs[app.active].diff.as_ref().unwrap().blocks_len(), 3);
        // Y lo preparado se quita igual.
        run(&["add", "-A"]);
        app.git_op(GitOp::DiffFile("con espacio.txt".into(), true));
        app.active = app.docs.len() - 1;
        app.git_op(GitOp::Block(0));
        assert_eq!(index(), "uno\ndos\ntres\ncuatro\nseis\nsiete\nocho\n");

        // Un fichero nuevo, al quitarle todo, deja de estar en git.
        std::fs::write(&extra, "x\n").unwrap();
        run(&["add", "-A"]);
        app.git_op(GitOp::DiffFile("nuevo.txt".into(), true));
        app.active = app.docs.len() - 1;
        app.git_op(GitOp::Block(0));
        assert_eq!(run(&["ls-files", "nuevo.txt"]), "");
        assert!(extra.exists());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
