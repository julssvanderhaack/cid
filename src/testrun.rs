//! Ejecutar las pruebas desde el editor: cada prueba del fichero lleva un ▶
//! al final de su línea (Rust `#[test]`, pytest `def test_…`, Go
//! `func TestX`, y `test(…)` / `it(…)` de JavaScript y TypeScript); al
//! acabar, se queda con ✓ o ✗. En Ada, las de AUnit (`Register_Routine`,
//! `Test_Caller.Create`): se ejecuta el programa de pruebas del proyecto
//! `.gpr` y se lee lo que dice de cada una («OK …», «FAIL …»). También «las pruebas del fichero», el panel
//! de las del proyecto entero (testpanel.rs) y crear las pruebas de un fichero.

use crate::app::App;
use crate::i18n::tr;
use crate::run::{q, CD};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver};
use std::path::{Path, PathBuf};

/// Una prueba: su línea, el nombre con el que sale en la salida y la orden.
#[derive(Clone, Debug, PartialEq)]
pub struct TestItem {
    pub line: usize,
    pub name: String,
    pub cmd: String,
}

/// Las pruebas de un fichero del proyecto y la orden para todas ellas.
#[derive(Clone, Debug)]
pub struct FileTests {
    pub path: PathBuf,
    pub items: Vec<TestItem>,
    pub all: Option<String>,
}

#[derive(Default)]
pub struct Tests {
    /// Las del documento activo: (doc, versión, pruebas, la orden de todo el fichero).
    cache: Option<(u64, u64, Vec<TestItem>, Option<String>)>,
    /// Lo que salió: (fichero, nombre) → bien o mal; `None` mientras corre.
    pub results: HashMap<(PathBuf, String), Option<bool>>,
    /// Lo que se está probando (fichero, nombre), para leer la salida al acabar.
    pub running: Option<Vec<(PathBuf, String)>>,
    /// Las de todo el proyecto (el panel Pruebas), de qué carpeta, y la búsqueda en marcha.
    pub project: Vec<FileTests>,
    pub scanned: Option<PathBuf>,
    pub scan_rx: Option<Receiver<(Vec<FileTests>, Vec<PathBuf>)>>,
    /// Los proyectos de Ada (`.gpr`) de la carpeta, para la cobertura.
    pub gprs: Vec<PathBuf>,
    /// Los ficheros plegados en el panel, y lo que se filtra.
    pub collapsed: HashSet<PathBuf>,
    pub filter: String,
}

/// ¿Puede tener pruebas? (Para no leer todo el proyecto.)
fn may_have_tests(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "rs" | "py" | "adb" => true,
        "go" => name.ends_with("_test.go"),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "mts" => name.contains(".test.") || name.contains(".spec."),
        _ => false,
    }
}

/// Las pruebas de todo el proyecto, por fichero (ordenados por ruta), y sus
/// proyectos de Ada.
pub fn scan_project(root: &Path) -> (Vec<FileTests>, Vec<PathBuf>) {
    let all = crate::index::project_files(root);
    let gprs = crate::ada::project_gprs(&all);
    let mut files: Vec<PathBuf> = all.into_iter().filter(|p| may_have_tests(p)).collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let (items, all) = find(&path, &text, root);
        if !items.is_empty() {
            out.push(FileTests { path, items, all });
        }
    }
    (out, gprs)
}

/// Varias órdenes, una tras otra pase lo que pase con la anterior; con `sh`,
/// el resultado es un fallo si ha fallado cualquiera (con `cmd`, el de la última).
fn chain(cmds: &[String]) -> String {
    if cmds.len() == 1 {
        cmds[0].clone()
    } else if cfg!(windows) {
        cmds.join(" & ")
    } else {
        format!("f=0; {}; exit $f", cmds.iter().map(|c| format!("{{ {c}; }} || f=1")).collect::<Vec<_>>().join("; "))
    }
}

