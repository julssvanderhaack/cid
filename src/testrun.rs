//! Ejecutar las pruebas desde el editor: cada prueba del fichero lleva un ▶
//! al final de su línea (Rust `#[test]`, pytest `def test_…`, Go
//! `func TestX`, y `test(…)` / `it(…)` de JavaScript y TypeScript); al
//! acabar, se queda con ✓ o ✗. También «las pruebas del fichero».

use crate::app::App;
use crate::i18n::tr;
use crate::run::q;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Una prueba: su línea, el nombre con el que sale en la salida y la orden.
#[derive(Clone, Debug, PartialEq)]
pub struct TestItem {
    pub line: usize,
    pub name: String,
    pub cmd: String,
}

#[derive(Default)]
pub struct Tests {
    /// Las del documento activo: (doc, versión, pruebas, la orden de todo el fichero).
    cache: Option<(u64, u64, Vec<TestItem>, Option<String>)>,
    /// Lo que salió: (fichero, nombre) → bien o mal; `None` mientras corre.
    pub results: HashMap<(PathBuf, String), Option<bool>>,
    /// Lo que se está probando (fichero, nombres), para leer la salida al acabar.
    pub running: Option<(PathBuf, Vec<String>)>,
}

fn have(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(tool).is_file()))
}

/// El nombre de una función tras `fn` / `def` / `func`.
fn ident_after(s: &str, kw: &str) -> Option<String> {
    let rest = s.trim_start().strip_prefix("pub ").unwrap_or(s.trim_start());
    let rest = rest.strip_prefix("async ").unwrap_or(rest);
    let rest = rest.strip_prefix(kw)?.trim_start();
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// El módulo de un fichero de Rust dentro de su crate (`src/a/b.rs` → `a::b`).
fn rust_module(path: &Path, crate_dir: &Path) -> String {
    let rel = path.strip_prefix(crate_dir.join("src")).unwrap_or(path);
    let mut parts: Vec<String> = rel.with_extension("").iter().map(|p| p.to_string_lossy().into_owned()).collect();
    if matches!(parts.last().map(String::as_str), Some("main" | "lib" | "mod")) {
        parts.pop();
    }
    parts.join("::")
}

/// El primer texto entre comillas tras `(`.
fn quoted_arg(s: &str) -> Option<String> {
    let open = s.find('(')?;
    let rest = &s[open + 1..];
    let q0 = rest.trim_start().chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let body = rest.trim_start()[1..].split(q0).next()?;
    Some(body.to_string())
}

/// Las pruebas de un texto y la orden para todo el fichero.
pub fn find(path: &Path, text: &str, root: &Path) -> (Vec<TestItem>, Option<String>) {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let dir = path.parent().unwrap_or(root);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    match ext.as_str() {
        "rs" => {
            if !text.contains("#[test]") && !text.contains("::test]") {
                return (vec![], None);
            }
            let Some(cargo) = path.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file()) else { return (vec![], None) };
            let base = rust_module(path, cargo);
            // Los `mod x {` abiertos, con la profundidad de llaves donde empiezan.
            let mut mods: Vec<(String, i32)> = Vec::new();
            let mut depth = 0i32;
            let mut want = false;
            for (i, l) in lines.iter().enumerate() {
                let t = l.trim();
                if t.starts_with("//") {
                    continue;
                }
                if let Some(m) = ident_after(t, "mod ").filter(|_| t.ends_with('{')) {
                    mods.push((m, depth));
                }
                if t.starts_with("#[test]") || t.starts_with("#[tokio::test") || t.ends_with("::test]") {
                    want = true;
                } else if want {
                    if let Some(name) = ident_after(t, "fn ") {
                        let mut path_parts: Vec<String> = vec![];
                        if !base.is_empty() {
                            path_parts.push(base.clone());
                        }
                        path_parts.extend(mods.iter().map(|m| m.0.clone()));
                        path_parts.push(name);
                        let full = path_parts.join("::");
                        out.push(TestItem { line: i, cmd: format!("cd {} && cargo test {} -- --exact", q(cargo), q(&full)), name: full });
                        want = false;
                    } else if !t.starts_with("#[") && !t.is_empty() {
                        want = false;
                    }
                }
                for c in l.chars() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            while mods.last().is_some_and(|m| m.1 >= depth) {
                                mods.pop();
                            }
                        }
                        _ => {}
                    }
                }
            }
            let all = if base.is_empty() { format!("cd {} && cargo test", q(cargo)) } else { format!("cd {} && cargo test {}", q(cargo), q(format!("{base}::"))) };
            (out, Some(all))
        }
        "py" => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.starts_with("test") && !name.ends_with("_test.py") && !text.contains("def test") {
                return (vec![], None);
            }
            let py = if have("python3") { "python3" } else { "python" };
            let file = q(path);
            let mut class: Option<String> = None;
            for (i, l) in lines.iter().enumerate() {
                if !l.starts_with([' ', '\t']) {
                    class = ident_after(l, "class ").filter(|c| c.starts_with("Test"));
                }
                if let Some(f) = ident_after(l, "def ").filter(|f| f.starts_with("test")) {
                    let nested = l.starts_with([' ', '\t']);
                    if nested && class.is_none() {
                        continue;
                    }
                    let id = match (&class, nested) {
                        (Some(c), true) => format!("{c}::{f}"),
                        _ => f,
                    };
                    out.push(TestItem { line: i, cmd: format!("cd {} && {py} -m pytest -v {}", q(dir), q(format!("{}::{id}", path.display()))), name: id });
                }
            }
            (out, Some(format!("cd {} && {py} -m pytest -v {file}", q(dir))))
        }
        "go" => {
            if !path.to_string_lossy().ends_with("_test.go") {
                return (vec![], None);
            }
            for (i, l) in lines.iter().enumerate() {
                if let Some(f) = ident_after(l, "func ").filter(|f| f.starts_with("Test") && l.contains("*testing.T")) {
                    out.push(TestItem { line: i, cmd: format!("cd {} && go test -v -run {} .", q(dir), q(format!("^{f}$"))), name: f });
                }
            }
            let names: Vec<&str> = out.iter().map(|t| t.name.as_str()).collect();
            let all = (!names.is_empty()).then(|| format!("cd {} && go test -v -run {} .", q(dir), q(format!("^({})$", names.join("|")))));
            (out, all)
        }
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "mts" => {
            let stem = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !(stem.contains(".test.") || stem.contains(".spec.") || text.contains("node:test")) {
                return (vec![], None);
            }
            // El que use el proyecto: vitest, jest o el de Node.
            let pkg = path.ancestors().skip(1).find(|d| d.join("package.json").is_file()).map(Path::to_path_buf);
            let pkg_text = pkg.as_ref().and_then(|d| std::fs::read_to_string(d.join("package.json")).ok()).unwrap_or_default();
            let at = pkg.clone().unwrap_or_else(|| dir.to_path_buf());
            let runner = |filter: Option<&str>| -> String {
                let f = q(path);
                let t = filter.map(|n| format!(" -t {}", q(n))).unwrap_or_default();
                if pkg_text.contains("\"vitest\"") {
                    format!("cd {} && npx vitest run {f}{t}", q(&at))
                } else if pkg_text.contains("\"jest\"") {
                    format!("cd {} && npx jest {f}{t}", q(&at))
                } else {
                    let p = filter.map(|n| format!(" --test-name-pattern={}", q(regex::escape(n)))).unwrap_or_default();
                    format!("cd {} && node --test{p} {f}", q(&at))
                }
            };
            for (i, l) in lines.iter().enumerate() {
                let t = l.trim_start();
                if ["test(", "it(", "test.only(", "it.only(", "test(\"", "it(\""].iter().any(|k| t.starts_with(k)) {
                    if let Some(name) = quoted_arg(t) {
                        out.push(TestItem { line: i, cmd: runner(Some(&name)), name });
                    }
                }
            }
            (out, Some(runner(None)))
        }
        _ => (vec![], None),
    }
}

