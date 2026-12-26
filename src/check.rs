//! Comprobar un proyecto sin que nadie lo pida: qué orden lo compila y pasa
//! sus pruebas, cuál lo ejecuta, y lanzarla aparte (sin tocar la pestaña
//! «Salida», que es del usuario). Lo usa `turn.rs` al acabar cada turno del
//! agente.

use crate::run::q;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Lo más que se espera a una comprobación.
const TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Las líneas que se guardan de su salida (las últimas).
const LINES: usize = 20_000;
/// Compilar con CMake y pasar sus pruebas.
pub const CTEST: &str = "cmake -S . -B build && cmake --build build && ctest --test-dir build --output-on-failure";

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Los objetivos de un Makefile.
fn targets(root: &Path) -> Option<Vec<String>> {
    let f = ["GNUmakefile", "makefile", "Makefile"].iter().map(|f| root.join(f)).find(|f| f.is_file())?;
    let ok = |n: &str| !n.is_empty() && !n.starts_with(['.', '\t', ' ', '#']) && !n.contains(['$', '=', '%']);
    Some(
        read(f)
            .lines()
            .filter(|l| !l.contains(":="))
            .filter_map(|l| l.split_once(':'))
            .filter(|(n, _)| ok(n))
            .flat_map(|(n, _)| n.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .collect(),
    )
}

fn scripts(root: &Path) -> Option<(&'static str, serde_json::Map<String, serde_json::Value>)> {
    let v: serde_json::Value = serde_json::from_str(&read(root.join("package.json"))).ok()?;
    let runner = if root.join("pnpm-lock.yaml").exists() {
        "pnpm"
    } else if root.join("yarn.lock").exists() {
        "yarn"
    } else {
        "npm"
    };
    Some((runner, v["scripts"].as_object().cloned().unwrap_or_default()))
}

/// Si hay pruebas de pytest en la raíz o en `tests/`.
fn has_pytest(root: &Path) -> bool {
    let test = |n: &str| n.ends_with(".py") && (n.starts_with("test_") || n.ends_with("_test.py"));
    ["", "tests", "test"].iter().filter_map(|d| std::fs::read_dir(root.join(d)).ok()).flat_map(|r| r.flatten()).any(|e| test(&e.file_name().to_string_lossy()))
}

/// La orden que compila el proyecto y pasa sus pruebas, según lo que haya en
/// su carpeta; si no hay nada que lo diga, mira al menos que los ficheros
/// cambiados estén bien escritos.
pub fn command(root: &Path, changed: &[PathBuf]) -> Option<String> {
    // Lo que diga el proyecto en `.cid/proyecto.toml`.
    if let Some(c) = crate::guide::own_check(root) {
        return Some(c);
    }
    let has = |f: &str| root.join(f).is_file();
    if has("Cargo.toml") {
        return Some("cargo test".into());
    }
    if let Some(g) = crate::ada::find_gpr(root, root) {
        return crate::ada::build_cmd(&g);
    }
    if has("CMakeLists.txt") {
        return Some(CTEST.into());
    }
    if has("meson.build") {
        let setup = if root.join("build").is_dir() { "" } else { "meson setup build && " };
        return Some(format!("{setup}meson test -C build --print-errorlogs"));
    }
    if has("go.mod") {
        return Some("go build ./... && go test ./...".into());
    }
    if let Some(t) = targets(root) {
        let test = ["test", "tests", "check"].iter().find(|n| t.iter().any(|x| x == *n));
        return Some(test.map_or("make".into(), |n| format!("make && make {n}")));
    }
    if let Some((run, s)) = scripts(root) {
        let real = |k: &str| s.get(k).and_then(|v| v.as_str()).is_some_and(|v| !v.contains("no test specified"));
        let v: Vec<String> = ["build", "test"].iter().filter(|k| real(k)).map(|k| format!("{run} run {k}")).collect();
        if !v.is_empty() {
            return Some(v.join(" && "));
        }
    }
    if has_pytest(root) {
        let py = crate::pyenv::of(root, root);
        return Some(format!("{} {}", py.cmd, py.tests(root)));
    }
    // Sin proyecto: lo cambiado, fichero a fichero.
    let mut out = Vec::new();
    let mut py = Vec::new();
    for f in changed.iter().filter(|f| root.join(f).is_file()).take(40) {
        let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let p = q(f);
        match ext.as_str() {
            "c" => out.push(format!("gcc -fsyntax-only -Wall {p}")),
            "cpp" | "cc" | "cxx" => out.push(format!("g++ -std=c++20 -fsyntax-only -Wall {p}")),
            "adb" | "ads" => out.push(format!("gcc -c -gnats {p}")),
            "sh" | "bash" => out.push(format!("bash -n {p}")),
            "py" => py.push(p),
            _ => {}
        }
    }
    if !py.is_empty() {
        // Sin escribir `__pycache__`, como haría py_compile.
        out.push(format!("{} -c \"import ast,sys; [ast.parse(open(f,'rb').read(),f) for f in sys.argv[1:]]\" {}", crate::sys::python(), py.join(" ")));
    }
    (!out.is_empty()).then(|| out.join(" && "))
}

/// La orden que ejecuta el proyecto (compilándolo antes si hace falta).
pub fn run_command(root: &Path) -> Option<String> {
    if let Some(c) = crate::guide::own_run(root) {
        return Some(c);
    }
    let has = |f: &str| root.join(f).is_file();
    if has("Cargo.toml") && (has("src/main.rs") || root.join("src/bin").is_dir()) {
        return Some("cargo run".into());
    }
    if let Some(g) = crate::ada::find_gpr(root, root) {
        let main = g.mains.first()?.clone();
        let run = crate::ada::run_cmd(&g, &main);
        return Some(crate::ada::build_cmd(&g).map_or(run.clone(), |b| format!("{b} && {run}")));
    }
    if has("CMakeLists.txt") {
        let t = read(root.join("CMakeLists.txt"));
        let name = t.split("add_executable(").nth(1)?.trim_start().split(|c: char| c.is_whitespace() || c == ')').next()?.to_string();
        if name.is_empty() || name.contains('$') {
            return None;
        }
        return Some(format!("cmake -S . -B build && cmake --build build && {}", q(Path::new("./build").join(name))));
    }
    if let Some(t) = targets(root) {
        return t.iter().any(|x| x == "run").then(|| "make run".to_string());
    }
    if let Some((run, s)) = scripts(root) {
        return ["dev", "start"].iter().find(|k| s.contains_key(**k)).map(|k| format!("{run} run {k}"));
    }
    if has("go.mod") && has("main.go") {
        return Some("go run .".into());
    }
    let py = ["main.py", "app.py", "__main__.py"].iter().find(|f| has(f))?;
    Some(format!("{} {py}", crate::pyenv::of(root, root).cmd))
}

/// Cuántas pruebas han pasado y cuántas no, si la salida lo dice.
pub fn count(lines: &[String]) -> Option<(usize, usize)> {
    use std::sync::LazyLock;
    static CTEST: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"tests passed(?:, (\d+) tests? failed)? out of (\d+)").unwrap());
    static SUM: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b(\d+) (passed|failed)\b").unwrap());
    let found = crate::testrun::parse_results(lines);
    if !found.is_empty() {
        let ok = found.iter().filter(|r| r.1).count();
        return Some((ok, found.len() - ok));
    }
    let num = |s: &str| s.parse::<usize>().unwrap_or(0);
    // unittest sin -v: «Ran 5 tests in 0.001s» y, dos líneas después, «FAILED (failures=1, errors=2)».
    static RAN: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^Ran (\d+) tests? in ").unwrap());
    static BAD: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b(?:failures|errors)=(\d+)").unwrap());
    let mut failed = 0;
    for l in lines.iter().rev().take(200) {
        if l.starts_with("FAILED (") {
            failed = BAD.captures_iter(l).map(|c| num(&c[1])).sum();
        }
        if let Some(c) = RAN.captures(l) {
            let all = num(&c[1]);
            return Some((all.saturating_sub(failed), failed.min(all))).filter(|r| r.0 + r.1 > 0);
        }
        if let Some(c) = CTEST.captures(l) {
            let bad = c.get(1).map_or(0, |m| num(m.as_str()));
            return Some((num(&c[2]).saturating_sub(bad), bad)).filter(|r| r.0 + r.1 > 0);
        }
        let mut r = (0, 0);
        for c in SUM.captures_iter(l) {
            if &c[2] == "passed" {
                r.0 = num(&c[1])
            } else {
                r.1 = num(&c[1])
            }
        }
        if r != (0, 0) {
            return Some(r);
        }
    }
    None
}

