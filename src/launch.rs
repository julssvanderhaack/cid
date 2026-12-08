//! Las tareas y los lanzadores del proyecto: `.cid/tareas.toml` y los de VS
//! Code (`.vscode/tasks.json` y `.vscode/launch.json`, con sus comentarios y
//! sus variables `${file}`, `${workspaceFolder}`…). Las tareas salen las
//! primeras en «Tareas…» (F5); las configuraciones de depuración, en
//! «Tareas…» y en el menú del botón de ejecutar.

use crate::debug::{DapKind, DebugCfg};
use serde_json::Value;
use crate::run::CD;
use std::path::{Path, PathBuf};

/// Una tarea del proyecto: su nombre y la orden (ya con su carpeta).
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub name: String,
    pub cmd: String,
}

/// Un lanzador: qué depurar y la tarea que va antes (`preLaunchTask`).
#[derive(Clone, Debug)]
pub struct Launch {
    pub cfg: DebugCfg,
    pub before: Option<String>,
}

/// JSON con comentarios (`//`, `/* */`) y comas de sobra, como los de VS Code.
pub fn jsonc(text: &str) -> Option<Value> {
    let mut out = String::with_capacity(text.len());
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    while i < c.len() {
        let ch = c[i];
        if in_str {
            out.push(ch);
            if ch == '\\' && i + 1 < c.len() {
                out.push(c[i + 1]);
                i += 1;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            in_str = true;
            out.push(ch);
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        } else if ch == ',' {
            // Una coma justo antes de «]» o «}» sobra.
            let next = c[i + 1..].iter().find(|x| !x.is_whitespace());
            if !matches!(next, Some(']') | Some('}')) {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        i += 1;
    }
    serde_json::from_str(&out).ok()
}

/// Las variables de VS Code.
pub struct Vars<'a> {
    pub root: &'a Path,
    pub file: Option<&'a Path>,
}

impl Vars<'_> {
    pub fn apply(&self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(a) = rest.find("${") {
            out.push_str(&rest[..a]);
            let Some(b) = rest[a..].find('}') else {
                out.push_str(&rest[a..]);
                return out;
            };
            let name = &rest[a + 2..a + b];
            out.push_str(&self.value(name).unwrap_or_default());
            rest = &rest[a + b + 1..];
        }
        out.push_str(rest);
        out
    }

    fn value(&self, name: &str) -> Option<String> {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let file = self.file;
        let rel = |p: &Path| p.strip_prefix(self.root).map(|r| s(r)).unwrap_or_else(|_| s(p));
        Some(match name {
            "workspaceFolder" | "workspaceRoot" | "cwd" => s(self.root),
            "workspaceFolderBasename" => self.root.file_name().map(|n| n.to_string_lossy().into_owned())?,
            "file" => s(file?),
            "fileBasename" => file?.file_name()?.to_string_lossy().into_owned(),
            "fileBasenameNoExtension" => file?.file_stem()?.to_string_lossy().into_owned(),
            "fileExtname" => file?.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
            "fileDirname" => s(file?.parent()?),
            "relativeFile" => rel(file?),
            "relativeFileDirname" => rel(file?.parent()?),
            "userHome" => crate::fsutil::home_var().ok()?,
            "pathSeparator" => std::path::MAIN_SEPARATOR.to_string(),
            n => match n.strip_prefix("env:") {
                Some(v) => std::env::var(v).unwrap_or_default(),
                None => return None,
            },
        })
    }
}

/// La parte de este sistema («linux», «osx», «windows») sobre la común.
fn for_this_os(v: &Value) -> Value {
    let key = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let mut base = v.clone();
    if let (Some(over), Some(obj)) = (v.get(key).and_then(|o| o.as_object()), base.as_object_mut()) {
        for (k, x) in over {
            obj.insert(k.clone(), x.clone());
        }
    }
    base
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str().map(String::from).or_else(|| a.get("value").and_then(|x| x.as_str()).map(String::from)))
        .collect()
}

fn env_of(v: &Value, vars: &Vars) -> Vec<(String, String)> {
    v.as_object().into_iter().flatten().filter_map(|(k, x)| x.as_str().map(|x| (k.clone(), vars.apply(x)))).collect()
}

/// Dar valor a una variable antes de la orden (sh o cmd).
fn env_set(k: &str, v: &str) -> String {
    if cfg!(windows) {
        format!("set \"{k}={}\" &&", v.replace('"', ""))
    } else {
        format!("export {k}={};", crate::run::q(v))
    }
}

/// Para la shell, entre comillas solo si hace falta.
fn arg(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_alphanumeric() || "-_./=:,+@%".contains(c)) {
        a.to_string()
    } else {
        crate::run::q(a)
    }
}