/// Lo que dice la salida de cada prueba: (nombre, bien).
pub fn parse_results(lines: &[String]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for l in lines {
        let l = l.trim();
        // cargo: «test a::b ... ok» / «... FAILED».
        if let Some(rest) = l.strip_prefix("test ") {
            if let Some((name, res)) = rest.split_once(" ... ") {
                if res.starts_with("ok") || res.starts_with("FAILED") {
                    out.push((name.trim().to_string(), res.starts_with("ok")));
                }
                continue;
            }
        }
        // node --test «✔ nombre (1.2ms)», jest/vitest «✓ nombre (2 ms)» / «✕ nombre».
        for (k, ok) in [("✔ ", true), ("✓ ", true), ("✖ ", false), ("✕ ", false), ("× ", false)] {
            if let Some(rest) = l.strip_prefix(k) {
                let name = match rest.rfind(" (") {
                    Some(i) if rest.ends_with(')') => &rest[..i],
                    _ => rest,
                };
                out.push((name.trim().to_string(), ok));
            }
        }
        // go: «--- PASS: TestX (0.00s)».
        for (k, ok) in [("--- PASS: ", true), ("--- FAIL: ", false)] {
            if let Some(rest) = l.strip_prefix(k) {
                out.push((rest.split_whitespace().next().unwrap_or("").to_string(), ok));
            }
        }
        // pytest -v: «x_test.py::Clase::test_a PASSED [ 50%]».
        for (k, ok) in [(" PASSED", true), (" FAILED", false), (" ERROR", false)] {
            if let Some(at) = l.find(k) {
                let id = &l[..at];
                if let Some((_, name)) = id.split_once("::") {
                    out.push((name.to_string(), ok));
                }
            }
        }
    }
    out
}