/// Si la salida es la de unas pruebas y no se ha ejecutado ninguna: con un
/// nombre que no existe, cargo, ctest y otros acaban sin error.
pub fn none_ran(lines: &[String]) -> bool {
    let zero = |l: &str| {
        let l = l.trim();
        l == "running 0 tests"
            || l.starts_with("No tests were found")
            || l.starts_with("Ran 0 tests in ")
            || l.contains("no tests to run")
            || l.contains("[no test files]")
            || l.starts_with("no tests ran")
            || l.contains(" no tests ran in ")
    };
    lines.iter().any(|l| zero(l)) && count(lines).is_none()
}

/// Un programa que se ha roto (no uno que acaba diciendo que no).
pub fn crashed(code: i32, lines: &[String]) -> bool {
    // Por una señal: 134 abort, 136 coma flotante, 139 memoria… Ctrl+C (130) y que lo paren (137, 143), no.
    matches!(code, 132 | 134 | 135 | 136 | 139)
        || (code != 0
            && lines.iter().rev().take(200).any(|l| {
                l.contains("panicked at")
                    || l.contains("core dumped)")
                    || l.starts_with("Traceback (most recent call last)")
                    || l.contains("AddressSanitizer")
                    || l.contains("runtime error:")
                    || l.starts_with("raised ")
            }))
}

