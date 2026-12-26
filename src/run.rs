//! Ejecutar, compilar y depurar el fichero activo, según su lenguaje: los
//! scripts (bash, Python, Node, Perl, Ruby, Lua… o lo que diga su `#!`) se
//! ejecutan en una terminal de abajo; Python se depura en el panel
//! «Depurar» (con debugpy: pila, variables y consola) y los demás con su
//! depurador en la terminal (bashdb o `bash -x`, `perl -d`…). Los compilados
//! (C, C++, Ada, Fortran, Go, Rust, Zig, Pascal) se compilan en la pestaña
//! «Salida» (con los errores pulsables) y luego se ejecutan en la terminal o
//! se depuran con gdb en el panel «Depurar».

use crate::app::{Action, App, Focus};
use crate::dialogs::{Menu, MenuItem};
use crate::i18n::tr;
use crate::terminal::TermPane;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunKind {
    /// Ctrl+F5: ejecutar el script, o compilar y ejecutar.
    Primary,
    /// Ctrl+Shift+F5: depurar el script, o compilar y depurar.
    PrimaryDebug,
    Run,
    RunOutput,
    Debug,
    Build,
    BuildRun,
    BuildDebug,
}

pub struct Plan {
    /// Donde se ejecuta todo (la carpeta del fichero, o la del proyecto con Cargo).
    pub dir: PathBuf,
    pub script: bool,
    /// La herramienta, para los menús («gcc», «python3»…).
    pub tool: String,
    pub run: Option<String>,
    pub debug: Option<(String, String)>,
    /// Python con debugpy: se depura en el panel, no en la terminal.
    pub dap: Option<PathBuf>,
    pub build: Option<String>,
    /// Lo que sale de compilar, para depurarlo con gdb.
    pub binary: Option<PathBuf>,
}

/// Cambiar de carpeta en una orden (en Windows, también de unidad).
pub const CD: &str = if cfg!(windows) { "cd /d" } else { "cd" };

/// Entre comillas, para la shell (sh; en Windows, cmd).
#[cfg(not(windows))]
pub fn q(p: impl AsRef<std::ffi::OsStr>) -> String {
    format!("'{}'", p.as_ref().to_string_lossy().replace('\'', "'\\''"))
}

#[cfg(windows)]
pub fn q(p: impl AsRef<std::ffi::OsStr>) -> String {
    format!("\"{}\"", p.as_ref().to_string_lossy().replace('"', ""))
}

use crate::fsutil::have;

/// El intérprete de la primera línea (`#!/usr/bin/env python3` → «/usr/bin/env python3»).
fn shebang(path: &Path) -> Option<String> {
    // Solo el principio: esto se mira en cada fotograma, y el fichero puede ser enorme.
    use std::io::Read;
    let mut head = [0u8; 256];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head[..n]);
    let first = text.lines().next()?;
    first.strip_prefix("#!").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Cómo se ejecuta, compila y depura un fichero. `root` es la carpeta del proyecto.
