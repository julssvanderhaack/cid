//! El índice del proyecto: las funciones y los tipos que define cada fichero
//! de código, encontrados con expresiones regulares por lenguaje. Se hace en
//! otro hilo. Sirve para ir a una definición cuando no hay servidor LSP y
//! para sugerir las funciones del proyecto al escribir.

use regex::Regex;
use std::path::{Path, PathBuf};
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
    #[cfg(test)]
    pub scanned: usize,
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
    pub syms: Vec<Sym>, // por nombre
    /// Todos los ficheros del proyecto (para «Abrir rápido»), también los que
    /// no definen nada: README, Makefile, imágenes, datos…
    pub all: Vec<PathBuf>,
}

pub const MAX_FILES: usize = 30_000;
const MAX_SIZE: u64 = 1_500_000;
const SKIP_DIRS: &[&str] = &["target", "node_modules", "build", "dist", "vendor", "__pycache__", ".git", ".venv", "venv"];

/// Los ficheros del proyecto, como los da `rg --files` pero sin ripgrep:
/// sin los ocultos, sin lo que dice .gitignore (y .ignore) y sin las carpetas
/// de compilados y dependencias.
pub fn project_files(root: &Path) -> Vec<PathBuf> {
    walk_files(root, None)
}

fn walk_files(root: &Path, subtree: Option<&Path>) -> Vec<PathBuf> {
    let subtree = subtree.map(Path::to_owned);
    let walk = ignore::WalkBuilder::new(root)
        .require_git(false)
        .filter_entry(move |e| subtree.as_ref().is_none_or(|p| p.starts_with(e.path()) || e.path().starts_with(p))
            && !(e.file_type().is_some_and(|t| t.is_dir()) && e.depth() > 0 && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref())))
        .build();
    walk.flatten().filter(|e| e.file_type().is_some_and(|t| t.is_file())).map(|e| e.into_path()).take(MAX_FILES).collect()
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
        "adb" | "ads" | "ada" => l(
            &[r"(?i)^[ \t]*(?:overriding[ \t]+|not[ \t]+overriding[ \t]+)?(?:procedure|function|entry)[ \t]+([A-Za-z][\w.]*)"],
            &[r"(?i)^[ \t]*(?:package(?:[ \t]+body)?|type|subtype|task(?:[ \t]+(?:type|body))?|protected(?:[ \t]+(?:type|body))?)[ \t]+([A-Za-z][\w.]*)"],
            false,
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

type Symbols = Vec<(String, u32, u8, bool)>;

/// Solo el trabajador conserva los resultados por ruta y las expresiones
/// compiladas. La interfaz recibe una vista ordenada, lista para consultar.
#[derive(Default)]
struct Builder {
    files: std::collections::BTreeMap<PathBuf, Symbols>,
    langs: std::collections::HashMap<String, Option<Lang>>,
    #[cfg(test)]
    scanned: usize,
}

impl Builder {
    fn read(&mut self, path: PathBuf) {
        let symbols = self.files.entry(path.clone()).or_default();
        symbols.clear();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let Some(lang) = self.langs.entry(ext.clone()).or_insert_with(|| lang(&ext)) else { return };
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_SIZE) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else { return };
        #[cfg(test)]
        { self.scanned += 1; }
        *symbols = scan_with(lang, &text);
    }

    fn update(&mut self, root: &Path, changes: &std::collections::BTreeSet<PathBuf>) {
        #[cfg(test)]
        { self.scanned = 0; }
        let full = changes.is_empty() || changes.iter().any(|p| {
            (self.files.len() >= MAX_FILES && !(self.files.contains_key(p) && p.is_file()))
                || matches!(p.file_name().and_then(|s| s.to_str()), Some(".ignore" | ".gitignore"))
                || p.ends_with(".git/info/exclude") || p == root
        });
        if !full {
            let initial = self.files.len();
            for path in changes {
                if !path.starts_with(root) {
                    continue;
                }
                if self.files.contains_key(path) && path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    self.read(path.clone());
                } else {
                    // En altas y movimientos, recorrer solo los padres y el
                    // subárbol afectado para aplicar las mismas exclusiones.
                    self.files.retain(|p, _| !p.starts_with(path));
                    if path.exists() {
                        for file in walk_files(root, Some(path)) {
                            self.read(file);
                        }
                    }
                }
            }
            if self.files.len() < MAX_FILES || self.files.len() == initial {
                return;
            }
        }
        self.files.clear();
        for path in project_files(root) {
            self.read(path);
        }
    }

    fn snapshot(&self, root: &Path) -> Index {
        let mut index = Index { root: root.to_owned(), ..Default::default() };
        #[cfg(test)]
        { index.scanned = self.scanned; }
        for (path, found) in &self.files {
            index.all.push(path.clone());
            if !found.is_empty() {
                let file = index.files.len() as u32;
                index.files.push(path.clone());
                index.syms.extend(found.iter().map(|(name, line, kind, decl)| Sym {
                    name: name.clone(), file, line: *line, kind: *kind, decl: *decl,
                }));
            }
        }
        index.syms.sort_by(|a, b| a.name.cmp(&b.name).then(a.decl.cmp(&b.decl)));
        index
    }
}