/// Las tareas de `.cid/tareas.toml` y de `.vscode/tasks.json`.
pub fn tasks(root: &Path, file: Option<&Path>) -> Vec<Task> {
    let vars = Vars { root, file };
    let mut out = Vec::new();
    // .cid/tareas.toml: [[tarea]] nombre, orden, carpeta (o [[task]] name, command, cwd).
    if let Some(t) = std::fs::read_to_string(root.join(".cid/tareas.toml")).ok().and_then(|t| t.parse::<toml::Table>().ok()) {
        for key in ["tarea", "task"] {
            for x in t.get(key).and_then(|v| v.as_array()).into_iter().flatten() {
                let get = |a: &str, b: &str| x.get(a).or_else(|| x.get(b)).and_then(|v| v.as_str()).map(|s| vars.apply(s));
                let (Some(name), Some(cmd)) = (get("nombre", "name"), get("orden", "command")) else { continue };
                let cmd = match get("carpeta", "cwd") {
                    Some(d) => format!("{CD} {} && {cmd}", crate::run::q(root.join(d))),
                    None => cmd,
                };
                out.push(Task { name, cmd });
            }
        }
    }
    if let Some(v) = std::fs::read_to_string(root.join(".vscode/tasks.json")).ok().and_then(|t| jsonc(&t)) {
        for t in v["tasks"].as_array().into_iter().flatten() {
            let t = for_this_os(t);
            let Some(command) = t["command"].as_str() else { continue };
            let name = t["label"].as_str().or(t["taskName"].as_str()).unwrap_or(command).to_string();
            let mut cmd = vars.apply(command);
            for a in strings(&t["args"]) {
                cmd.push(' ');
                cmd.push_str(&arg(&vars.apply(&a)));
            }
            let env = env_of(&t["options"]["env"], &vars);
            if !env.is_empty() {
                let pre: Vec<String> = env.iter().map(|(k, v)| env_set(k, v)).collect();
                cmd = format!("{} {cmd}", pre.join(" "));
            }
            if let Some(cwd) = t["options"]["cwd"].as_str() {
                cmd = format!("{CD} {} && {cmd}", crate::run::q(root.join(vars.apply(cwd))));
            }
            out.push(Task { name, cmd });
        }
    }
    out
}

/// Las configuraciones de `.vscode/launch.json` que Cid sabe lanzar.
pub fn launches(root: &Path, file: Option<&Path>) -> Vec<Launch> {
    let vars = Vars { root, file };
    let Some(v) = std::fs::read_to_string(root.join(".vscode/launch.json")).ok().and_then(|t| jsonc(&t)) else { return vec![] };
    let mut out = Vec::new();
    for c in v["configurations"].as_array().into_iter().flatten() {
        let c = for_this_os(c);
        if c["request"].as_str().unwrap_or("launch") != "launch" {
            continue; // «attach»: no
        }
        let ty = c["type"].as_str().unwrap_or("");
        let kind = match ty {
            "cppdbg" | "cppvsdbg" if c["MIMode"] == "lldb" => DapKind::Lldb,
            "cppdbg" | "cppvsdbg" | "gdb" => DapKind::Gdb,
            "lldb" | "lldb-dap" | "lldb-vscode" | "codelldb" => DapKind::Lldb,
            "python" | "debugpy" => DapKind::Python,
            "node" | "pwa-node" => DapKind::Node,
            _ => continue,
        };
        let Some(program) = c["program"].as_str().map(|p| vars.apply(p)) else { continue };
        let program = if Path::new(&program).is_absolute() { PathBuf::from(program) } else { root.join(program) };
        let cwd = c["cwd"].as_str().map(|d| root.join(vars.apply(d))).unwrap_or_else(|| root.to_path_buf());
        let args = match &c["args"] {
            Value::String(s) => crate::debug::split_args(&vars.apply(s)),
            a => strings(a).iter().map(|x| vars.apply(x)).collect(),
        };
        out.push(Launch {
            cfg: DebugCfg {
                name: c["name"].as_str().unwrap_or(ty).to_string(),
                kind,
                program,
                args,
                cwd,
                env: env_of(&c["env"], &vars),
                stop_on_entry: c["stopOnEntry"] == true,
            },
            before: c["preLaunchTask"].as_str().map(String::from),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vscode_files() {
        let root = std::env::temp_dir().join(format!("cid-launch-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        std::fs::create_dir_all(root.join(".cid")).unwrap();
        std::fs::write(
            root.join(".vscode/tasks.json"),
            r#"{
              // Un comentario
              "version": "2.0.0",
              "tasks": [
                { "label": "compilar", "type": "shell", "command": "gcc", "args": ["-g", "${file}", "-o", "${fileDirname}/${fileBasenameNoExtension}"], },
                /* otro */
                { "label": "con env", "command": "make", "options": { "cwd": "src", "env": { "CC": "clang" } } }
              ]
            }"#,
        )
        .unwrap();
        std::fs::write(
            root.join(".vscode/launch.json"),
            r#"{ "configurations": [
                { "name": "Depurar main", "type": "cppdbg", "request": "launch", "program": "${workspaceFolder}/main", "args": ["a b", "c"], "preLaunchTask": "compilar" },
                { "name": "Pegarse", "type": "cppdbg", "request": "attach" },
                { "name": "Py", "type": "debugpy", "request": "launch", "program": "${file}", "env": {"X": "1"}, "stopOnEntry": true }
            ] }"#,
        )
        .unwrap();
        std::fs::write(root.join(".cid/tareas.toml"), "[[tarea]]\nnombre = \"Servir\"\norden = \"python3 -m http.server\"\ncarpeta = \"docs\"\n").unwrap();
        let file = root.join("x.c");
        let t = tasks(&root, Some(&file));
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].name, "Servir");
        assert!(t[0].cmd.ends_with("&& python3 -m http.server"), "{}", t[0].cmd);
        assert_eq!(t[1].cmd, format!("gcc -g {} -o {}", arg(&file.to_string_lossy()), arg(&format!("{}/x", root.display()))));
        assert!(t[2].cmd.contains(&env_set("CC", "clang")) && t[2].cmd.starts_with("cd "), "{}", t[2].cmd);
        let l = launches(&root, Some(&file));
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].cfg.kind, DapKind::Gdb);
        assert_eq!(l[0].cfg.args, vec!["a b".to_string(), "c".to_string()]);
        assert_eq!(l[0].before.as_deref(), Some("compilar"));
        assert_eq!((l[1].cfg.kind.clone(), l[1].cfg.program.clone(), l[1].cfg.stop_on_entry), (DapKind::Python, file.clone(), true));
        let _ = std::fs::remove_dir_all(&root);
    }
}
