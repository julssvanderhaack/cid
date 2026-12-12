//! Ada: los proyectos de GPR (`.gpr`) y de Alire (`alire.toml`). Lo que se
//! lee de un proyecto (sus programas, carpetas de fuentes, de objetos y de
//! ejecutables) y las órdenes para compilarlo y ejecutarlo: con `alr` si es
//! de Alire, con `gprbuild` si está, y si no con `gnatmake` (que viene con
//! GNAT) a partir de las carpetas del proyecto. Lo usan Ejecutar (run.rs),
//! las pruebas de AUnit (testrun.rs) y la cobertura (coverage.rs).

use crate::fsutil::have;
use crate::run::{q, CD};
use regex::Regex;
use std::path::{Path, PathBuf};

/// Lo que hace falta de un proyecto `.gpr`.
#[derive(Clone, Debug, PartialEq)]
pub struct Gpr {
    pub file: PathBuf,
    pub dir: PathBuf,
    pub name: String,
    /// Los programas («for Main use ("main.adb")»).
    pub mains: Vec<String>,
    pub src_dirs: Vec<PathBuf>,
    pub obj_dir: PathBuf,
    pub exec_dir: PathBuf,
}

/// Con qué se compila.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Alire,
    Gprbuild,
    Gnatmake,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Alire => "alr",
            Tool::Gprbuild => "gprbuild",
            Tool::Gnatmake => "gnatmake",
        }
    }
}

/// Sin los comentarios (`--` fuera de las cadenas).
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut inside = false;
        let mut prev = ' ';
        let mut cut = line.len();
        for (i, c) in line.char_indices() {
            if c == '"' {
                inside = !inside;
            } else if c == '-' && prev == '-' && !inside {
                cut = i - 1;
                break;
            }
            prev = c;
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

/// Las cadenas de una lista `("a", "b")`.
fn strings(s: &str) -> Vec<String> {
    let re = Regex::new(r#""([^"]*)""#).unwrap();
    re.captures_iter(s).map(|c| c[1].to_string()).collect()
}

/// Lee un `.gpr` (lo de arriba del todo; lo de los paquetes no hace falta).
pub fn parse_gpr(file: &Path) -> Option<Gpr> {
    let text = strip_comments(&std::fs::read_to_string(file).ok()?);
    let dir = file.parent()?.to_path_buf();
    let name = Regex::new(r"(?i)\bproject\s+([A-Za-z][\w.]*)\s+is\b").unwrap().captures(&text).map(|c| c[1].to_string())?;
    let list = |attr: &str| -> Option<Vec<String>> {
        let re = Regex::new(&format!(r"(?is)\bfor\s+{attr}\s+use\s*\(([^)]*)\)")).unwrap();
        re.captures(&text).map(|c| strings(&c[1]))
    };
    // El primer trozo literal: «"obj/" & Modo» → «obj/».
    let one = |attr: &str| -> Option<String> {
        let re = Regex::new(&format!(r#"(?i)\bfor\s+{attr}\s+use\s+"([^"]*)""#)).unwrap();
        re.captures(&text).map(|c| c[1].to_string())
    };
    let rel = |s: &str| -> PathBuf {
        let s = s.trim_end_matches("/**").trim_end_matches("**");
        if s.is_empty() || s == "." {
            dir.clone()
        } else {
            dir.join(s)
        }
    };
    let mains = list("Main").unwrap_or_default();
    let src_dirs = match list("Source_Dirs") {
        Some(v) if !v.is_empty() => v.iter().map(|s| rel(s)).collect(),
        _ => vec![dir.clone()],
    };
    let obj_dir = one("Object_Dir").map(|s| rel(&s)).unwrap_or_else(|| dir.clone());
    let exec_dir = one("Exec_Dir").map(|s| rel(&s)).unwrap_or_else(|| obj_dir.clone());
    Some(Gpr { file: file.to_path_buf(), dir, name, mains, src_dirs, obj_dir, exec_dir })
}

/// Los `.gpr` de una carpeta (sin los que genera Alire: `config/x_config.gpr`).
fn gprs_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gpr")) && p.is_file())
        .filter(|p| !p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("_config")))
        .collect();
    v.sort();
    v
}

/// El proyecto de un fichero: el `.gpr` de su carpeta o de la más cercana
/// hacia arriba (sin salir de `root`). Si hay varios, el que se llama como la
/// carpeta, o el que tiene programas.
pub fn find_gpr(start: &Path, root: &Path) -> Option<Gpr> {
    let first = if start.is_dir() { start } else { start.parent()? };
    for d in first.ancestors() {
        let list = gprs_in(d);
        if !list.is_empty() {
            let dname = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            let parsed: Vec<Gpr> = list.iter().filter_map(|f| parse_gpr(f)).collect();
            let pick = parsed
                .iter()
                .position(|g| g.file.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == dname))
                .or_else(|| parsed.iter().position(|g| !g.mains.is_empty()))
                .unwrap_or(0);
            if let Some(g) = parsed.into_iter().nth(pick) {
                return Some(g);
            }
        }
        if d == root || !d.starts_with(root) {
            break;
        }
    }
    None
}

/// Todos los proyectos del proyecto abierto (para el panel Pruebas).
pub fn project_gprs(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gpr")))
        .filter(|p| !p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("_config")))
        .filter(|p| !p.components().any(|c| matches!(c.as_os_str().to_str(), Some("alire" | "gnatcov-instr"))))
        .cloned()
        .collect();
    v.sort_by_key(|p| p.components().count());
    v
}

