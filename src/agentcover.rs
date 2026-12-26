//! La cobertura para el agente (`coverage`, en `edmcp.rs`): pasa las pruebas
//! midiendo qué líneas recorren y le dice cuáles de las que ha escrito no las
//! recorre ninguna. Sin eso, una prueba que pasa no dice qué queda sin probar.
//!
//! Las líneas nuevas salen de git: lo que va de la foto del principio del
//! turno a ahora o, si en el turno no ha cambiado nada, del último commit.

use crate::app::App;
use crate::coverage::{Backend, FileCov};
use crate::job::Job;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Las líneas (desde 0) de cada fichero que interesan.
type Lines = Vec<(PathBuf, Vec<usize>)>;

/// De qué se habla.
#[derive(Clone, Debug, PartialEq)]
enum Scope {
    /// Las líneas nuevas, y desde cuándo.
    New(&'static str, Lines),
    /// Un fichero entero.
    File(PathBuf),
    /// Nada ha cambiado: el proyecto entero, por encima.
    All,
}

pub struct Covering {
    phase: Phase,
    /// Lo que queda por medir (cada lenguaje, con su herramienta).
    todo: Vec<Backend>,
    scope: Scope,
    got: Vec<FileCov>,
    /// Lo que enseñaba el editor, por si esta vez no sale nada.
    old: Vec<FileCov>,
    /// Lo que ha ido mal con alguna.
    bad: Vec<String>,
}

enum Phase {
    /// Buscando las pruebas y las líneas nuevas.
    Look(Job<Scope>),
    Run,
}

/// Lo que se añade en un `git diff -U0`: por fichero, sus líneas nuevas.
fn added(diff: &str) -> Lines {
    let mut out: Lines = Vec::new();
    // Las líneas que quedan del trozo: una añadida puede empezar por «++ ».
    let mut left = 0;
    for l in diff.lines() {
        if left > 0 && l.starts_with(['+', '-']) {
            left -= 1;
        } else if let Some(p) = l.strip_prefix("+++ ") {
            // «b/ruta», y un tabulador detrás si tiene espacios.
            let p = p.trim_end_matches('\t').trim_matches('"');
            out.push((p.strip_prefix("b/").unwrap_or(p).into(), vec![]));
        } else if let (Some(h), Some(cur)) = (l.strip_prefix("@@ "), out.last_mut()) {
            // «-12,3 +14,2 @@»
            let part = |sign: char| -> Option<(usize, usize)> {
                let w = h.split_whitespace().find_map(|w| w.strip_prefix(sign))?;
                let (a, n) = w.split_once(',').unwrap_or((w, "1"));
                Some((a.parse().ok()?, n.parse().ok()?))
            };
            let (Some((_, gone)), Some((a, new))) = (part('-'), part('+')) else { continue };
            left = gone + new;
            cur.1.extend((a..a + new).map(|l| l.saturating_sub(1)));
        }
    }
    out.retain(|f| !f.1.is_empty());
    out
}

/// Las líneas nuevas entre dos árboles de git.
fn between(root: &Path, from: &str, now: &str) -> Lines {
    let args = [
        "diff-tree",
        "-r",
        "-p",
        "-U0",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--relative",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        from,
        now,
        "--",
        ".",
    ];
    let diff = crate::git::git(root, &args).unwrap_or_default();
    added(&diff).into_iter().map(|(p, l)| (root.join(p), l)).collect()
}

/// Lo nuevo del turno o, si no hay, lo que está sin guardar en un commit.
/// `turn`: la foto del principio; `mine`: sin git, lo que cambió el agente y
/// cómo estaba.
fn news(root: &Path, turn: Option<String>, mine: Vec<(PathBuf, String)>) -> Scope {
    if let Ok(now) = crate::checkpoint::take(root).map(|p| p.tree) {
        if let Some(l) = turn.map(|t| between(root, &t, &now)).filter(|l| !l.is_empty()) {
            return Scope::New("de este turno", l);
        }
        let head = crate::git::git(root, &["rev-parse", "-q", "--verify", "HEAD^{tree}"]);
        if let Some(l) = head.ok().map(|h| between(root, h.trim(), &now)).filter(|l| !l.is_empty()) {
            return Scope::New("desde el último commit", l);
        }
        return Scope::All;
    }
    let new = |(p, old): (PathBuf, String)| {
        let now = std::fs::read_to_string(&p).ok()?;
        let d = similar::TextDiff::configure().timeout(std::time::Duration::from_secs(2)).diff_lines(&old, &now);
        let l: Vec<usize> = d.iter_all_changes().filter(|c| c.tag() == similar::ChangeTag::Insert).filter_map(|c| c.new_index()).collect();
        (!l.is_empty()).then_some((p, l))
    };
    let l: Lines = mine.into_iter().filter_map(new).collect();
    if l.is_empty() {
        Scope::All
    } else {
        Scope::New("de esta conversación", l)
    }
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// «12-14, 20», desde 1.
fn ranges(lines: &[usize]) -> String {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for l in lines {
        match out.last_mut() {
            Some(r) if r.1 + 1 == *l => r.1 = *l,
            _ => out.push((*l, *l)),
        }
    }
    out.iter().map(|(a, b)| if a == b { (a + 1).to_string() } else { format!("{}-{}", a + 1, b + 1) }).collect::<Vec<_>>().join(", ")
}

/// Lo que se le contesta. `langs`: las extensiones de lo que se ha medido.
fn report(root: &Path, files: &[FileCov], scope: &Scope, langs: &[&str]) -> String {
    let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/");
    if *scope == Scope::All {
        let (a, b) = files.iter().fold((0, 0), |(a, b), f| (a + f.covered, b + f.total));
        let mut out = format!("No hay líneas nuevas que mirar. Del proyecto entero, las pruebas recorren {a} de {b} líneas ({} %).", percent(a, b));
        let mut list: Vec<&FileCov> = files.iter().filter(|f| f.covered < f.total).collect();
        list.sort_by_key(|f| std::cmp::Reverse(f.total - f.covered));
        for f in list.iter().take(15) {
            let no: Vec<usize> = f.lines.iter().filter(|l| l.1 == b'-').map(|l| l.0).collect();
            out.push_str(&format!("\n{}: {} de {}; sin recorrer: {}", rel(&f.path), f.covered, f.total, ranges(&no)));
        }
        return out;
    }
    let whole;
    let (since, news) = match scope {
        Scope::New(s, l) => (*s, l),
        Scope::File(p) => {
            let all = files.iter().find(|f| f.path == *p).map(|f| f.lines.iter().map(|l| l.0).collect()).unwrap_or_default();
            whole = vec![(p.clone(), all)];
            ("", &whole)
        }
        Scope::All => unreachable!(),
    };
    let (mut yes, mut all) = (0, 0);
    let (mut no, mut half, mut out_of) = (Vec::new(), Vec::new(), Vec::new());
    for (p, lines) in news {
        let Some(f) = files.iter().find(|f| f.path == *p) else {
            // Un fichero de configuración o un texto no tienen nada que recorrer.
            if langs.contains(&ext(p).as_str()) {
                out_of.push(rel(p));
            }
            continue;
        };
        let of = |mark: u8| f.lines.iter().filter(|l| l.1 == mark && lines.contains(&l.0)).map(|l| l.0).collect::<Vec<usize>>();
        let (good, bad, part) = (of(b'+'), of(b'-'), of(b'!'));
        yes += good.len() + part.len();
        all += good.len() + bad.len() + part.len();
        if !bad.is_empty() {
            no.push((f, bad));
        }
        half.extend(part.into_iter().map(|l| (f, l)));
    }
    let what = match scope {
        Scope::File(p) => format!("De las {all} líneas con código de {}", rel(p)),
        _ => format!("De las {all} líneas nuevas con código ({since})"),
    };
    let mut out = if all == 0 {
        "No hay código nuevo en lo que se ha medido.".to_string()
    } else {
        format!("{what}, las pruebas recorren {yes} ({} %).", percent(yes, all))
    };
    let src = |f: &FileCov| std::fs::read_to_string(&f.path).unwrap_or_default();
    if !no.is_empty() {
        out.push_str("\nNo las recorre ninguna prueba:");
        let few = no.iter().map(|n| n.1.len()).sum::<usize>() <= 60;
        for (f, lines) in &no {
            out.push_str(&format!("\n{}: {}", rel(&f.path), ranges(lines)));
            if few {
                let text = src(f);
                let text: Vec<&str> = text.lines().collect();
                for l in lines {
                    out.push_str(&format!("\n{:>5}  {}", l + 1, text.get(*l).map_or("", |t| t.trim_end()).chars().take(160).collect::<String>()));
                }
            }
        }
    }
    if !out_of.is_empty() {
        out.push_str(&format!("\nNo salen en el informe (ninguna prueba los usa): {}", out_of.join(", ")));
    }
    if !half.is_empty() {
        out.push_str("\nSolo en parte:");
        for (f, l) in half.iter().take(30) {
            let why = f.notes.get(l).map(|n| n.join("; ")).unwrap_or_default();
            out.push_str(&format!("\n{}:{}: {} — {why}", rel(&f.path), l + 1, src(f).lines().nth(*l).unwrap_or("").trim()));
        }
    }
    out
}

fn percent(a: usize, b: usize) -> usize {
    // Un 100 % es que no falta ninguna.
    if a == b {
        100
    } else {
        (a * 100 / b.max(1)).min(99)
    }
}

impl App {
    pub fn cover_tool(&mut self, a: &Value, ctx: &egui::Context) -> Result<Covering, String> {
        if !self.trusted() {
            return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
        }
        if self.output.running {
            return Err(format!("Ya hay una tarea en marcha ({}): espera a que acabe", self.output.title));
        }
        let root = self.root.clone();
        let one = if a["path"].as_str().is_some_and(|p| !p.is_empty()) { Some(self.mcp_path(a)?) } else { None };
        let start = self.agent.msgs.iter().rposition(|m| m.role == crate::agent::Role::User).unwrap_or(0);
        let start = self.turn.as_ref().map_or(start, |t| t.start);
        let turn = self.points.list.iter().find(|p| p.turn == start).and_then(|p| p.photo.as_ref()).map(|f| f.tree.clone());
        let mut mine: Vec<(PathBuf, String)> = Vec::new();
        for c in &self.agent.changes {
            if !mine.iter().any(|m| m.0 == c.path) {
                mine.push((c.path.clone(), c.before.clone().unwrap_or_default()));
            }
        }
        self.rescan_tests(ctx);
        let job = Job::start("líneas nuevas", ctx, move |_| match one {
            Some(p) => Scope::File(p),
            None => news(&root, turn, mine),
        });
        Ok(Covering { phase: Phase::Look(job), todo: vec![], scope: Scope::All, got: vec![], old: std::mem::take(&mut self.coverage.files), bad: vec![] })
    }

    pub fn cover_tool_step(&mut self, c: &mut Covering, late: bool, ctx: &egui::Context) -> Option<Result<String, String>> {
        let done = match &c.phase {
            Phase::Look(job) => {
                self.poll_test_scan();
                if self.tests.scan.is_some() && !late {
                    return None;
                }
                match job.poll() {
                    Some(Ok(s)) => c.scope = s,
                    Some(Err(e)) => return Some(Err(self.cover_back(c, e.into()))),
                    None if late => return Some(Err(self.cover_back(c, "No ha dado tiempo a mirar qué ha cambiado".into()))),
                    None => return None,
                }
                let all = self.find_backends();
                if all.is_empty() {
                    let e = "Aquí no se puede medir: hacen falta pruebas de Rust, Python, JavaScript o Go, de C o C++ con CMake (`enable_testing`) o un proyecto de Ada";
                    return Some(Err(self.cover_back(c, e.into())));
                }
                // Solo las del lenguaje de lo que ha cambiado.
                let files: Vec<&Path> = match &c.scope {
                    Scope::New(_, l) => l.iter().map(|f| f.0.as_path()).collect(),
                    Scope::File(p) => vec![p],
                    Scope::All => vec![],
                };
                let some: Vec<Backend> =
                    all.iter().filter(|b| files.iter().any(|f| f.starts_with(&b.dir) && b.measures().contains(&ext(f).as_str()))).cloned().collect();
                if some.is_empty() && !files.is_empty() {
                    let e = match &c.scope {
                        Scope::File(p) => format!("La cobertura de {} no se puede medir aquí", p.file_name().unwrap_or_default().to_string_lossy()),
                        _ => "Lo que ha cambiado no es código que se pueda medir".to_string(),
                    };
                    return Some(Err(self.cover_back(c, e)));
                }
                c.todo = if some.is_empty() { all } else { some };
                c.phase = Phase::Run;
                false
            }
            Phase::Run => {
                if self.output.running || self.coverage.running.is_some() {
                    return late.then(|| {
                        Err(self.cover_back(c, "Las pruebas siguen en marcha después de mucho rato; el usuario las tiene en el panel Salida".into()))
                    });
                }
                true
            }
        };
        if done {
            let b = c.todo.remove(0);
            let files = std::mem::take(&mut self.coverage.files);
            let tail = |n: usize| crate::aiact::tail(&self.output.lines, n);
            if files.is_empty() {
                c.bad.push(format!("No ha salido informe de {}:\n{}", b.label(), tail(60)));
            } else if self.output.code != Some(Some(0)) {
                c.bad.push(format!("Ojo, con {} no pasan todas las pruebas:\n{}", b.label(), tail(40)));
            }
            c.got.extend(files);
        }
        if let Some(b) = c.todo.first() {
            if let Err(e) = self.start_coverage(b, ctx) {
                c.bad.push(format!("{}: {e}", b.label()));
                c.todo.remove(0);
            } else {
                self.coverage.quiet = true;
            }
            return None;
        }
        let bad = c.bad.join("\n\n");
        if c.got.is_empty() {
            return Some(Err(self.cover_back(c, bad)));
        }
        let langs: Vec<&str> = self.coverage.backends.iter().flat_map(|b| b.measures()).copied().collect();
        let mut out = report(&self.root, &c.got, &c.scope, &langs);
        if !bad.is_empty() {
            out.push_str(&format!("\n\n{bad}"));
        }
        self.coverage.files = std::mem::take(&mut c.got);
        Some(Ok(out))
    }

    /// No ha salido: el editor sigue enseñando lo de antes.
    fn cover_back(&mut self, c: &mut Covering, e: String) -> String {
        self.coverage.files = std::mem::take(&mut c.old);
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn las_lineas_nuevas() {
        let d = "diff --git a/a b.c b/a b.c\nindex 1..2 100644\n--- a/a b.c\t\n+++ b/a b.c\t\n@@ -3,0 +4,2 @@ int f\n+x\n+++ y\n@@ -9 +11 @@\n-a\n+b\n@@ -20,2 +21,0 @@\n-c\n-d\ndiff --git a/n.c b/n.c\nnew file mode 100644\n--- /dev/null\n+++ b/n.c\n@@ -0,0 +1 @@\n+z\ndiff --git a/v.c b/v.c\ndeleted file mode 100644\n--- a/v.c\n+++ /dev/null\n@@ -1 +0,0 @@\n-z\n";
        assert_eq!(added(d), vec![("a b.c".into(), vec![3, 4, 10]), ("n.c".into(), vec![0])]);
        assert_eq!(ranges(&[3, 4, 5, 10, 12, 13]), "4-6, 11, 13-14");
        assert_eq!((percent(0, 0), percent(199, 200), percent(1, 3)), (100, 99, 33));
    }

    #[test]
    fn lo_que_se_le_dice() {
        let d = std::env::temp_dir().join(format!("cid-cover-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.c"), "uno\ndos\ntres\ncuatro\ncinco\n").unwrap();
        let file = |n: &str, lines: Vec<(usize, u8)>| FileCov {
            path: d.join(n),
            covered: lines.iter().filter(|l| l.1 == b'+').count(),
            total: lines.len(),
            lines,
            notes: HashMap::from([(3, vec!["1 de 2 ramas".to_string()])]),
        };
        let files = [file("a.c", vec![(0, b'+'), (1, b'-'), (2, b'-'), (3, b'!')]), file("b.c", vec![(0, b'+')])];
        let new = Scope::New("de este turno", vec![(d.join("a.c"), vec![0, 1, 3, 4]), (d.join("no.c"), vec![0]), (d.join("LEEME.md"), vec![0])]);
        assert_eq!(
            report(&d, &files, &new, &["c"]),
            "De las 3 líneas nuevas con código (de este turno), las pruebas recorren 2 (66 %).\nNo las recorre ninguna prueba:\na.c: 2\n    2  dos\nNo salen en el informe (ninguna prueba los usa): no.c\nSolo en parte:\na.c:4: cuatro — 1 de 2 ramas"
        );
        let t = report(&d, &files, &Scope::File(d.join("a.c")), &["c"]);
        assert!(t.starts_with("De las 4 líneas con código de a.c, las pruebas recorren 2 (50 %).") && t.contains("a.c: 2-3"), "{t}");
        let t = report(&d, &files, &Scope::All, &["c"]);
        assert!(t.contains("2 de 5 líneas (40 %)") && t.contains("a.c: 1 de 4; sin recorrer: 2-3") && !t.contains("b.c"), "{t}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