impl App {
    /// Las pruebas del documento activo (se miran de nuevo al cambiar el texto).
    pub fn doc_tests(&mut self) -> Vec<TestItem> {
        let Some(d) = self.doc() else { return vec![] };
        let (Some(path), true) = (d.path.clone(), !d.is_media() && d.remote.is_none()) else { return vec![] };
        let key = (d.id, d.buf.version());
        if let Some((id, v, list, _)) = &self.tests.cache {
            if (*id, *v) == key {
                return list.clone();
            }
        }
        if d.buf.len_chars() > 2_000_000 {
            return vec![];
        }
        let (list, all) = find(&path, &d.buf.text(), &self.root);
        self.tests.cache = Some((key.0, key.1, list.clone(), all));
        list
    }

    /// Para el editor: (línea, estado) de cada prueba; estado `None` si no se ha probado.
    pub fn test_marks(&mut self) -> Vec<(usize, Option<Option<bool>>)> {
        let list = self.doc_tests();
        let Some(path) = self.doc().and_then(|d| d.path.clone()) else { return vec![] };
        list.iter().map(|t| (t.line, self.tests.results.get(&(path.clone(), t.name.clone())).copied())).collect()
    }

    /// Ejecuta la prueba de esa línea (o, sin línea, la que contiene el cursor).
    pub fn run_test_at(&mut self, line: Option<usize>, ctx: &egui::Context) {
        let list = self.doc_tests();
        let Some(path) = self.doc().and_then(|d| d.path.clone()) else { return };
        let line = line.unwrap_or_else(|| self.doc().map(|d| d.buf.line_of(d.caret)).unwrap_or(0));
        // La de esa línea, o la última que empieza antes.
        let Some(t) = list.iter().rev().find(|t| t.line <= line).cloned() else {
            self.say(tr("No hay ninguna prueba aquí").into_owned(), true);
            return;
        };
        self.start_tests(path, vec![t.name.clone()], format!("{} {}", tr("Prueba"), t.name), t.cmd, ctx);
    }