pub struct Worker {
    tx: std::sync::mpsc::Sender<(u64, PathBuf)>,
    rx: Receiver<(u64, Index)>,
    revision: u64,
}

impl Worker {
    pub fn spawn(root: PathBuf, ctx: egui::Context) -> Self {
        let (tx, requests) = channel::<(u64, PathBuf)>();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            let mut builder = Builder::default();
            let mut revision = 0;
            let mut paths = std::collections::BTreeSet::new();
            loop {
                builder.update(&root, &paths);
                paths.clear();
                if results.send((revision, builder.snapshot(&root))).is_err() {
                    break;
                }
                ctx.request_repaint();
                let Ok((id, path)) = requests.recv() else { break };
                revision = id;
                paths.insert(path);
                // Agrupar guardados contiguos sin retrasar indefinidamente el índice.
                std::thread::sleep(std::time::Duration::from_millis(4));
                for (id, path) in requests.try_iter() {
                    revision = id;
                    paths.insert(path);
                }
            }
        });
        Self { tx, rx, revision: 0 }
    }

    pub fn changed(&mut self, path: &Path) -> bool {
        self.revision += 1;
        self.tx.send((self.revision, path.to_owned())).is_ok()
    }

    pub fn poll(&self) -> Option<Index> {
        self.rx.try_iter().find_map(|(id, index)| (id == self.revision).then_some(index))
    }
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
    fn cambios_equivalen_a_reconstruir() {
        let root = std::env::temp_dir().join(format!("cid-ix-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let a = root.join("a.rs");
        let b = root.join("b.rs");
        let c = root.join("c.rs");
        let ignore = root.join(".gitignore");
        std::fs::write(&a, "fn uno() {}").unwrap();
        std::fs::write(&b, "fn dos() {}").unwrap();
        let mut builder = Builder::default();
        builder.update(&root, &Default::default());
        let check = |builder: &mut Builder, paths: &[&Path]| {
            builder.update(&root, &paths.iter().map(|p| p.to_path_buf()).collect());
            let mut reference = Builder::default();
            reference.update(&root, &Default::default());
            assert_eq!(builder.files, reference.files);
            let ix = builder.snapshot(&root);
            assert_eq!(ix.all, reference.snapshot(&root).all);
            for symbol in &ix.syms {
                assert!(reference.files[ix.path(symbol)].iter().any(|s| s.0 == symbol.name && s.1 == symbol.line));
            }
        };
        std::fs::write(&a, "fn editada() {}").unwrap();
        check(&mut builder, &[&a, &a]);
        assert_eq!(builder.scanned, 1);
        assert!(builder.snapshot(&root).find("uno").is_empty());
        std::fs::rename(&b, &c).unwrap();
        check(&mut builder, &[&b, &c]);
        std::fs::remove_file(&c).unwrap();
        check(&mut builder, &[&c]);
        std::fs::write(&ignore, "b.rs\n").unwrap();
        check(&mut builder, &[&ignore]);
        std::fs::write(&b, "fn ignorada() {}").unwrap();
        check(&mut builder, &[&b]);
        assert!(!builder.files.contains_key(&b));
        std::fs::remove_file(&ignore).unwrap();
        check(&mut builder, &[&ignore]);
        let dir = root.join("nuevo");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("texto.txt"), "texto").unwrap();
        std::fs::write(dir.join("otro.rs"), "fn otra() {}").unwrap();
        check(&mut builder, &[&dir]);
        let moved = root.join("movido");
        std::fs::rename(&dir, &moved).unwrap();
        check(&mut builder, &[&dir, &moved]);
        std::fs::remove_dir_all(&moved).unwrap();
        check(&mut builder, &[&moved]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn descarta_resultados_anteriores() {
        let (tx, _requests) = channel();
        let (results, rx) = channel();
        let mut worker = Worker { tx, rx, revision: 0 };
        results.send((0, Index::default())).unwrap();
        assert!(worker.changed(Path::new("a.rs")));
        assert!(worker.poll().is_none());
        results.send((1, Index::default())).unwrap();
        assert!(worker.poll().is_some());
    }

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
