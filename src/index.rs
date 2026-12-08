//! El índice del proyecto: las funciones y los tipos que define cada fichero
//! de código, encontrados con expresiones regulares por lenguaje. Se hace en
//! otro hilo. Sirve para ir a una definición cuando no hay servidor LSP y
//! para sugerir las funciones del proyecto al escribir.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Debug)]
pub struct Sym {
    pub name: String,
    pub file: u32,
    pub line: u32,
    pub kind: u8,   // 1 función, 2 tipo
    pub decl: bool, // solo declarada (un prototipo), sin cuerpo
}

#[derive(Default)]
pub struct Index {
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
    pub syms: Vec<Sym>, // por nombre
}

const MAX_FILES: usize = 30_000;
const MAX_SIZE: u64 = 1_500_000;
const SKIP_DIRS: &[&str] = &["target", "node_modules", "build", "dist", "vendor", "__pycache__", ".git", ".venv", "venv"];

/// Los ficheros del proyecto: con `rg --files` (que respeta .gitignore) o,
/// si no está, recorriendo la carpeta.
pub fn project_files(root: &Path) -> Vec<PathBuf> {
    if let Ok(out) = Command::new("rg").arg("--files").current_dir(root).output() {
        if out.status.success() || !out.stdout.is_empty() {
            return String::from_utf8_lossy(&out.stdout).lines().take(MAX_FILES).map(|l| root.join(l)).collect();
        }
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if !SKIP_DIRS.contains(&name.as_str()) {
                        stack.push(p);
                    }
                }
                Ok(t) if t.is_file() => out.push(p),
                _ => {}
            }
            if out.len() >= MAX_FILES {
                return out;
            }
        }
    }
    out
}

struct Lang {
    funcs: Vec<Regex>,
    types: Vec<Regex>,
    c_like: bool,
}

const C_WORDS: &[&str] = &[
    "if", "for", "while", "switch", "return", "sizeof", "else", "case", "new", "delete", "throw", "catch", "do", "typeof", "alignof", "defined",
    "static_assert", "assert", "using", "typedef", "operator", "synchronized", "lock", "foreach", "when", "await", "yield", "super", "this",
];

