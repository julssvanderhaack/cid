//! Qué programa hay detrás de la orden que ejecuta el proyecto: de «cmake … &&
//! ./build/juego --nivel 2», que se compila con lo primero y que el programa
//! es `build/juego` con esos argumentos. Lo necesita quien quiere depurarlo:
//! el depurador lanza el programa él mismo.

use crate::debug::split_args;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Compilado: C, C++, Ada, Rust…
    Native,
    Python,
    Node,
    /// Un guion de la shell (sin depurador de verdad).
    Shell,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// Lo que hay que hacer antes (compilar), si hace falta algo.
    pub build: Option<String>,
    /// Desde dónde se lanza.
    pub dir: PathBuf,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub kind: Kind,
}

/// Lo que escribe un programa que solo mira (10 s como mucho).
fn out(dir: &Path, program: &str, args: &[&str]) -> Option<String> {
    let mut c = crate::sys::command(program);
    c.args(args).current_dir(dir).stdin(Stdio::null());
    let (o, late) = crate::sys::output_limited(&mut c, Duration::from_secs(10), 16 << 20).ok()?;
    (!late && o.status.success()).then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Corta la orden por el último `&&` (o `;`) que no esté entre comillas.
fn last_part(cmd: &str) -> (Option<&str>, &str) {
    let (mut quote, mut cut) = (None, None);
    let b = cmd.as_bytes();
    for (i, c) in b.iter().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, b'\'' | b'"') => quote = Some(c),
            (None, b';') => cut = Some((i, i + 1)),
            (None, b'&') if b.get(i + 1) == Some(&b'&') => cut = Some((i, i + 2)),
            _ => {}
        }
    }
    match cut {
        Some((a, z)) if !cmd[z..].trim().is_empty() => (Some(cmd[..a].trim()), cmd[z..].trim()),
        _ => (None, cmd.trim()),
    }
}

/// El programa que lanza esa orden desde `dir`. Puede preguntarle a make o a
/// cargo (solo en carpetas de confianza, y no en el hilo que dibuja).
pub fn find(cmd: &str, dir: &Path) -> Option<Target> {
    let (build, run) = last_part(cmd);
    let mut words = split_args(run);
    // Lo que se ponga delante para el programa: VARIABLE=valor.
    while words.first().is_some_and(|w| w.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))) {
        words.remove(0);
    }
    let first = (!words.is_empty()).then(|| words.remove(0))?;
    let build = build.map(str::to_string);
    let name = Path::new(&first).file_name()?.to_string_lossy().trim_end_matches(".exe").to_string();
    match name.as_str() {
        "cargo" if words.first().is_some_and(|w| w == "run" || w == "r") => cargo(dir, &words[1..]),
        "make" | "gmake" => made(dir, &first, &words, build),
        "alr" if words.first().is_some_and(|w| w == "run") => {
            let g = crate::ada::find_gpr(dir, dir)?;
            let want = words.get(1).filter(|w| !w.starts_with('-'));
            let main = g.mains.iter().find(|m| want.is_none_or(|w| m.trim_end_matches(".adb").eq_ignore_ascii_case(w)))?;
            Some(Target { build: Some("alr build".into()), dir: dir.into(), program: crate::ada::exe(&g, main), args: vec![], kind: Kind::Native })
        }
        n if n.starts_with("python") || n == "py" => script(dir, words, build, Kind::Python),
        "node" => script(dir, words, build, Kind::Node),
        "bash" | "sh" | "zsh" => script(dir, words, build, Kind::Shell),
        // Con `cd` en medio ya no se sabe dónde está cada cosa.
        "cd" | "exec" | "env" | "npm" | "npx" | "pnpm" | "yarn" | "go" | "java" => None,
        _ => {
            // Con carpeta, el de ahí; un nombre suelto es un programa del sistema.
            if !first.contains('/') && !first.contains('\\') {
                return None;
            }
            let p = dir.join(first.trim_start_matches("./"));
            let kind = match p.extension().and_then(|e| e.to_str()) {
                Some("py") => Kind::Python,
                Some("sh" | "bash") => Kind::Shell,
                _ => Kind::Native,
            };
            #[cfg(windows)]
            let p = if p.extension().is_none() { p.with_extension("exe") } else { p };
            Some(Target { build, dir: dir.into(), program: p, args: words, kind })
        }
    }
}

/// `python3 main.py --demo`: lo primero que no sea una opción es el programa.
fn script(dir: &Path, mut words: Vec<String>, build: Option<String>, kind: Kind) -> Option<Target> {
    let at = words.iter().position(|w| !w.starts_with('-'))?;
    // `python -m paquete` o `bash -c "…"` no son un fichero.
    if words[..at].iter().any(|w| w == "-m" || w == "-c" || w == "-e") {
        return None;
    }
    let args = words.split_off(at + 1);
    Some(Target { build, dir: dir.into(), program: dir.join(&words[at]), args, kind })
}