pub fn tool(g: &Gpr) -> Tool {
    if g.dir.join("alire.toml").is_file() && have("alr") {
        Tool::Alire
    } else if have("gprbuild") || !have("gnatmake") {
        Tool::Gprbuild
    } else {
        Tool::Gnatmake
    }
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

fn stem(main: &str) -> String {
    Path::new(main).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| main.to_string())
}

/// El ejecutable de un programa del proyecto.
pub fn exe(g: &Gpr, main: &str) -> PathBuf {
    g.exec_dir.join(exe_name(&stem(main)))
}

/// Dónde está el fuente de un programa (en alguna carpeta de fuentes).
fn main_source(g: &Gpr, main: &str) -> PathBuf {
    let name = if Path::new(main).extension().is_some() { main.to_string() } else { format!("{main}.adb") };
    for d in &g.src_dirs {
        let p = d.join(&name);
        if p.is_file() {
            return p;
        }
    }
    for d in &g.src_dirs {
        for e in walk(d) {
            if e.file_name().is_some_and(|n| n.to_string_lossy() == name) {
                return e;
            }
        }
    }
    g.dir.join(name)
}

/// Las carpetas de fuentes con sus subcarpetas (para `gnatmake -aI`).
fn walk(d: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![d.to_path_buf()];
    while let Some(x) = stack.pop() {
        for e in std::fs::read_dir(&x).into_iter().flatten().flatten() {
            let p = e.path();
            let hidden = e.file_name().to_string_lossy().starts_with('.');
            if p.is_dir() && !hidden && out.len() < 2000 {
                stack.push(p);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

fn src_dirs_deep(g: &Gpr) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for d in &g.src_dirs {
        if !v.contains(d) {
            v.push(d.clone());
        }
        for f in walk(d) {
            if f.extension().is_some_and(|e| e == "adb" || e == "ads") {
                if let Some(p) = f.parent() {
                    if !v.iter().any(|x| x == p) {
                        v.push(p.to_path_buf());
                    }
                }
            }
        }
    }
    v
}

fn mkdirs(dirs: &[&Path]) -> String {
    let list: Vec<String> = dirs.iter().map(|d| q(d)).collect();
    if cfg!(windows) {
        list.iter().map(|d| format!("(if not exist {d} mkdir {d})")).collect::<Vec<_>>().join(" & ")
    } else {
        format!("mkdir -p {}", list.join(" "))
    }
}

/// La orden que compila el proyecto (desde su carpeta).
pub fn build_cmd(g: &Gpr) -> Option<String> {
    let rel = |p: &Path| p.strip_prefix(&g.dir).map(Path::to_path_buf).unwrap_or_else(|_| p.to_path_buf());
    Some(match tool(g) {
        Tool::Alire => "alr build".to_string(),
        Tool::Gprbuild => format!("gprbuild -p -P {}", q(rel(&g.file))),
        Tool::Gnatmake => {
            if g.mains.is_empty() {
                return None;
            }
            let inc: Vec<String> = src_dirs_deep(g).iter().map(|d| format!("-aI{}", q(rel(d)))).collect();
            let mut cmds = vec![mkdirs(&[&rel(&g.obj_dir), &rel(&g.exec_dir)])];
            for m in &g.mains {
                cmds.push(format!(
                    "gnatmake -g -D {} {} -o {} {}",
                    q(rel(&g.obj_dir)),
                    inc.join(" "),
                    q(rel(&exe(g, m))),
                    q(rel(&main_source(g, m)))
                ));
            }
            cmds.join(" && ")
        }
    })
}

/// La orden que ejecuta un programa ya compilado (desde la carpeta del proyecto).
pub fn run_cmd(g: &Gpr, main: &str) -> String {
    let e = exe(g, main);
    let rel = e.strip_prefix(&g.dir).map(Path::to_path_buf).unwrap_or(e);
    if cfg!(windows) || rel.is_absolute() {
        q(rel)
    } else {
        q(Path::new(".").join(rel))
    }
}

/// El programa del proyecto que corresponde a un fichero (si es uno de
/// ellos), o el primero.
pub fn main_for(g: &Gpr, file: &Path) -> Option<String> {
    let st = file.file_stem()?.to_string_lossy().to_lowercase();
    g.mains.iter().find(|m| stem(m).to_lowercase() == st).or(g.mains.first()).cloned()
}

/// Compilar el proyecto y ejecutar todos sus programas (las pruebas): el
/// resultado es un fallo si falla cualquiera.
pub fn build_and_run_all(g: &Gpr) -> Option<String> {
    let build = build_cmd(g)?;
    if g.mains.is_empty() {
        return Some(format!("{CD} {} && {build}", q(&g.dir)));
    }
    let runs: Vec<String> = g.mains.iter().map(|m| run_cmd(g, m)).collect();
    let runs = if cfg!(windows) {
        runs.join(" & ")
    } else if runs.len() == 1 {
        runs[0].clone()
    } else {
        format!("f=0; {}; exit $f", runs.iter().map(|c| format!("{{ {c}; }} || f=1")).collect::<Vec<_>>().join("; "))
    };
    Some(format!("{CD} {} && {build} && {runs}", q(&g.dir)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_un_gpr() {
        let dir = std::env::temp_dir().join(format!("cid-ada-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("pilas.gpr"),
            "with \"aunit\";\n-- for Main use (\"no.adb\");\nproject Pilas is\n   for Source_Dirs use (\"src\", \"tests/**\");\n   for Object_Dir use \"obj/\" & Mode;\n   for Exec_Dir use \"bin\";\n   for Main use (\"probar.adb\", \"otro\");\nend Pilas;\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/probar.adb"), "procedure Probar is begin null; end Probar;\n").unwrap();
        let g = find_gpr(&dir.join("src/probar.adb"), &dir).unwrap();
        assert_eq!(g.name, "Pilas");
        assert_eq!(g.mains, vec!["probar.adb", "otro"]);
        assert_eq!(g.src_dirs, vec![dir.join("src"), dir.join("tests")]);
        assert_eq!(g.obj_dir, dir.join("obj/"));
        assert_eq!(g.exec_dir, dir.join("bin"));
        assert_eq!(exe(&g, "probar.adb"), dir.join("bin").join(exe_name("probar")));
        assert_eq!(main_for(&g, &dir.join("src/probar.adb")).as_deref(), Some("probar.adb"));
        assert_eq!(main_source(&g, "probar.adb"), dir.join("src/probar.adb"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