fn lang(ext: &str) -> Option<Lang> {
    let re = |s: &str| Regex::new(s).unwrap();
    let l = |funcs: &[&str], types: &[&str], c_like: bool| Lang { funcs: funcs.iter().map(|s| re(s)).collect(), types: types.iter().map(|s| re(s)).collect(), c_like };
    Some(match ext {
        "c" | "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "inl" | "m" | "mm" | "java" | "cs" | "d" => l(
            &[r"^[ \t]*(?:[A-Za-z_][\w:<>,\*&\[\] \t]*?[ \t\*&])([A-Za-z_~][\w:~]*)[ \t]*\("],
            &[r"^[ \t]*(?:typedef[ \t]+)?(?:public[ \t]+|private[ \t]+|abstract[ \t]+|final[ \t]+|static[ \t]+|sealed[ \t]+|partial[ \t]+)*(?:struct|class|enum(?:[ \t]+class)?|union|interface|namespace|record)[ \t]+([A-Za-z_]\w*)"],
            true,
        ),
        "rs" => l(
            &[r#"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:default[ \t]+|const[ \t]+|async[ \t]+|unsafe[ \t]+|extern[ \t]+"[^"]*"[ \t]+)*fn[ \t]+([A-Za-z_]\w*)"#, r"^[ \t]*macro_rules![ \t]*([A-Za-z_]\w*)"],
            &[r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:struct|enum|trait|type|mod|union)[ \t]+([A-Za-z_]\w*)"],
            false,
        ),
        "py" | "pyw" | "pyi" => l(&[r"^[ \t]*(?:async[ \t]+)?def[ \t]+([A-Za-z_]\w*)"], &[r"^[ \t]*class[ \t]+([A-Za-z_]\w*)"], false),
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" => l(
            &[
                r"(?:^|[^\w$.])function[ \t]*\*?[ \t]*([A-Za-z_$][\w$]*)",
                r"^[ \t]*(?:export[ \t]+)?(?:default[ \t]+)?(?:const|let|var)[ \t]+([A-Za-z_$][\w$]*)[ \t]*(?::[^=]+)?=[ \t]*(?:async[ \t]*)?(?:\([^)]*\)|[A-Za-z_$][\w$]*)[ \t]*(?::[^=]+)?=>",
                r"^[ \t]+(?:async[ \t]+|static[ \t]+|public[ \t]+|private[ \t]+|protected[ \t]+|readonly[ \t]+|get[ \t]+|set[ \t]+)*([A-Za-z_$][\w$]*)[ \t]*\([^)]*\)[ \t]*(?::[^{;]+)?\{",
            ],
            &[r"^[ \t]*(?:export[ \t]+)?(?:default[ \t]+)?(?:abstract[ \t]+)?(?:class|interface|enum|type|namespace)[ \t]+([A-Za-z_$][\w$]*)"],
            true,
        ),
        "go" => l(&[r"^func[ \t]+(?:\([^)]*\)[ \t]*)?([A-Za-z_]\w*)"], &[r"^type[ \t]+([A-Za-z_]\w*)"], false),
        "php" => l(&[r"function[ \t]+&?([A-Za-z_]\w*)"], &[r"^[ \t]*(?:abstract[ \t]+|final[ \t]+)*(?:class|interface|trait|enum)[ \t]+([A-Za-z_]\w*)"], false),
        "rb" => l(&[r"^[ \t]*def[ \t]+(?:self\.)?([A-Za-z_][\w?!]*)"], &[r"^[ \t]*(?:class|module)[ \t]+([A-Z]\w*)"], false),
        "lua" => l(&[r"function[ \t]+([A-Za-z_][\w.:]*)", r"^[ \t]*(?:local[ \t]+)?([A-Za-z_]\w*)[ \t]*=[ \t]*function"], &[], false),
        "sh" | "bash" | "zsh" | "ksh" => l(&[r"^[ \t]*(?:function[ \t]+)?([A-Za-z_][\w-]*)[ \t]*\(\)", r"^[ \t]*function[ \t]+([A-Za-z_][\w-]*)"], &[], false),
        "kt" | "kts" => l(
            &[r"\bfun[ \t]+(?:<[^>]*>[ \t]*)?(?:[\w.]+\.)?([A-Za-z_]\w*)[ \t]*\("],
            &[r"^[ \t]*(?:\w+[ \t]+)*(?:class|object|interface)[ \t]+([A-Za-z_]\w*)"],
            false,
        ),
        "swift" => l(&[r"\bfunc[ \t]+([A-Za-z_]\w*)"], &[r"^[ \t]*(?:\w+[ \t]+)*(?:class|struct|enum|protocol|extension)[ \t]+([A-Za-z_]\w*)"], false),
        "pl" | "pm" => l(&[r"^[ \t]*sub[ \t]+([A-Za-z_]\w*)"], &[r"^[ \t]*package[ \t]+([\w:]+)"], false),
        "zig" => l(&[r"\bfn[ \t]+([A-Za-z_]\w*)"], &[r"^[ \t]*(?:pub[ \t]+)?const[ \t]+([A-Za-z_]\w*)[ \t]*=[ \t]*(?:struct|enum|union)"], false),
        _ => return None,
    })
}

/// Lo que define un texto de ese tipo de fichero: (nombre, línea, clase, solo declarado).
#[cfg(test)]
pub fn scan(ext: &str, text: &str) -> Vec<(String, u32, u8, bool)> {
    let Some(lang) = lang(ext) else { return vec![] };
    scan_with(&lang, text)
}