/// Lo que ejecutaría `make run`, sin ejecutarlo.
fn made(dir: &Path, make: &str, words: &[String], build: Option<String>) -> Option<Target> {
    let mut a = vec!["-n", "--no-print-directory"];
    a.extend(words.iter().map(String::as_str));
    let text = out(dir, make, &a)?;
    let last = text.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.starts_with(['#', '@']))?;
    if last.starts_with("make") {
        return None;
    }
    let t = find(last, dir)?;
    // Todo lo demás que haría es prepararlo: lo que pidan las reglas de siempre.
    let all = [build, Some(make.to_string())].into_iter().flatten().collect::<Vec<_>>().join(" && ");
    Some(Target { build: Some(all), ..t })
}

fn cargo(dir: &Path, words: &[String]) -> Option<Target> {
    let (mine, args) = match words.iter().position(|w| w == "--") {
        Some(i) => (&words[..i], words[i + 1..].to_vec()),
        None => (words, vec![]),
    };
    let after = |k: &str| mine.iter().position(|w| w == k).and_then(|i| mine.get(i + 1)).cloned();
    let meta: serde_json::Value = serde_json::from_str(&out(dir, "cargo", &["metadata", "--no-deps", "--format-version", "1", "--offline"])?).ok()?;
    let packages = meta["packages"].as_array()?;
    let bins = |p: &serde_json::Value| -> Vec<String> {
        p["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "bin")))
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let want = after("--bin").or_else(|| packages.iter().find_map(|p| p["default_run"].as_str().map(str::to_string)));
    let pick = after("-p").or_else(|| after("--package"));
    let all: Vec<String> = packages.iter().filter(|p| pick.as_ref().is_none_or(|n| p["name"] == n.as_str())).flat_map(bins).collect();
    let name = want.or_else(|| all.first().cloned())?;
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.clone() };
    let program = PathBuf::from(meta["target_directory"].as_str()?).join("debug").join(exe);
    Some(Target { build: Some(format!("cargo build --bin {name}")), dir: dir.into(), program, args, kind: Kind::Native })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cid-target-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        d.canonicalize().unwrap()
    }

    #[test]
    fn el_programa_de_la_orden() {
        let d = Path::new("/p");
        let t = find("cmake -S . -B build && cmake --build build && './build/mi juego' --nivel 2", d).unwrap();
        assert_eq!(
            (t.build.as_deref(), t.args.as_slice(), t.kind),
            (Some("cmake -S . -B build && cmake --build build"), &["--nivel".to_string(), "2".into()][..], Kind::Native)
        );
        assert!(t.program.starts_with("/p/build") && t.program.to_string_lossy().contains("mi juego"));
        let t = find("DEPURAR=1 .venv/bin/python -u main.py \"a && b\"", d).unwrap();
        assert_eq!((t.build, t.program, t.args, t.kind), (None, d.join("main.py"), vec!["a && b".into()], Kind::Python));
        assert_eq!(find("bash guion.sh", d).map(|t| t.kind), Some(Kind::Shell));
        for no in ["python3 -m http.server", "npm run dev", "ls", "cd x && cd y", "bash -c 'echo'", ""] {
            assert_eq!(find(no, d), None, "{no}");
        }
    }

    #[test]
    fn lo_de_make_y_lo_de_cargo() {
        let d = dir("make");
        if crate::sys::have("make") {
            std::fs::write(
                d.join("Makefile"),
                "BIN := bin/juego\nall: $(BIN)\n$(BIN): src/a.c\n\tgcc -g -o $@ $<\nrun: $(BIN)\n\t./$(BIN) --demo\ntouch:\n\ttouch no\n",
            )
            .unwrap();
            std::fs::write(d.join("src/a.c"), "int main(void) { return 0; }\n").unwrap();
            let t = find("make run", &d).unwrap();
            assert_eq!(
                (t.program, t.args, t.build.as_deref()),
                (d.join("bin").join(format!("juego{}", std::env::consts::EXE_SUFFIX)), vec!["--demo".to_string()], Some("make"))
            );
        }
        if crate::sys::have("cargo") {
            std::fs::write(
                d.join("Cargo.toml"),
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[[bin]]\nname = \"juego\"\npath = \"src/main.rs\"\n[workspace]\n",
            )
            .unwrap();
            std::fs::write(d.join("src/main.rs"), "fn main() {}\n").unwrap();
            let t = find("cargo run -- --demo", &d).unwrap();
            assert!(t.program.ends_with(Path::new("target/debug").join(if cfg!(windows) { "juego.exe" } else { "juego" })), "{:?}", t.program);
            assert_eq!((t.args, t.build.as_deref()), (vec!["--demo".to_string()], Some("cargo build --bin juego")));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
