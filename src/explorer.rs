//! El explorador de archivos de la barra lateral: el árbol de la carpeta del
//! proyecto, que se lee según se abren sus carpetas.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
}

pub struct Row {
    pub entry: Entry,
    pub depth: usize,
    pub open: bool,
}

pub struct Explorer {
    pub root: PathBuf,
    pub expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, Vec<Entry>>,
    pub scroll: f32,
    pub selected: Option<PathBuf>,
    /// Ver los ocultos (los que empiezan por punto).
    pub hidden: bool,
}

fn read_dir(dir: &Path) -> Vec<Entry> {
    let mut v: Vec<Entry> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| {
                    let path = e.path();
                    let dir = path.is_dir();
                    Entry { name: e.file_name().to_string_lossy().into_owned(), path, dir }
                })
                .filter(|e| e.name != ".git")
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

impl Explorer {
    pub fn new(root: PathBuf) -> Self {
        Self { root, expanded: HashSet::new(), cache: HashMap::new(), scroll: 0.0, selected: None, hidden: true }
    }

    pub fn set_root(&mut self, root: PathBuf) {
        let hidden = self.hidden;
        *self = Self::new(root);
        self.hidden = hidden;
    }

    /// Vuelve a leer las carpetas (tras crear, renombrar o borrar).
    pub fn refresh(&mut self) {
        self.cache.clear();
    }

    pub fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
    }

    /// Abre las carpetas que llevan hasta `path`.
    pub fn reveal(&mut self, path: &Path) {
        let mut p = path.parent();
        while let Some(dir) = p {
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
            p = dir.parent();
        }
        self.selected = Some(path.to_path_buf());
    }

    pub fn rows(&mut self) -> Vec<Row> {
        let mut out = Vec::new();
        let root = self.root.clone();
        self.walk(&root, 0, &mut out);
        out
    }

    fn walk(&mut self, dir: &Path, depth: usize, out: &mut Vec<Row>) {
        if !self.cache.contains_key(dir) {
            self.cache.insert(dir.to_path_buf(), read_dir(dir));
        }
        let entries = self.cache[dir].clone();
        for e in entries {
            if !self.hidden && e.name.starts_with('.') {
                continue;
            }
            let open = e.dir && self.expanded.contains(&e.path);
            let path = e.path.clone();
            out.push(Row { entry: e, depth, open });
            if open && depth < 40 {
                self.walk(&path, depth + 1, out);
            }
        }
    }
}