/// Una orden en marcha. Al soltarla se para, con todo lo que haya lanzado.
pub struct Proc {
    pub lines: Arc<Mutex<Vec<String>>>,
    pub started: Instant,
    rx: Receiver<Option<i32>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Proc {
    pub fn spawn(cmd: &str, dir: &Path, ctx: &egui::Context) -> Result<Self, String> {
        let mut child = crate::procs::own_group(&mut crate::apart::with(crate::fsutil::shell(cmd)))
            .current_dir(dir)
            .env("CARGO_TERM_COLOR", "never")
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let lines = Arc::new(Mutex::new(vec![format!("$ {cmd}")]));
        let pipes = [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), child.stderr.take().map(|e| Box::new(e) as _)];
        let readers: Vec<_> = pipes
            .into_iter()
            .flatten()
            .map(|p| {
                let lines = lines.clone();
                std::thread::spawn(move || {
                    let (mut r, mut raw) = (BufReader::new(p), Vec::new());
                    while r.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
                        let l = String::from_utf8_lossy(&raw);
                        let l = crate::tasks::strip_ansi(l.trim_end_matches(['\n', '\r']));
                        let mut g = lines.lock().unwrap_or_else(|e| e.into_inner());
                        g.push(l);
                        if g.len() > LINES + 1000 {
                            // La primera es la orden: se queda.
                            g.drain(1..1001);
                        }
                        drop(g);
                        raw.clear();
                    }
                })
            })
            .collect();
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, ctx) = (cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let code = loop {
                if stop.load(Ordering::Relaxed) || start.elapsed() > TIMEOUT {
                    crate::procs::kill_tree(&mut child);
                    let _ = child.wait();
                    break None;
                }
                match child.try_wait() {
                    Ok(Some(s)) => break s.code().or(Some(-1)),
                    Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                    Err(_) => break None,
                }
            };
            // Lo que quede por leer (sin esperar a un nieto que siga con la tubería).
            let end = Instant::now();
            while readers.iter().any(|r| !r.is_finished()) && end.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = tx.send(code);
            ctx.request_repaint();
        });
        Ok(Proc { lines, started: Instant::now(), rx, cancel })
    }

    /// `Some(None)` si se ha pasado de tiempo.
    pub fn poll(&self) -> Option<Option<i32>> {
        self.rx.try_recv().ok()
    }

    pub fn text(&self) -> Vec<String> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cid-check-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    #[test]
    fn la_orden_de_cada_proyecto() {
        let d = dir("cmd");
        let w = |f: &str, t: &str| std::fs::write(d.join(f), t).unwrap();
        assert_eq!(command(&d, &[]), None);
        w("a.c", "int x;\n");
        w("b.sh", "echo\n");
        w("c.txt", "");
        #[cfg(unix)]
        assert_eq!(command(&d, &["a.c".into(), "b.sh".into(), "c.txt".into(), "no.c".into()]).unwrap(), "gcc -fsyntax-only -Wall 'a.c' && bash -n 'b.sh'");
        w("test_a.py", "");
        let with = if crate::pyenv::of(&d, &d).has("pytest") { "-m pytest -v" } else { "-m unittest discover -v" };
        assert!(command(&d, &[]).unwrap().ends_with(with));
        w("Makefile", "CC := gcc\nall: a\n\ttrue\ncheck: all\n\ttrue\nrun:\n\t./a\n");
        assert_eq!(command(&d, &[]).unwrap(), "make && make check");
        assert_eq!(run_command(&d).unwrap(), "make run");
        w("CMakeLists.txt", "project(x)\nadd_executable(juego main.cpp)\n");
        assert!(command(&d, &[]).unwrap().contains("ctest"));
        assert!(run_command(&d).unwrap().contains("juego"));
        w("Cargo.toml", "");
        assert_eq!(command(&d, &[]).unwrap(), "cargo test");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cuenta_pruebas_y_roturas() {
        let l = |t: &str| t.lines().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(count(&l("test a ... ok\ntest b ... FAILED\n")), Some((1, 1)));
        assert_eq!(count(&l("80% tests passed, 1 tests failed out of 5\n")), Some((4, 1)));
        // El ctest de ahora no nombra los fallos si no hay ninguno.
        assert_eq!(count(&l("100% tests passed out of 5\n")), Some((5, 0)));
        assert_eq!(count(&l("==== 1 failed, 12 passed in 0.1s ====\n")), Some((12, 1)));
        assert_eq!(count(&l("Ran 5 tests in 0.001s\n\nFAILED (failures=1, errors=2, skipped=1)\n")), Some((2, 3)));
        assert_eq!(count(&l("Ran 5 tests in 0.001s\n\nOK\n")), Some((5, 0)));
        assert_eq!(count(&l("todo bien\n")), None);
        assert!(crashed(139, &[]) && crashed(101, &l("thread 'main' panicked at src/main.rs:2:5:\n")));
        // Lanzado con make, el código es el de make.
        assert!(crashed(2, &l("make: *** [Makefile:5: run] Violación de segmento (core dumped)\n")));
        assert!(!crashed(1, &l("uso: x fichero\n")) && !crashed(130, &[]));
    }

    #[cfg(unix)]
    #[test]
    fn lanza_y_para() {
        let d = dir("proc");
        let ctx = egui::Context::default();
        let wait = |p: &Proc| {
            let t = Instant::now();
            loop {
                if let Some(c) = p.poll() {
                    return c;
                }
                assert!(t.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let p = Proc::spawn("echo uno; echo dos >&2; exit 3", &d, &ctx).unwrap();
        assert_eq!(wait(&p), Some(3));
        let t = p.text();
        assert!(t[0].starts_with("$ echo") && t.contains(&"uno".into()) && t.contains(&"dos".into()));
        // Al soltarla se para también lo que haya lanzado.
        let p = Proc::spawn("(sleep 2; touch tarde) & wait", &d, &ctx).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(p);
        std::thread::sleep(Duration::from_millis(2400));
        assert!(!d.join("tarde").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