/// La orden para todas las pruebas: una vez `cargo test` por cada crate y,
/// de lo demás, la de cada fichero.
pub fn all_command(files: &[FileTests]) -> Option<String> {
    let mut cmds: Vec<String> = Vec::new();
    let mut crates: Vec<PathBuf> = Vec::new();
    for f in files {
        if f.path.extension().is_some_and(|e| e == "rs") {
            if let Some(c) = f.path.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file()) {
                if !crates.iter().any(|x| x == c) {
                    crates.push(c.to_path_buf());
                    cmds.push(format!("{CD} {} && cargo test", q(c)));
                }
            }
        } else if let Some(all) = &f.all {
            if !cmds.contains(all) {
                cmds.push(all.clone());
            }
        }
    }
    (!cmds.is_empty()).then(|| chain(&cmds))
}

/// Las pruebas de un fichero nuevo para el de `path` (o, en Rust, lo que se
/// añade al final del propio fichero): (fichero, texto). `None` si no se sabe.
pub fn skeleton(path: &Path, text: &str) -> Option<(PathBuf, String)> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("."));
    match ext.as_str() {
        "rs" => Some((path.to_path_buf(), "\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn funciona() {\n        $0assert_eq!(2 + 2, 4);\n    }\n}\n".into())),
        "py" => {
            let module = stem.trim_start_matches("test_").to_string();
            Some((dir.join(format!("test_{module}.py")), format!("import pytest\n\nfrom {module} import *\n\n\ndef test_funciona():\n    assert 1 + 1 == 2\n")))
        }
        "go" => {
            let package = text.lines().find_map(|l| l.trim().strip_prefix("package ").map(|p| p.trim().to_string())).unwrap_or_else(|| "main".into());
            Some((dir.join(format!("{stem}_test.go")), format!("package {package}\n\nimport \"testing\"\n\nfunc TestFunciona(t *testing.T) {{\n\tif 1+1 != 2 {{\n\t\tt.Fatal(\"1 + 1 no da 2\")\n\t}}\n}}\n")))
        }
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "mts" => {
            let pkg = path.ancestors().skip(1).find(|d| d.join("package.json").is_file()).and_then(|d| std::fs::read_to_string(d.join("package.json")).ok()).unwrap_or_default();
            let module = ext != "cjs" && (ext != "js" || pkg.contains("\"module\""));
            let import = format!("./{}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            let body = if pkg.contains("\"vitest\"") {
                format!("import {{ test, expect }} from 'vitest';\nimport * as m from '{import}';\n\ntest('funciona', () => {{\n  expect(1 + 1).toBe(2);\n}});\n")
            } else if pkg.contains("\"jest\"") {
                format!("const m = require('{import}');\n\ntest('funciona', () => {{\n  expect(1 + 1).toBe(2);\n}});\n")
            } else if module {
                format!("import {{ test }} from 'node:test';\nimport assert from 'node:assert/strict';\nimport * as m from '{import}';\n\ntest('funciona', () => {{\n  assert.equal(1 + 1, 2);\n}});\n")
            } else {
                format!("const {{ test }} = require('node:test');\nconst assert = require('node:assert/strict');\nconst m = require('{import}');\n\ntest('funciona', () => {{\n  assert.equal(1 + 1, 2);\n}});\n")
            };
            Some((dir.join(format!("{stem}.test.{ext}")), body))
        }
        _ => None,
    }
}

