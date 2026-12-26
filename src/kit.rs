//! Con qué cuenta el agente en este equipo: los compiladores, los depuradores
//! y los módulos de Python de los lenguajes del proyecto y, sobre todo, lo que
//! falta, para que no se entere tropezando. Se le dice con el primer mensaje,
//! detrás de la guía (`guide.rs`); no va en `AGENTS.md`, que se guarda en git y
//! lo leen otros equipos.
//!
//! Solo se miran programas del sistema. Los del proyecto (un `.venv`) no se
//! ejecutan: se mira qué ficheros hay.

use crate::app::App;
use crate::job::{self, Job};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Lang {
    C,
    Rust,
    Ada,
    Python,
    Bash,
    Js,
    Go,
}

/// Los lenguajes del proyecto; de uno vacío, los que Cid prepara mejor.
fn langs(root: &Path) -> BTreeSet<Lang> {
    let mut v = BTreeSet::new();
    for f in crate::index::project_files(root).iter().take(5000) {
        let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        v.insert(match ext.as_str() {
            "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" => Lang::C,
            "rs" => Lang::Rust,
            "adb" | "ads" | "gpr" => Lang::Ada,
            "py" => Lang::Python,
            "sh" | "bash" => Lang::Bash,
            "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => Lang::Js,
            "go" => Lang::Go,
            _ => continue,
        });
    }
    if v.is_empty() {
        v.extend([Lang::C, Lang::Rust, Lang::Ada, Lang::Python, Lang::Bash]);
    }
    v
}

fn have(t: &str) -> bool {
    crate::sys::have(t)
}

/// El número de versión que diga (se le pregunta desde «/»).
fn version(tool: &str) -> Option<String> {
    if !have(tool) {
        return None;
    }
    let mut c = crate::sys::command(tool);
    c.arg("--version").stdin(Stdio::null());
    #[cfg(unix)]
    c.current_dir("/");
    let (o, late) = crate::sys::output_limited(&mut c, Duration::from_secs(5), 1 << 16).ok()?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    (!late).then(|| number(&text).unwrap_or_default())
}

/// El primer número con pinta de versión (3.14 o 15.2.1) de un texto.
fn number(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || "()+-,v".contains(c))
        .find(|w| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .map(|w| w.trim_end_matches('.').to_string())
}

/// Un lenguaje: lo que hay (con su versión) y lo que no.
#[derive(Default)]
struct Row {
    yes: Vec<String>,
    no: Vec<String>,
    note: Vec<String>,
}

impl Row {
    /// Uno que interesa con su versión.
    fn main(&mut self, tool: &str) -> bool {
        match version(tool) {
            Some(v) => self.yes.push(format!("{tool} {v}").trim().to_string()),
            None => self.no.push(tool.into()),
        }
        !self.no.iter().any(|t| t == tool)
    }

    /// Uno del que basta con saber si está (con cualquiera de esos nombres).
    fn has(&mut self, name: &str, tools: &[&str]) -> bool {
        let ok = tools.iter().any(|t| have(t));
        if ok { &mut self.yes } else { &mut self.no }.push(name.into());
        ok
    }

    fn text(self, name: &str) -> String {
        let list = |v: &[String]| match v {
            [one] => one.clone(),
            [some @ .., last] => format!("{} ni {last}", some.join(", ")),
            [] => String::new(),
        };
        let mut t = format!("- {name}: ");
        t.push_str(&if self.yes.is_empty() { "nada instalado".to_string() } else { self.yes.join(", ") });
        if !self.no.is_empty() {
            t.push_str(&format!(". No hay {}", list(&self.no)));
        }
        for n in self.note {
            t.push_str(&format!(". {n}"));
        }
        t + "."
    }
}