pub fn plan(path: &Path, root: &Path) -> Option<Plan> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let dir = path.parent()?.to_path_buf();
    let file = q(path.file_name()?);
    let stem_path = path.with_extension("");
    let stem = q(stem_path.file_name()?);
    let script = |tool: &str, run: String, debug: Option<(String, String)>| {
        Some(Plan { dir: dir.clone(), script: true, tool: tool.to_string(), run: Some(run), debug, dap: None, build: None, binary: None })
    };
    let compiled = |tool: &str, build: String| {
        let run = if cfg!(windows) { stem.clone() } else { format!("./{stem}") };
        Some(Plan { dir: dir.clone(), script: false, tool: tool.to_string(), run: Some(run), debug: None, dap: None, build: Some(build), binary: Some(stem_path.clone()) })
    };
    match ext.as_str() {
        "sh" | "bash" => {
            let dbg = if have("bashdb") { ("bashdb".to_string(), format!("bashdb {file}")) } else { ("bash -x".to_string(), format!("bash -x {file}")) };
            script("bash", format!("bash {file}"), Some(dbg))
        }
        "zsh" => script("zsh", format!("zsh {file}"), Some(("zsh -x".into(), format!("zsh -x {file}")))),
        "fish" => script("fish", format!("fish {file}"), None),
        "py" | "pyw" => {
            let env = crate::pyenv::of(&dir, root);
            let py = &env.cmd;
            let tool = if env.own { ".venv" } else { py };
            let mut p = script(tool, format!("{py} {file}"), Some(("pdb".into(), format!("{py} -m pdb {file}"))))?;
            if env.has("debugpy") {
                p.debug = Some(("debugpy".into(), String::new()));
                p.dap = Some(path.to_path_buf());
            }
            Some(p)
        }
        "js" | "mjs" | "cjs" => {
            let mut p = script("node", format!("node {file}"), Some(("node inspect".into(), format!("node inspect {file}"))))?;
            // Con js-debug, en el panel «Depurar» como Python.
            if crate::debug::js_debug().is_some() {
                p.debug = Some(("js-debug".into(), String::new()));
                p.dap = Some(path.to_path_buf());
            }
            Some(p)
        }
        "ts" if have("deno") => script("deno", format!("deno run {file}"), None),
        "pl" => script("perl", format!("perl {file}"), Some(("perl -d".into(), format!("perl -d {file}")))),
        "rb" => script("ruby", format!("ruby {file}"), have("rdbg").then(|| ("rdbg".into(), format!("rdbg {file}")))),
        "lua" => script("lua", format!("lua {file}"), None),
        "php" => script("php", format!("php {file}"), None),
        "r" => script("Rscript", format!("Rscript {file}"), None),
        "c" => compiled("gcc", format!("gcc -g -O0 -Wall -o {stem} {file} -lm")),
        "cpp" | "cc" | "cxx" | "c++" => compiled("g++", format!("g++ -std=c++20 -g -O0 -Wall -o {stem} {file}")),
        "adb" | "ads" if crate::ada::find_gpr(path, root).is_some() => {
            let g = crate::ada::find_gpr(path, root)?;
            let tool = crate::ada::tool(&g);
            let build = crate::ada::build_cmd(&g);
            let main = crate::ada::main_for(&g, path);
            let run = main.as_ref().map(|m| match tool {
                crate::ada::Tool::Alire => format!("alr run {}", q(Path::new(m).file_stem().unwrap_or_default())),
                _ => crate::ada::run_cmd(&g, m),
            });
            let binary = main.as_ref().map(|m| crate::ada::exe(&g, m));
            let tool = format!("{} {}", tool.name(), g.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            Some(Plan { dir: g.dir.clone(), script: false, tool, run, debug: None, dap: None, build: build.or_else(|| Some(format!("gnatmake -gnatc {file}"))), binary })
        }
        "adb" => compiled("gnatmake", format!("gnatmake -g -o {stem} {file}")),
        // Una especificación de Ada no se ejecuta: solo se comprueba.
        "ads" => Some(Plan { dir: dir.clone(), script: false, tool: "gnatmake".into(), run: None, debug: None, dap: None, build: Some(format!("gnatmake -gnatc {file}")), binary: None }),
        "f" | "for" | "f90" | "f95" | "f03" | "f08" => compiled("gfortran", format!("gfortran -g -O0 -Wall -o {stem} {file}")),
        "go" if cfg!(windows) => compiled("go", format!("go build -gcflags=all=\"-N -l\" -o {stem}.exe {file}")),
        "go" => compiled("go", format!("go build -gcflags=all='-N -l' -o {stem} {file}")),
        "zig" => compiled("zig", format!("zig build-exe -femit-bin={stem} {file}")),
        "pas" | "pp" => compiled("fpc", format!("fpc -g {file}")),
        "rs" => {
            // Dentro de un proyecto de Cargo, el proyecto entero.
            let cargo = path.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file() && d.starts_with(root)).map(Path::to_path_buf);
            match cargo {
                Some(c) => {
                    let name = std::fs::read_to_string(c.join("Cargo.toml"))
                        .ok()
                        .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("name").map(|r| r.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string())));
                    Some(Plan { dir: c.clone(), script: false, tool: "cargo".into(), run: Some("cargo run".into()), debug: None, dap: None, build: Some("cargo build".into()), binary: name.map(|n| c.join("target/debug").join(n)) })
                }
                None => compiled("rustc", format!("rustc -g -o {stem} {file}")),
            }
        }
        _ => {
            // Sin extensión conocida: lo que diga su «#!».
            let interp = shebang(path)?;
            if interp.contains("python") && crate::pyenv::of(&dir, root).has("debugpy") {
                let tool = interp.rsplit(['/', ' ']).next().unwrap_or("").to_string();
                let mut p = script(&tool, format!("{interp} {file}"), Some(("debugpy".into(), String::new())))?;
                p.dap = Some(path.to_path_buf());
                return Some(p);
            }
            let dbg = interp.contains("python").then(|| ("pdb".to_string(), format!("{interp} -m pdb {file}")));
            let tool = interp.rsplit(['/', ' ']).next().unwrap_or("").to_string();
            script(&tool, format!("{interp} {file}"), dbg)
        }
    }
}