use crate::fsutil::have;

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
                        out.push(TestItem { line: i, cmd: format!("{CD} {} && cargo test {} -- --exact", q(cargo), q(&full)), name: full });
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
            let all = if base.is_empty() { format!("{CD} {} && cargo test", q(cargo)) } else { format!("{CD} {} && cargo test {}", q(cargo), q(format!("{base}::"))) };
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
                    out.push(TestItem { line: i, cmd: format!("{CD} {} && {py} -m pytest -v {}", q(dir), q(format!("{}::{id}", path.display()))), name: id });
                }
            }
            (out, Some(format!("{CD} {} && {py} -m pytest -v {file}", q(dir))))
        }
        "go" => {
            if !path.to_string_lossy().ends_with("_test.go") {
                return (vec![], None);
            }
            for (i, l) in lines.iter().enumerate() {
                if let Some(f) = ident_after(l, "func ").filter(|f| f.starts_with("Test") && l.contains("*testing.T")) {
                    out.push(TestItem { line: i, cmd: format!("{CD} {} && go test -v -run {} .", q(dir), q(format!("^{f}$"))), name: f });
                }
            }
            let names: Vec<&str> = out.iter().map(|t| t.name.as_str()).collect();
            let all = (!names.is_empty()).then(|| format!("{CD} {} && go test -v -run {} .", q(dir), q(format!("^({})$", names.join("|")))));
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
                    format!("{CD} {} && npx vitest run {f}{t}", q(&at))
                } else if pkg_text.contains("\"jest\"") {
                    format!("{CD} {} && npx jest {f}{t}", q(&at))
                } else {
                    let p = filter.map(|n| format!(" --test-name-pattern={}", q(regex::escape(n)))).unwrap_or_default();
                    format!("{CD} {} && node --test{p} {f}", q(&at))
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
        "adb" => {
            if !(text.contains("Register_Routine") || text.contains("Test_Caller")) {
                return (vec![], None);
            }
            let Some(g) = crate::ada::find_gpr(path, root) else { return (vec![], None) };
            let Some(cmd) = crate::ada::build_and_run_all(&g) else { return (vec![], None) };
            let line_of = |byte: usize| text[..byte].matches('\n').count();
            // La línea de la prueba: donde está su procedimiento, o donde se registra.
            let proc_line = |routine: &str, at: usize| -> usize {
                let short = routine.rsplit('.').next().unwrap_or(routine);
                regex::Regex::new(&format!(r"(?im)^[ \t]*procedure[ \t]+{}\b", regex::escape(short)))
                    .ok()
                    .and_then(|re| re.find(text))
                    .map(|m| line_of(m.start()))
                    .unwrap_or_else(|| line_of(at))
            };
            let acc = r"'(?:Unrestricted_|Unchecked_)?Access";
            let reg = regex::Regex::new(&format!(r#"(?is)Register_Routine\s*\(\s*[\w.]+\s*,\s*([\w.]+){acc}\s*,\s*"([^"]*)""#)).unwrap();
            for c in reg.captures_iter(text) {
                out.push(TestItem { line: proc_line(&c[1], c.get(0).unwrap().start()), name: c[2].to_string(), cmd: cmd.clone() });
            }
            let caller = regex::Regex::new(&format!(r#"(?is)\bCreate\s*\(\s*"([^"]*)"\s*,\s*([\w.]+){acc}"#)).unwrap();
            for c in caller.captures_iter(text) {
                out.push(TestItem { line: proc_line(&c[2], c.get(0).unwrap().start()), name: c[1].to_string(), cmd: cmd.clone() });
            }
            out.sort_by_key(|t| t.line);
            let all = (!out.is_empty()).then_some(cmd);
            (out, all)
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
        // AUnit: «OK Caso : Prueba», «FAIL Caso : Prueba», «ERROR …».
        for (k, ok) in [("OK ", true), ("FAIL ", false), ("ERROR ", false)] {
            if let Some(rest) = l.strip_prefix(k) {
                out.push((rest.trim().to_string(), ok));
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

    /// La orden de todas las del documento activo (tras `doc_tests`).
    pub fn tests_cache_all(&self) -> Option<String> {
        self.tests.cache.as_ref().and_then(|c| c.3.clone())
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
        self.start_tests(vec![(path, t.name.clone())], format!("{} {}", tr("Prueba"), t.name), t.cmd, ctx);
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
        self.start_tests(list.into_iter().map(|t| (path.clone(), t.name)).collect(), format!("{} {name}", tr("Pruebas de")), all, ctx);
    }

    pub fn start_tests(&mut self, which: Vec<(PathBuf, String)>, title: String, cmd: String, ctx: &egui::Context) {
        for k in &which {
            self.tests.results.insert(k.clone(), None);
        }
        self.run_task(title, cmd, ctx);
        self.tests.running = Some(which);
    }

    /// Al acabar la tarea: lo que ha salido de cada prueba.
    pub fn tests_finished(&mut self, code: Option<i32>) {
        let Some(which) = self.tests.running.take() else { return };
        let found = parse_results(&self.output.lines);
        let single = which.len() == 1;
        for (path, n) in which {
            let r = found.iter().find(|(f, _)| *f == n || f.ends_with(&format!("::{n}")) || f.ends_with(&format!(" : {n}"))).map(|x| x.1);
            // Sin línea propia en la salida: lo dice el código (si era solo una).
            let r = r.or_else(|| single.then_some(code == Some(0)));
            match r {
                Some(ok) => {
                    self.tests.results.insert((path, n), Some(ok));
                }
                None => {
                    self.tests.results.remove(&(path, n));
                }
            }
        }
    }

    /// Vuelve a buscar las pruebas del proyecto (en otro hilo).
    pub fn rescan_tests(&mut self, ctx: &egui::Context) {
        let root = self.root.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan_project(&root));
            ctx.request_repaint();
        });
        self.tests.scan_rx = Some(rx);
        self.tests.scanned = Some(self.root.clone());
    }

    /// Todas las pruebas del proyecto.
    pub fn run_all_tests(&mut self, ctx: &egui::Context) {
        let Some(cmd) = all_command(&self.tests.project) else {
            self.say(tr("No se han encontrado pruebas en el proyecto").into_owned(), true);
            return;
        };
        let which = self.tests.project.iter().flat_map(|f| f.items.iter().map(|t| (f.path.clone(), t.name.clone()))).collect();
        self.start_tests(which, tr("Todas las pruebas").into_owned(), cmd, ctx);
    }

    /// Otra vez las que fallaron la última vez.
    pub fn run_failed_tests(&mut self, ctx: &egui::Context) {
        let mut which = Vec::new();
        let mut cmds: Vec<String> = Vec::new();
        for f in &self.tests.project {
            for t in &f.items {
                if self.tests.results.get(&(f.path.clone(), t.name.clone())) == Some(&Some(false)) {
                    which.push((f.path.clone(), t.name.clone()));
                    cmds.push(t.cmd.clone());
                }
            }
        }
        if which.is_empty() {
            self.say(tr("No ha fallado ninguna prueba").into_owned(), false);
            return;
        }
        self.start_tests(which, tr("Las pruebas que fallaron").into_owned(), chain(&cmds), ctx);
    }

    /// Una prueba del panel (o todas las de un fichero, sin nombre).
    pub fn run_test_in(&mut self, path: PathBuf, name: Option<String>, ctx: &egui::Context) {
        let Some(f) = self.tests.project.iter().find(|f| f.path == path).cloned() else { return };
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match name {
            Some(n) => {
                if let Some(t) = f.items.iter().find(|t| t.name == n) {
                    self.start_tests(vec![(path.clone(), n.clone())], format!("{} {n}", tr("Prueba")), t.cmd.clone(), ctx);
                }
            }
            None => {
                if let Some(all) = f.all.clone() {
                    self.start_tests(f.items.iter().map(|t| (path.clone(), t.name.clone())).collect(), format!("{} {file}", tr("Pruebas de")), all, ctx);
                }
            }
        }
    }

    /// Crea las pruebas del fichero activo: en Rust, un `mod tests` al final;
    /// en los demás, el fichero de pruebas de al lado (si ya está, lo abre).
    pub fn new_tests(&mut self) {
        let Some(d) = self.doc() else { return };
        let Some(path) = d.path.clone() else {
            self.say(tr("Guarda antes el fichero").into_owned(), true);
            return;
        };
        let text = d.buf.text();
        let Some((file, body)) = skeleton(&path, &text) else {
            self.say(tr("No sé crear pruebas para este lenguaje (sí para Rust, Python, Go, JavaScript y TypeScript)").into_owned(), true);
            return;
        };
        if file == path {
            if text.contains("#[cfg(test)]") {
                if let Some(l) = text.lines().position(|l| l.contains("#[cfg(test)]")) {
                    self.edit(|d| {
                        d.goto_line(l);
                        d.center = true;
                    });
                }
                return;
            }
            self.edit(|d| {
                let end = d.buf.len_chars();
                d.set_caret(end, false);
                d.insert_snippet(&body);
                d.center = true;
            });
        } else {
            if !file.exists() && std::fs::write(&file, body).is_err() {
                self.say(format!("{} {}", tr("No se pudo crear"), file.display()), true);
                return;
            }
            self.open_path(&file);
        }
        self.tests.scanned = None;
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
        let aunit: Vec<String> = ["OK Pilas : Meter y sacar", "FAIL Pilas : Pila vacía", "    se esperaba 0"].iter().map(|s| s.to_string()).collect();
        let r = parse_results(&aunit);
        assert_eq!(r, vec![("Pilas : Meter y sacar".into(), true), ("Pilas : Pila vacía".into(), false)]);
    }

    #[test]
    fn pruebas_de_aunit() {
        let dir = std::env::temp_dir().join(format!("cid-aunit-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join("tests/pruebas.gpr"), "project Pruebas is\n   for Main use (\"probar.adb\");\n   for Exec_Dir use \"bin\";\nend Pruebas;\n").unwrap();
        let src = "package body Pila_Pruebas is\n   procedure Meter (T : in out Test_Case'Class) is\n   begin\n      null;\n   end Meter;\n\n   procedure Register_Tests (T : in out Caso) is\n   begin\n      Register_Routine (T, Meter'Access, \"Meter y sacar\");\n      Registration.Register_Routine\n        (T, Vacia'Unrestricted_Access, \"Pila vacía\");\n   end Register_Tests;\nend Pila_Pruebas;\n";
        let (t, all) = find(&dir.join("tests/pila_pruebas.adb"), src, &dir);
        assert_eq!(t.iter().map(|x| (x.line, x.name.as_str())).collect::<Vec<_>>(), vec![(1, "Meter y sacar"), (9, "Pila vacía")]);
        let all = all.unwrap();
        // En Windows, «bin\probar.exe».
        assert!(all.contains("bin/probar") || all.contains("bin\\probar.exe"), "{all}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn esqueletos() {
        let (f, b) = skeleton(Path::new("/p/src/calc.py"), "").unwrap();
        assert_eq!(f, Path::new("/p/src/test_calc.py"));
        assert!(b.contains("from calc import") && b.contains("def test_funciona"));
        let (f, b) = skeleton(Path::new("/p/suma.go"), "// x\npackage cuentas\n").unwrap();
        assert_eq!(f, Path::new("/p/suma_test.go"));
        assert!(b.starts_with("package cuentas\n") && b.contains("func TestFunciona(t *testing.T)"));
        let (f, b) = skeleton(Path::new("/p/a.mjs"), "").unwrap();
        assert_eq!(f, Path::new("/p/a.test.mjs"));
        assert!(b.contains("from 'node:test'"));
        let (f, b) = skeleton(Path::new("/p/src/lib.rs"), "").unwrap();
        assert_eq!(f, Path::new("/p/src/lib.rs"));
        assert!(b.contains("mod tests") && b.contains("#[test]"));
        assert!(skeleton(Path::new("/p/x.txt"), "").is_none());
        // Todas: un cargo test por crate y la orden de cada fichero de lo demás.
        let fs = vec![
            FileTests { path: "/no/existe/a.py".into(), items: vec![], all: Some("A".into()) },
            FileTests { path: "/no/existe/b.py".into(), items: vec![], all: Some("A".into()) },
            FileTests { path: "/no/existe/c.go".into(), items: vec![], all: Some("C".into()) },
        ];
        assert_eq!(all_command(&fs).unwrap(), chain(&["A".into(), "C".into()]));
        #[cfg(unix)]
        {
            // Si falla cualquiera, falla todo; y siguen las demás.
            let run = |c: &str| std::process::Command::new("sh").arg("-c").arg(c).output().unwrap();
            let o = run(&chain(&["false".into(), "echo sigue".into()]));
            assert!(!o.status.success() && String::from_utf8_lossy(&o.stdout).contains("sigue"));
            assert!(run(&chain(&["true".into(), "true".into()])).status.success());
        }
        assert!(all_command(&[]).is_none());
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
        assert!(all.unwrap().ends_with(&format!("cargo test {}", q("tags::"))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