fn scan_with(lang: &Lang, text: &str) -> Vec<(String, u32, u8, bool)> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.len() > 400 {
            continue;
        }
        let t = line.trim_start();
        if t.is_empty() || t.starts_with("//") || t.starts_with('#') && lang.c_like || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        let mut found = false;
        for re in &lang.types {
            if let Some(c) = re.captures(line) {
                let name = c[1].to_string();
                // Un `struct x *p;` usa el tipo, no lo define.
                let rest = &line[c.get(0).unwrap().end()..];
                let uses = lang.c_like && !rest.contains('{') && (rest.trim_end().ends_with(';') || rest.contains('(') || rest.contains('*')) && !t.starts_with("typedef");
                if !uses {
                    out.push((name, i as u32, 2, false));
                    found = true;
                }
                break;
            }
        }
        if found {
            continue;
        }
        for re in &lang.funcs {
            if let Some(c) = re.captures(line) {
                let m = c.get(1).unwrap();
                let name = m.as_str().rsplit("::").next().unwrap_or("").to_string();
                if name.is_empty() {
                    break;
                }
                if lang.c_like {
                    let before = &line[..m.start()];
                    if C_WORDS.contains(&name.as_str())
                        || before.contains('=')
                        || before.contains('(')
                        || before.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| matches!(w, "return" | "else" | "new" | "throw" | "delete" | "case" | "goto" | "await"))
                    {
                        break;
                    }
                }
                let decl = line.trim_end().ends_with(';');
                out.push((name, i as u32, 1, decl));
                break;
            }
        }
    }
    out
}

/// Empieza a indexar la carpeta en otro hilo.
pub fn spawn(root: PathBuf, ctx: egui::Context) -> Receiver<Index> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut index = Index { root: root.clone(), ..Default::default() };
        let mut langs: std::collections::HashMap<String, Option<Lang>> = Default::default();
        for path in project_files(&root) {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let Some(lang) = langs.entry(ext.clone()).or_insert_with(|| lang(&ext)) else { continue };
            if std::fs::metadata(&path).map(|m| m.len() > MAX_SIZE).unwrap_or(true) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let found = scan_with(lang, &text);
            if found.is_empty() {
                continue;
            }
            let file = index.files.len() as u32;
            index.files.push(path);
            index.syms.extend(found.into_iter().map(|(name, line, kind, decl)| Sym { name, file, line, kind, decl }));
        }
        index.syms.sort_by(|a, b| a.name.cmp(&b.name).then(a.decl.cmp(&b.decl)));
        let _ = tx.send(index);
        ctx.request_repaint();
    });
    rx
}

impl Index {
    /// Lo que se llama exactamente así.
    pub fn find(&self, name: &str) -> &[Sym] {
        let a = self.syms.partition_point(|s| s.name.as_str() < name);
        let b = a + self.syms[a..].partition_point(|s| s.name == name);
        &self.syms[a..b]
    }

    /// Los nombres que empiezan así (sin distinguir mayúsculas), sin repetir.
    pub fn starting(&self, prefix: &str, max: usize) -> Vec<&Sym> {
        let p = prefix.to_lowercase();
        let mut out: Vec<&Sym> = Vec::new();
        let mut last = "";
        for s in &self.syms {
            if s.name.len() >= p.len() && s.name.is_char_boundary(p.len()) && s.name[..p.len()].eq_ignore_ascii_case(&p) && s.name != last && s.name != prefix {
                last = &s.name;
                out.push(s);
                if out.len() >= max {
                    break;
                }
            }
        }
        out
    }

    pub fn path(&self, s: &Sym) -> &Path {
        &self.files[s.file as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_definitions() {
        let c = scan("c", "#include <x.h>\nint suma(int a, int b);\nstatic void *crea(void)\n{\n    if (x) return f(1);\n    y = g(2);\n}\nstruct punto { int x; };\nstruct punto *p;\n");
        let names: Vec<(&str, u8, bool)> = c.iter().map(|s| (s.0.as_str(), s.2, s.3)).collect();
        assert_eq!(names, vec![("suma", 1, true), ("crea", 1, false), ("punto", 2, false)]);
        let r = scan("rs", "pub fn uno() {}\nimpl X {\n    pub(crate) async fn dos(&self) {}\n}\nstruct Tres;\n");
        assert_eq!(r.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), vec!["uno", "dos", "Tres"]);
        let p = scan("py", "class A:\n    def m(self):\n        pass\n");
        assert_eq!(p.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), vec!["A", "m"]);
    }
}