/// Lo que tiene que saber el agente (tarda: no en el hilo que dibuja).
pub fn look(root: &Path) -> String {
    let langs = langs(root);
    let mut out =
        vec!["Lo que hay en este equipo (lo acaba de mirar Cid). Cuenta solo con esto; si hace falta instalar algo, pídeselo al usuario:".to_string()];
    let on = |l: Lang| langs.contains(&l);
    if on(Lang::C) {
        let mut r = Row::default();
        r.main("gcc");
        r.has("g++", &["g++"]);
        r.main("clang");
        r.main("cmake");
        r.has("make", &["make"]);
        r.has("ninja", &["ninja"]);
        r.has("clangd (para `diagnostics`)", &["clangd"]);
        if let Some(l) = libraries() {
            r.note.push(format!("Bibliotecas: {l}"));
        }
        out.push(r.text("C y C++"));
    }
    if on(Lang::Rust) {
        let mut r = Row::default();
        r.main("cargo");
        r.has("clippy", &["cargo-clippy"]);
        r.has("rustfmt", &["rustfmt"]);
        r.has("rust-analyzer (para `diagnostics`)", &["rust-analyzer"]);
        out.push(r.text("Rust"));
    }
    if on(Lang::Ada) {
        let mut r = Row::default();
        r.main("gnatmake");
        r.has("gprbuild", &["gprbuild"]);
        r.has("alr (Alire)", &["alr"]);
        r.has("ada_language_server (para `diagnostics`)", &["ada_language_server"]);
        out.push(r.text("Ada"));
    }
    if on(Lang::C) || on(Lang::Rust) || on(Lang::Ada) {
        out.push(debugger(crate::debug::gdb().is_some(), crate::debug::lldb_dap().is_some(), have("gdb")));
    }
    if on(Lang::Python) {
        let mut r = Row::default();
        let py = crate::pyenv::of(root, root);
        r.main(crate::sys::python());
        if py.own {
            r.yes.push("el entorno del proyecto, que es el que usa Cid".into());
        }
        for (m, name) in [("pytest", "pytest"), ("debugpy", "debugpy (para `debug`)"), ("coverage", "coverage (para `coverage`)")] {
            if py.has(m) { &mut r.yes } else { &mut r.no }.push(name.into());
        }
        r.has("un servidor de lenguaje (para `diagnostics`)", &["pyright-langserver", "basedpyright-langserver", "pylsp", "jedi-language-server"]);
        // tkinter puede estar y no funcionar: le falta la biblioteca de Tk.
        let mut c = crate::sys::command(crate::sys::python());
        c.args(["-I", "-c", "import _tkinter"]).stdin(Stdio::null());
        let tk = crate::sys::output_limited(&mut c, Duration::from_secs(5), 1 << 16).is_ok_and(|(o, late)| !late && o.status.success());
        if tk { &mut r.yes } else { &mut r.no }.push("tkinter".into());
        if !py.has("pytest") {
            r.note.push("Escribe las pruebas con unittest: Cid las pasa igual".into());
        }
        if !py.own {
            r.note.push("Si el usuario deja instalar módulos, en `.venv` (python -m venv): Cid usa ese".into());
        }
        out.push(r.text("Python"));
    }
    if on(Lang::Bash) {
        let mut r = Row::default();
        r.main("bash");
        r.has("shellcheck", &["shellcheck"]);
        r.has("bats", &["bats"]);
        out.push(r.text("Bash"));
    }
    if on(Lang::Js) {
        let mut r = Row::default();
        r.main("node");
        r.has("npm", &["npm"]);
        out.push(r.text("JavaScript"));
    }
    if on(Lang::Go) {
        let mut r = Row::default();
        r.main("go");
        out.push(r.text("Go"));
    }
    out.push(if crate::screen::can_hide() {
        "- Programas con ventana: puedes usarlos con `run_app` y `hidden` sin molestar al usuario.".into()
    } else if crate::drive::can() {
        "- Programas con ventana: no hay pantalla aparte (haría falta sway); `click` y `type_text` mueven el ratón del usuario.".into()
    } else {
        "- Programas con ventana: aquí no puedes pulsar ni escribir en ellos; que los pruebe el usuario.".to_string()
    });
    out.join("\n")
}

/// Con qué se depura lo compilado (el gdb de una cadena de Ada puede venir sin
/// Python, y ese no habla con Cid).
fn debugger(gdb: bool, lldb: bool, other: bool) -> String {
    let what = match (gdb, lldb) {
        (true, true) => "gdb y lldb",
        (true, false) => "gdb",
        (false, true) => "lldb",
        _ if other => return "- Para `debug`: el gdb que hay no sirve, está compilado sin Python; tampoco hay lldb-dap.".into(),
        _ => return "- Para `debug`: no hay gdb ni lldb-dap.".into(),
    };
    format!("- Para `debug`: {what}.")
}

