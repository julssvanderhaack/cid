//! El explorador de archivos de la barra lateral: el árbol de la carpeta del
//! proyecto, que se lee según se abren sus carpetas.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Cómo se ordenan las filas del explorador. Las carpetas van siempre primero;
/// dentro de cada grupo manda esto.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SortBy {
    #[default]
    Name,
    /// Las modificadas más recientemente primero.
    Date,
    /// Por extensión y, a igualdad, por nombre.
    Kind,
}

impl SortBy {
    pub fn key(self) -> &'static str {
        match self {
            SortBy::Name => "name",
            SortBy::Date => "date",
            SortBy::Kind => "kind",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "date" => SortBy::Date,
            "kind" => SortBy::Kind,
            _ => SortBy::Name,
        }
    }
}

/// Qué información se enseña a la derecha de cada fila del explorador.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ExplorerInfo {
    /// La fecha y la hora de modificación.
    #[default]
    Date,
    /// El tamaño del fichero.
    Size,
    /// Nada.
    None,
}

impl ExplorerInfo {
    pub fn key(self) -> &'static str {
        match self {
            ExplorerInfo::Date => "date",
            ExplorerInfo::Size => "size",
            ExplorerInfo::None => "none",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "size" => ExplorerInfo::Size,
            "none" => ExplorerInfo::None,
            _ => ExplorerInfo::Date,
        }
    }
}

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
    pub mtime: Option<SystemTime>,
    /// La fecha y la hora de modificación (`dd/mm/aaaa HH:MM`).
    pub full_date: String,
    /// El tamaño en bytes (solo en los ficheros; las carpetas no lo tienen).
    pub size: Option<u64>,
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
    pub sort: SortBy,
    pub reverse: bool,
}

fn stamp(mtime: Option<SystemTime>) -> String {
    let parts = mtime
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .and_then(crate::sys::local_ymdhm);
    match parts {
        Some([y, m, d, h, min]) => format!("{d:02}/{m:02}/{y:04} {h:02}:{min:02}"),
        None => String::new(),
    }
}

fn read_dir(dir: &Path) -> Vec<Entry> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| {
                    let path = e.path();
                    let meta = std::fs::metadata(&path).ok();
                    let dir = meta.as_ref().is_some_and(|m| m.is_dir());
                    let size = meta.as_ref().filter(|m| !m.is_dir()).map(|m| m.len());
                    let mtime = meta.and_then(|m| m.modified().ok());
                    let full_date = stamp(mtime);
                    Entry { name: e.file_name().to_string_lossy().into_owned(), path, dir, mtime, full_date, size }
                })
                .filter(|e| e.name != ".git")
                .collect()
        })
        .unwrap_or_default()
}

fn name_cmp(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name))
}

fn kind_cmp(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    let ext = |e: &Entry| Path::new(&e.name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    ext(a).cmp(&ext(b)).then_with(|| name_cmp(a, b))
}

fn sort_entries(v: &mut [Entry], sort: SortBy, reverse: bool) {
    v.sort_by(|a, b| {
        let dirs = b.dir.cmp(&a.dir);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        match sort {
            SortBy::Name => {
                let o = name_cmp(a, b);
                if reverse { o.reverse() } else { o }
            }
            SortBy::Kind => {
                let o = kind_cmp(a, b);
                if reverse { o.reverse() } else { o }
            }
            SortBy::Date => {
                let o = match (a.mtime, b.mtime) {
                    (Some(x), Some(y)) => {
                        let o = y.cmp(&x);
                        if reverse { o.reverse() } else { o }
                    }
                    // Sin fecha, al final.
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                };
                o.then_with(|| name_cmp(a, b))
            }
        }
    });
}

impl Explorer {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            expanded: HashSet::new(),
            cache: HashMap::new(),
            scroll: 0.0,
            selected: None,
            hidden: true,
            sort: SortBy::Name,
            reverse: false,
        }
    }

    pub fn set_root(&mut self, root: PathBuf) {
        let (hidden, sort, reverse) = (self.hidden, self.sort, self.reverse);
        *self = Self::new(root);
        self.hidden = hidden;
        self.sort = sort;
        self.reverse = reverse;
    }

    /// Cambia el orden. Si cambia de verdad, se vuelven a leer las carpetas:
    /// el orden se guarda ya aplicado en la caché.
    pub fn set_sort(&mut self, sort: SortBy, reverse: bool) {
        if self.sort != sort || self.reverse != reverse {
            self.sort = sort;
            self.reverse = reverse;
            self.cache.clear();
        }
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
            let mut entries = read_dir(dir);
            sort_entries(&mut entries, self.sort, self.reverse);
            self.cache.insert(dir.to_path_buf(), entries);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cid-explorer-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file_at(dir: &Path, name: &str, secs: u64) {
        let p = dir.join(name);
        std::fs::write(&p, b"x").unwrap();
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }

    fn row_names(ex: &mut Explorer, files_only: bool) -> Vec<String> {
        ex.rows().into_iter().filter(|r| !files_only || !r.entry.dir).map(|r| r.entry.name).collect()
    }

    #[test]
    fn sorts_by_name_kind_and_date() {
        let root = temp_root("sort");
        std::fs::create_dir(root.join("zeta")).unwrap();
        std::fs::create_dir(root.join("alfa")).unwrap();
        file_at(&root, "b.txt", 200);
        file_at(&root, "a.rs", 300);
        file_at(&root, "c.rs", 100);

        let mut ex = Explorer::new(root.clone());
        assert_eq!(row_names(&mut ex, false), ["alfa", "zeta", "a.rs", "b.txt", "c.rs"]);
        ex.set_sort(SortBy::Name, true);
        assert_eq!(row_names(&mut ex, false), ["zeta", "alfa", "c.rs", "b.txt", "a.rs"]);
        ex.set_sort(SortBy::Kind, false);
        assert_eq!(row_names(&mut ex, false), ["alfa", "zeta", "a.rs", "c.rs", "b.txt"]);
        ex.set_sort(SortBy::Date, false);
        assert_eq!(row_names(&mut ex, true), ["a.rs", "b.txt", "c.rs"]);
        ex.set_sort(SortBy::Date, true);
        assert_eq!(row_names(&mut ex, true), ["c.rs", "b.txt", "a.rs"]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn entries_carry_dates() {
        let root = temp_root("dates");
        file_at(&root, "uno.txt", 1_700_000_000);
        let mut ex = Explorer::new(root.clone());
        let rows = ex.rows();
        let e = &rows[0].entry;
        assert_eq!(e.full_date.len(), 16, "{}", e.full_date);
        assert_eq!(e.full_date.chars().nth(2), Some('/'));
        assert_eq!(e.full_date.chars().nth(10), Some(' '));
        assert_eq!(e.size, Some(1));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn info_round_trips_and_defaults_to_date() {
        for info in [ExplorerInfo::Date, ExplorerInfo::Size, ExplorerInfo::None] {
            assert_eq!(ExplorerInfo::from_key(info.key()), info);
        }
        assert_eq!(ExplorerInfo::from_key("otra cosa"), ExplorerInfo::Date);
        assert_eq!(ExplorerInfo::default(), ExplorerInfo::Date);
    }
}