    /// Todas las pruebas del fichero activo.
    pub fn run_file_tests(&mut self, ctx: &egui::Context) {
        let list = self.doc_tests();
        let Some(path) = self.doc().and_then(|d| d.path.clone()) else { return };
        let Some(all) = self.tests.cache.as_ref().and_then(|c| c.3.clone()) else {
            self.say(tr("Este fichero no tiene pruebas").into_owned(), true);
            return;
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.start_tests(path, list.into_iter().map(|t| t.name).collect(), format!("{} {name}", tr("Pruebas de")), all, ctx);
    }

    fn start_tests(&mut self, path: PathBuf, names: Vec<String>, title: String, cmd: String, ctx: &egui::Context) {
        for n in &names {
            self.tests.results.insert((path.clone(), n.clone()), None);
        }
        self.run_task(title, cmd, ctx);
        self.tests.running = Some((path, names));
    }

    /// Al acabar la tarea: lo que ha salido de cada prueba.
    pub fn tests_finished(&mut self, code: Option<i32>) {
        let Some((path, names)) = self.tests.running.take() else { return };
        let found = parse_results(&self.output.lines);
        for n in &names {
            let r = found.iter().find(|(f, _)| f == n || f.ends_with(&format!("::{n}"))).map(|x| x.1);
            // Sin línea propia en la salida: lo dice el código (si era solo una).
            let r = r.or_else(|| (names.len() == 1).then_some(code == Some(0)));
            match r {
                Some(ok) => {
                    self.tests.results.insert((path.clone(), n.clone()), Some(ok));
                }
                None => {
                    self.tests.results.remove(&(path.clone(), n.clone()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tests() {
        let root = Path::new("/p");
        let py = "import pytest\n\ndef test_uno():\n    pass\n\nclass TestCosa:\n    def test_dos(self):\n        pass\n\ndef ayuda():\n    pass\n";
        let (t, all) = find(Path::new("/p/test_x.py"), py, root);
        assert_eq!(t.iter().map(|x| (x.line, x.name.as_str())).collect::<Vec<_>>(), vec![(2, "test_uno"), (6, "TestCosa::test_dos")]);
        assert!(all.unwrap().contains("pytest -v"));
        let go = "package x\nfunc TestA(t *testing.T) {}\nfunc helper() {}\nfunc TestB(t *testing.T) {}\n";
        let (t, all) = find(Path::new("/p/x_test.go"), go, root);
        assert_eq!(t.len(), 2);
        assert!(all.unwrap().contains("^(TestA|TestB)$"));
        let js = "import test from 'node:test';\ntest('suma bien', () => {});\n  it(\"resta\", () => {});\n";
        let (t, _) = find(Path::new("/p/a.test.js"), js, root);
        assert_eq!(t.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["suma bien", "resta"]);
        let out: Vec<String> = ["test tags::tests::finds_partners ... ok", "test a::b ... FAILED", "--- FAIL: TestB (0.00s)", "x_test.py::TestCosa::test_dos PASSED   [ 50%]", "✖ falla a propósito (0.9ms)", "  ✓ suma (2 ms)"].iter().map(|s| s.to_string()).collect();
        let r = parse_results(&out);
        assert!(r.contains(&("tags::tests::finds_partners".into(), true)));
        assert!(r.contains(&("a::b".into(), false)));
        assert!(r.contains(&("TestB".into(), false)));
        assert!(r.contains(&("TestCosa::test_dos".into(), true)));
        assert!(r.contains(&("falla a propósito".into(), false)));
        assert!(r.contains(&("suma".into(), true)));
    }

    #[test]
    fn rust_paths() {
        let dir = std::env::temp_dir().join(format!("cid-tr-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        let src = "fn a() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn uno() {\n        assert!(true);\n    }\n}\n";
        let (t, all) = find(&dir.join("src/tags.rs"), src, &dir);
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].line, t[0].name.as_str()), (6, "tags::tests::uno"));
        assert!(all.unwrap().ends_with("cargo test 'tags::'"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