/// Las de ventanas, juegos y terminal que estén, según pkg-config.
fn libraries() -> Option<String> {
    const KNOWN: &[(&str, &str)] = &[
        ("sdl3", "SDL3"),
        ("sdl2", "SDL2"),
        ("raylib", "raylib"),
        ("sfml-all", "SFML"),
        ("glfw3", "GLFW"),
        ("ncursesw", "ncurses"),
        ("gtk4", "GTK 4"),
        ("Qt6Widgets", "Qt 6"),
        ("sqlite3", "SQLite"),
        ("gtest", "GoogleTest"),
        ("catch2-with-main", "Catch2"),
    ];
    if !have("pkg-config") {
        return None;
    }
    let mut c = crate::sys::command("pkg-config");
    c.arg("--list-all").stdin(Stdio::null());
    let (o, late) = crate::sys::output_limited(&mut c, Duration::from_secs(5), 1 << 20).ok()?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let all: BTreeSet<&str> = text.lines().filter_map(|l| l.split_whitespace().next()).collect();
    let v: Vec<&str> = KNOWN.iter().filter(|k| all.contains(k.0)).map(|k| k.1).collect();
    (!late && !v.is_empty()).then(|| v.join(", "))
}

/// Lo mirado (de qué carpeta y cuándo), y si ya se le ha dicho en esta conversación.
#[derive(Default)]
pub struct Kit {
    job: Option<Job<String, PathBuf>>,
    seen: Option<(PathBuf, Instant, String)>,
    told: bool,
}

impl App {
    /// Lo mira si hace rato que no (al abrir el panel del agente y al empezar
    /// otra conversación): el usuario puede haber instalado lo que faltaba.
    pub fn kit_refresh(&mut self) {
        let fresh = self.kit.seen.as_ref().is_some_and(|(r, t, _)| *r == self.root && t.elapsed() < Duration::from_secs(120));
        let busy = self.kit.job.as_ref().is_some_and(|j| j.key == self.root);
        if fresh || busy || !self.root.join(crate::guide::FILE).is_file() {
            return;
        }
        let root = self.root.clone();
        self.kit.job = Some(Job::keyed("mirar el equipo", root.clone(), &self.ctx, move |_| look(&root)));
    }

    /// Lo que hay que decirle ahora, una vez por conversación (`first`: es su
    /// primer mensaje). Si aún se está mirando, irá con el siguiente.
    pub fn kit_context(&mut self, first: bool) -> Option<String> {
        if first {
            self.kit.told = false;
        }
        if let Some(Ok(text)) = job::take_for(&mut self.kit.job, &self.root) {
            self.kit.seen = Some((self.root.clone(), Instant::now(), text));
        }
        if self.kit.told {
            return None;
        }
        let text = self.kit.seen.as_ref().filter(|s| s.0 == self.root).map(|s| s.2.clone());
        if text.is_none() {
            self.kit_refresh();
        }
        self.kit.told = text.is_some();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_versiones() {
        assert_eq!(number("gcc (GCC) 15.2.1 20260102").as_deref(), Some("15.2.1"));
        assert_eq!(number("GNU bash, versión 5.3.9(1)-release (x86_64-pc-linux-gnu)").as_deref(), Some("5.3.9"));
        assert_eq!(number("v22.1.0").as_deref(), Some("22.1.0"));
        assert_eq!(number("GNATMAKE 16.1.0\nCopyright (C) 1992-2026").as_deref(), Some("16.1.0"));
        assert_eq!(number("sin número 12"), None);
    }

    #[test]
    fn dice_lo_que_hay_y_lo_que_falta() {
        let mut r = Row::default();
        r.yes.push("gcc 15.2".into());
        assert!(!r.has("patata", &["patata-que-no-existe"]) && !r.main("otra-que-no-existe"));
        assert_eq!(r.text("C y C++"), "- C y C++: gcc 15.2. No hay patata ni otra-que-no-existe.");
        assert_eq!(Row::default().text("Ada"), "- Ada: nada instalado.");
        assert_eq!(debugger(true, false, true), "- Para `debug`: gdb.");
        assert!(debugger(false, false, true).contains("sin Python") && debugger(false, false, false).contains("no hay gdb"));
    }

    #[test]
    #[ignore = "a mano: enseña lo que se le diría de este equipo"]
    fn de_este_equipo() {
        println!("{}", look(Path::new("/var/empty")));
    }

    /// Solo de lo que hay en el proyecto; vacío, de los de casa.
    #[test]
    fn segun_el_proyecto() {
        let d = std::env::temp_dir().join(format!("cid-kit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tests")).unwrap();
        assert_eq!(langs(&d).len(), 5);
        std::fs::write(d.join("tests/test_a.py"), "").unwrap();
        std::fs::write(d.join("Makefile"), "").unwrap();
        assert_eq!(langs(&d), BTreeSet::from([Lang::Python]));
        let t = look(&d);
        assert!(t.contains("- Python: ") && !t.contains("- Rust") && !t.contains("`debug`: ") && !t.contains("\n\n"), "{t}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