/// Los demás ficheros de C o C++ que hacen falta para compilar `path`: por cada
/// cabecera del proyecto que incluye (y las que incluyan estas), el que la
/// cumple. Y las carpetas de las cabeceras que no están junto a quien las pide.
/// Lee ficheros: solo al compilar, no en cada fotograma.
fn siblings(path: &Path, root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    use std::sync::LazyLock;
    static INCLUDE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"(?m)^[ \t]*#[ \t]*include[ \t]*"([^"\n]+)""#).unwrap());
    static MAIN: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?m)^[\w \t:<>*]*\bmain[ \t]*\(").unwrap());
    let read = |p: &Path| std::fs::metadata(p).ok().filter(|m| m.is_file() && m.len() < 4_000_000).and_then(|_| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
    let tidy = |p: PathBuf| p.canonicalize().unwrap_or(p);
    let c = path.extension().is_some_and(|e| e == "c");
    let exts: &[&str] = if c { &["c"] } else { &["cpp", "cc", "cxx", "c++", "C"] };
    let first = tidy(path.to_path_buf());
    let mut seen = std::collections::HashSet::from([first.clone()]);
    let mut todo = vec![path.to_path_buf()];
    let (mut srcs, mut dirs): (Vec<PathBuf>, Vec<PathBuf>) = (vec![], vec![]);
    while let Some(f) = todo.pop() {
        let (Some(text), Some(dir)) = (read(&f), f.parent()) else { continue };
        for inc in INCLUDE.captures_iter(&text) {
            let near = [dir.to_path_buf(), dir.join("include"), dir.join("../include"), root.join("include"), root.join("src"), root.to_path_buf()];
            let Some((at, h)) = near.iter().enumerate().map(|(i, d)| (i, d.join(&inc[1]))).find(|(_, h)| h.is_file()) else { continue };
            if at > 0 && !dirs.contains(&near[at]) {
                dirs.push(near[at].clone());
            }
            if seen.len() > 300 || !seen.insert(tidy(h.clone())) {
                continue;
            }
            todo.push(h.clone());
            let Some(stem) = h.file_stem() else { continue };
            let homes = [h.parent().unwrap_or(dir).to_path_buf(), path.parent().unwrap_or(dir).to_path_buf(), root.join("src")];
            let source = homes.iter().flat_map(|d| exts.iter().map(move |e| (d, e))).map(|(d, e)| d.join(stem).with_extension(e)).find(|p| p.is_file());
            // El que tiene su propio `main` es otro programa.
            if let Some(s) = source.filter(|s| !read(s).is_some_and(|t| MAIN.is_match(&t))) {
                if seen.insert(tidy(s.clone())) {
                    srcs.push(s.clone());
                    todo.push(s);
                }
            }
        }
    }
    (srcs, dirs)
}

/// La orden de compilar un fichero de C o C++, con los demás que necesita.
fn with_siblings(build: &str, path: &Path, root: &Path) -> String {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return build.to_string() };
    let (srcs, dirs) = siblings(path, root);
    let rel = |p: &PathBuf| q(p.strip_prefix(dir).unwrap_or(p));
    let mut all = q(name);
    for s in &srcs {
        all.push(' ');
        all.push_str(&rel(s));
    }
    for d in &dirs {
        all.push_str(&format!(" -I {}", rel(d)));
    }
    let file = q(name);
    // El nombre del fichero es lo último, salvo las bibliotecas.
    match build.rfind(&file) {
        Some(i) => format!("{}{all}{}", &build[..i], &build[i + file.len()..]),
        None => build.to_string(),
    }
}

/// Cómo se lanza `cmd` en una terminal para que al acabar diga con qué código
/// (ver `turn::ended`) y luego quede una shell o, sin ella, nada que escuche.
#[cfg(not(windows))]
pub fn in_terminal(cmd: &str, shell: bool) -> (String, Vec<String>) {
    let done = tr("terminado, código");
    // (sin shell, Ctrl+C para el programa y aún se dice con qué código)
    let (before, after) = if shell { ("", "exec \"${SHELL:-bash}\"") } else { ("trap ':' INT; ", "stty -echo 2>/dev/null; exec cat >/dev/null") };
    ("bash".to_string(), vec!["-c".to_string(), format!("{before}{cmd}; c=$?; printf '\\n\\033[2m── {done} %s ──\\033[0m\\n' \"$c\"; {after}")])
}

#[cfg(windows)]
pub fn in_terminal(cmd: &str, shell: bool) -> (String, Vec<String>) {
    let done = tr("terminado, código");
    let after = if shell { "" } else { " & for /L %i in (0,0,1) do @pause >nul" };
    // Con /V el código de salida se lee al acabar (`!errorlevel!`), no al leer la línea.
    ("cmd".to_string(), vec!["/V:ON".to_string(), "/S".to_string(), "/K".to_string(), format!("\"chcp 65001 >nul & {cmd} & echo. & echo ── {done} !errorlevel! ──{after}\"")])
}

impl App {
    /// El plan del fichero activo (solo ficheros locales, de texto y guardados alguna vez).
    pub fn run_plan(&self) -> Option<Plan> {
        let d = self.doc()?;
        if d.is_media() || d.remote.is_some() || d.diff.is_some() {
            return None;
        }
        plan(d.path.as_ref()?, &self.root)
    }

    /// El menú del botón «Ejecutar» / «Compilar».
    pub fn run_menu(&self, at: egui::Pos2) -> Option<Menu> {
        let p = self.run_plan()?;
        let mut items = Vec::new();
        if p.script {
            items.push(MenuItem::new(&format!("{} ({})", tr("Ejecutar"), p.tool), "Ctrl+F5", Action::RunFile(RunKind::Run)));
            items.push(MenuItem::new("Ejecutar en «Salida»", "", Action::RunFile(RunKind::RunOutput)));
            if let Some((name, _)) = &p.debug {
                items.push(MenuItem::new(&format!("{} ({name})", tr("Depurar")), "Ctrl+Shift+F5", Action::RunFile(RunKind::Debug)).sep());
            }
        } else {
            items.push(MenuItem::new(&format!("{} ({})", tr("Compilar"), p.tool), "", Action::RunFile(RunKind::Build)));
            if p.run.is_some() {
                items.push(MenuItem::new("Compilar y ejecutar", "Ctrl+F5", Action::RunFile(RunKind::BuildRun)));
            }
            if p.binary.is_some() {
                items.push(MenuItem::new("Compilar y depurar", "Ctrl+Shift+F5", Action::RunFile(RunKind::BuildDebug)).sep());
                items.push(MenuItem::new("Depurar con argumentos…", "", Action::AskDebug));
            }
        }
        // Los lanzadores de .vscode/launch.json.
        let file = self.doc().and_then(|d| d.path.clone());
        for (i, l) in crate::launch::launches(&self.root, file.as_deref()).into_iter().enumerate() {
            let item = MenuItem::new(&format!("{} {}", tr("Depurar:"), l.cfg.name), "", Action::DebugWith(Box::new(l.cfg), l.before));
            items.push(if i == 0 { item.sep() } else { item });
        }
        // Un Makefile en la carpeta del fichero o en la del proyecto.
        for d in [p.dir.clone(), self.root.clone()] {
            if d.join("Makefile").is_file() || d.join("makefile").is_file() {
                items.push(MenuItem::new("make", "", Action::RunTask("make".into(), format!("{CD} {} && make", q(&d)))).sep());
                break;
            }
        }
        Some(Menu::new(at, items))
    }

    /// Una terminal nueva abajo que ejecuta `cmd` y luego se queda con la shell.
    pub fn run_in_terminal(&mut self, cmd: &str, dir: &Path, ctx: &egui::Context) {
        self.run_in_terminal_then(cmd, dir, true, ctx);
    }

    /// Lo mismo, y sin `shell` al acabar no queda nada escuchando: lo que el
    /// agente le escriba a su programa nunca puede acabar siendo una orden.
    pub fn run_in_terminal_then(&mut self, cmd: &str, dir: &Path, shell: bool, ctx: &egui::Context) {
        match TermPane::with_command(ctx, dir, Some(in_terminal(cmd, shell))) {
            Ok(t) => {
                self.terms.push(t);
                self.term_cur = self.terms.len() - 1;
                self.show_output = false;
                self.debug.show = false;
                self.term_open = true;
                self.focus = Focus::Terminal;
                crate::app::release_focus(ctx);
            }
            Err(e) => self.say(format!("{}: {e}", tr("No se pudo abrir la terminal")), true),
        }
    }

    pub fn run_file(&mut self, kind: RunKind, ctx: &egui::Context) {
        let Some(p) = self.run_plan() else {
            self.say(tr("Este fichero no se puede ejecutar ni compilar").into_owned(), true);
            return;
        };
        // Lo de este fichero, guardado antes.
        self.pending_run = None;
        if self.doc().is_some_and(|d| d.buf.dirty()) && !self.save_for_command(self.active) {
            let d = &self.docs[self.active];
            if let (Some(_), Some(path)) = (&d.format, &d.path) {
                self.pending_run = Some(crate::tasks::PendingRun::File(d.id, path.clone(), kind));
            }
            return;
        }
        let kind = match kind {
            RunKind::Primary if p.script => RunKind::Run,
            RunKind::Primary => RunKind::BuildRun,
            RunKind::PrimaryDebug if p.script => RunKind::Debug,
            RunKind::PrimaryDebug => RunKind::BuildDebug,
            k => k,
        };
        let name = self.doc().map(|d| d.name.clone()).unwrap_or_default();
        let in_dir = |cmd: &str| format!("{CD} {} && {cmd}", q(&p.dir));
        match kind {
            RunKind::Run => {
                if let Some(r) = &p.run {
                    self.run_in_terminal(r, &p.dir, ctx);
                }
            }
            RunKind::RunOutput => {
                if let Some(r) = &p.run {
                    self.run_task(name, in_dir(r), ctx);
                }
            }
            RunKind::Debug => match (&p.dap, &p.debug) {
                (Some(file), _) => self.start_debug(q(file), ctx),
                (None, Some((_, cmd))) => self.run_in_terminal(cmd, &p.dir, ctx),
                (None, None) => self.say(tr("No hay depurador para este lenguaje").into_owned(), true),
            },
            RunKind::Build | RunKind::BuildRun | RunKind::BuildDebug => {
                let Some(b) = &p.build else { return };
                let path = self.doc().and_then(|d| d.path.clone()).filter(|_| matches!(p.tool.as_str(), "gcc" | "g++"));
                let b = path.map_or_else(|| b.clone(), |f| with_siblings(b, &f, &self.root));
                self.run_task(format!("{} {name}", tr("Compilar")), in_dir(&b), ctx);
                // Lo que se hace si compila bien.
                self.after_task = match kind {
                    RunKind::BuildRun => p.run.clone().map(|r| Action::RunInTerminal(r, p.dir.clone())),
                    RunKind::BuildDebug => p.binary.as_ref().map(|b| Action::DebugStart(q(b))),
                    _ => None,
                };
            }
            RunKind::Primary | RunKind::PrimaryDebug => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlaza_los_demas_ficheros() {
        let d = std::env::temp_dir().join(format!("cid-enlaza-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let w = |f: &str, t: &str| {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("src/main.c", "#include <stdio.h>\n#include \"suma.h\"\n#include \"solo.h\"\nint main(void) { return suma(1, 2) - 3; }\n");
        w("src/suma.h", "#include \"base.h\"\nint suma(int a, int b);\n");
        w("src/suma.c", "#include \"suma.h\"\nint suma(int a, int b) { return base(a) + b; }\n");
        w("include/base.h", "int base(int a);\n");
        w("src/base.c", "#include \"base.h\"\nint base(int a) { return a; }\n");
        w("src/solo.h", "#define X 1\n");
        w("src/otro.h", "int otro;\n");
        w("src/otro.c", "int main(void) { return 1; }\n");
        let main = d.join("src/main.c");
        let (srcs, dirs) = siblings(&main, &d);
        assert_eq!(srcs, vec![d.join("src/suma.c"), d.join("src/base.c")]);
        assert_eq!(dirs.len(), 1);
        let cmd = with_siblings(plan(&main, &d).unwrap().build.as_ref().unwrap(), &main, &d);
        assert!(cmd.starts_with(&format!("gcc -g -O0 -Wall -o {} {} {} {} -I ", q("main"), q("main.c"), q("suma.c"), q("base.c"))) && cmd.ends_with(" -lm"), "{cmd}");
        #[cfg(unix)]
        if have("gcc") {
            let sh = |c: &str| std::process::Command::new("sh").args(["-c", c]).current_dir(d.join("src")).status().unwrap().success();
            assert!(sh(&cmd) && sh("./main"));
        }
        // Uno suelto se compila igual que siempre; el que tiene su `main`, no entra.
        w("suelto.c", "#include \"src/otro.h\"\nint main(void) { return 0; }\n");
        let one = d.join("suelto.c");
        assert_eq!(with_siblings("gcc -o x y", &one, &d), "gcc -o x y");
        assert!(siblings(&one, &d).0.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
