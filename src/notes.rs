//! Las notas: un botón más en la barra lateral, al estilo de OneNote. Cada
//! página es un HTML (con formato: tipografías, colores, tablas, imágenes...)
//! en `~/.local/share/cid/notas/`, en carpetas; la misma carpeta para todas
//! las ventanas de Cid, así que se comparten: se guardan solas y las demás las
//! recargan. Las notas en Markdown de antes se pasan solas al formato nuevo.
//! Al pegar en un Markdown cualquiera, las imágenes se guardan en `imagenes/`,
//! las tablas se vuelven tablas y las direcciones, enlaces.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::widgets::{draw_icon, elide, field, icon_button, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Stroke, StrokeKind, Ui};
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug)]
pub struct Note {
    pub path: PathBuf,
    pub title: String,
    pub snippet: String,
    /// Todo el texto, en minúsculas, para buscar.
    pub text: String,
    pub modified: SystemTime,
}

#[derive(Default)]
pub struct Notes {
    pub list: Vec<Note>,
    /// Las carpetas (subcarpetas incluidas), ordenadas.
    pub folders: Vec<PathBuf>,
    pub collapsed: std::collections::HashSet<PathBuf>,
    /// La carpeta elegida: ahí van las páginas nuevas.
    pub folder: Option<PathBuf>,
    last_scan: Option<Instant>,
    pub filter: String,
    /// Por documento: (versión, desde cuándo) para guardarlas solas.
    idle: HashMap<u64, (u64, Instant)>,
    cache: HashMap<PathBuf, (SystemTime, Note)>,
    migrated: bool,
    /// La página que se arrastra a otra carpeta.
    drag: Option<PathBuf>,
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let d = base.join("cid/notas");
    // Como open_path: con la ruta real, para que las rutas coincidan.
    d.canonicalize().unwrap_or(d)
}

/// Una página de las notas: un HTML dentro de la carpeta (no en la papelera).
pub fn is_note(p: &Path) -> bool {
    let root = dir();
    p.extension().is_some_and(|e| e == "html")
        && p.strip_prefix(&root).is_ok_and(|rel| !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.') || c.as_os_str() == "imagenes"))
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "imagenes"
}

fn walk(d: &Path, folders: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !skip_dir(&name) {
                folders.push(p.clone());
                walk(&p, folders, files);
            }
        } else if p.extension().is_some_and(|x| x == "html") {
            files.push(p);
        }
    }
}

fn read_note(path: &Path, modified: SystemTime) -> Option<Note> {
    let html = std::fs::read_to_string(path).ok()?;
    let page = crate::rich::html::page_from_html(&html);
    let title = page.title();
    let text = page.plain();
    let snippet: String = text.lines().map(str::trim).filter(|l| !l.is_empty()).take(2).collect::<Vec<_>>().join(" · ").chars().take(120).collect();
    Some(Note { path: path.to_path_buf(), title: if title.is_empty() { tr("Nota sin título").into_owned() } else { title.clone() }, snippet, text: format!("{title}\n{text}").to_lowercase(), modified })
}

/// Las notas en Markdown de antes pasan a páginas con formato (el Markdown se
/// guarda en `.markdown/`, por si acaso).
fn migrate() -> Vec<(String, String)> {
    let root = dir();
    let mut renamed = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !skip_dir(&name) {
                    stack.push(p);
                }
                continue;
            }
            if p.extension().is_none_or(|x| x != "md") {
                continue;
            }
            let Ok(md) = std::fs::read_to_string(&p) else { continue };
            let html = crate::print::md_to_html(&md);
            let mut frag = crate::rich::html::fragment_from_html(&html);
            // El primer título es el de la página.
            let title = match frag.first() {
                Some(crate::rich::model::Block::Text(t)) if matches!(t.kind, crate::rich::model::Kind::H1 | crate::rich::model::Kind::H2) => {
                    let s = t.text();
                    frag.remove(0);
                    s
                }
                _ => p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            let created = std::fs::metadata(&p).and_then(|m| m.modified()).ok().map(human_time).unwrap_or_default();
            let mut page = crate::rich::model::Page::new(&title, &created);
            page.blocks.truncate(1);
            page.blocks.extend(frag);
            page.fix();
            let to = p.with_extension("html");
            if to.exists() || std::fs::write(&to, crate::rich::html::page_html(&page)).is_err() {
                continue;
            }
            let keep = root.join(".markdown");
            let _ = std::fs::create_dir_all(&keep);
            let _ = std::fs::rename(&p, keep.join(&name));
            let rel = |x: &Path| x.strip_prefix(&root).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
            renamed.push((rel(&p), rel(&to)));
        }
    }
    renamed
}

/// «2026-12-08 10:30» de una hora del sistema.
pub fn human_time(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    Command::new("date").args(["-d", &format!("@{secs}"), "+%Y-%m-%d %H:%M"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Copia las imágenes de una página a `imagenes/` de otra carpeta (al moverla).
fn carry_images(page_file: &Path, from_dir: &Path, to_dir: &Path) {
    let Ok(html) = std::fs::read_to_string(page_file) else { return };
    let page = crate::rich::html::page_from_html(&html);
    for b in &page.blocks {
        if let crate::rich::model::Block::Image(im) = b {
            if im.src.contains("://") || im.src.starts_with('/') {
                continue;
            }
            let src = from_dir.join(&im.src);
            let dst = to_dir.join(&im.src);
            if src.exists() && !dst.exists() {
                if let Some(parent) = dst.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::copy(&src, &dst);
            }
        }
    }
}
/// «20261208-101530», con la hora local.
pub fn stamp() -> String {
    Command::new("date")
        .arg("+%Y%m%d-%H%M%S")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs().to_string()).unwrap_or_default())
}

fn unescape(s: &str) -> String {
    s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

fn cell(s: &str) -> String {
    let re = Regex::new(r"(?s)<[^>]*>").unwrap();
    let src = s.replace("<br>", " ").replace("<br/>", " ");
    let t = re.replace_all(&src, "");
    unescape(t.split_whitespace().collect::<Vec<_>>().join(" ").trim()).replace('|', "\\|")
}

fn md_table(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        let mut cells = r.clone();
        cells.resize(cols, String::new());
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
        if i == 0 {
            out.push_str(&format!("|{}\n", " --- |".repeat(cols)));
        }
    }
    out
}

/// Las tablas de un trozo de HTML (lo que copia el navegador o una hoja de cálculo).
pub fn html_tables(html: &str) -> Option<String> {
    let table = Regex::new(r"(?is)<table\b.*?</table>").unwrap();
    let tr_ = Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap();
    let td = Regex::new(r"(?is)<t[dh]\b[^>]*>(.*?)</t[dh]>").unwrap();
    let mut out = Vec::new();
    for t in table.find_iter(html) {
        let rows: Vec<Vec<String>> = tr_.captures_iter(t.as_str()).map(|r| td.captures_iter(&r[1]).map(|c| cell(&c[1])).collect::<Vec<_>>()).filter(|r| !r.is_empty()).collect();
        if !rows.is_empty() {
            out.push(md_table(&rows));
        }
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

/// Texto con tabuladores en varias líneas (de una hoja de cálculo) → tabla.
pub fn tsv_table(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.trim_end_matches(['\n', '\r']).lines().collect();
    if lines.len() < 2 || !lines.iter().all(|l| l.contains('\t')) {
        return None;
    }
    let rows: Vec<Vec<String>> = lines.iter().map(|l| l.trim_end_matches('\r').split('\t').map(|c| c.trim().replace('|', "\\|")).collect()).collect();
    Some(md_table(&rows))
}

pub fn is_url(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("http://") || s.starts_with("https://") || s.starts_with("mailto:") || s.starts_with("ftp://")) && !s.contains(char::is_whitespace)
}

/// Un enlace solo en el HTML: (texto, dirección).
fn html_link(html: &str) -> Option<(String, String)> {
    if html.to_lowercase().matches("<a ").count() != 1 {
        return None;
    }
    let re = Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a>"#).unwrap();
    let c = re.captures(html)?;
    let text = cell(&c[2]);
    let rest = cell(&re.replace(html, ""));
    rest.trim().is_empty().then(|| (text, unescape(&c[1])))
}

pub fn clip_types() -> Vec<String> {
    Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn clip(mime: &str) -> Option<Vec<u8>> {
    Command::new("wl-paste").args(["--no-newline", "-t", mime]).output().ok().filter(|o| o.status.success() && !o.stdout.is_empty()).map(|o| o.stdout)
}

impl App {
    /// Si el documento activo admite el pegado «rico» (notas y Markdown con ruta).
    pub fn rich_paste_doc(&self) -> bool {
        self.doc().is_some_and(|d| d.path.is_some() && d.remote.is_none() && !d.is_media() && matches!(self.syntax_name(d).as_str(), "Markdown" | "MultiMarkdown"))
    }

    /// Pegar en una nota. `text` es lo que trae egui (None si solo hay una imagen).
    /// Devuelve false si no hay nada especial y debe pegarse tal cual.
    pub fn rich_paste(&mut self, text: Option<&str>) -> bool {
        let types = clip_types();
        let has_text = types.iter().any(|t| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING");
        // Una imagen: se guarda junto a la nota.
        if let Some(mime) = types.iter().find(|t| t.starts_with("image/")).cloned() {
            if text.is_none() || !types.iter().any(|t| t == "text/html") || clip("text/html").is_some_and(|h| String::from_utf8_lossy(&h).to_lowercase().contains("<img")) || !has_text {
                if let Some(bytes) = clip(&mime) {
                    let ext = match mime.as_str() {
                        "image/jpeg" | "image/jpg" => "jpg",
                        "image/gif" => "gif",
                        "image/webp" => "webp",
                        "image/bmp" => "bmp",
                        "image/svg+xml" => "svg",
                        _ => "png",
                    };
                    let Some(base) = self.doc().and_then(|d| d.path.as_ref()).and_then(|p| p.parent()).map(Path::to_path_buf) else { return false };
                    let name = format!("img-{}.{ext}", stamp());
                    let dirp = base.join("imagenes");
                    let _ = std::fs::create_dir_all(&dirp);
                    let mut file = dirp.join(&name);
                    let mut k = 1;
                    while file.exists() {
                        file = dirp.join(format!("img-{}-{k}.{ext}", stamp()));
                        k += 1;
                    }
                    if std::fs::write(&file, bytes).is_ok() {
                        let rel = format!("imagenes/{}", file.file_name().unwrap().to_string_lossy());
                        self.edit(|d| d.insert_text(&format!("![]({rel})\n")));
                        return true;
                    }
                }
            }
        }
        let Some(text) = text else { return false };
        // Una tabla.
        if types.iter().any(|t| t == "text/html") {
            if let Some(html) = clip("text/html").map(|h| String::from_utf8_lossy(&h).into_owned()) {
                if let Some(md) = html_tables(&html) {
                    self.edit(|d| d.insert_text(&format!("\n{md}\n")));
                    return true;
                }
                if let Some((label, url)) = html_link(&html) {
                    let label = if label.is_empty() { url.clone() } else { label };
                    self.edit(|d| d.insert_text(&format!("[{label}]({url})")));
                    return true;
                }
            }
        }
        if let Some(md) = tsv_table(text) {
            self.edit(|d| d.insert_text(&format!("\n{md}\n")));
            return true;
        }
        // Una dirección: enlace (con lo elegido como texto, si hay).
        if is_url(text) {
            let url = text.trim().to_string();
            let sel = self.doc().and_then(|d| d.selected_text()).filter(|s| !s.contains('\n') && !s.trim().is_empty());
            let md = match sel {
                Some(s) => format!("[{s}]({url})"),
                None => format!("<{url}>"),
            };
            self.edit(|d| d.insert_text(&md));
            return true;
        }
        false
    }

    pub fn new_note(&mut self) {
        let d = self.notes.folder.clone().filter(|f| f.is_dir()).unwrap_or_else(dir);
        self.new_note_in(d);
    }

    pub fn new_note_in(&mut self, d: PathBuf) {
        let _ = std::fs::create_dir_all(&d);
        let st = stamp();
        let mut p = d.join(format!("nota-{st}.html"));
        let mut k = 1;
        while p.exists() {
            p = d.join(format!("nota-{st}-{k}.html"));
            k += 1;
        }
        let page = crate::rich::model::Page::new("", &crate::rich::view::stamp_human());
        if std::fs::write(&p, crate::rich::html::page_html(&page)).is_err() {
            return;
        }
        self.notes.last_scan = None;
        self.notes.folder = Some(d);
        self.open_note(p);
    }

    pub fn open_note(&mut self, p: PathBuf) {
        self.open_path(&p);
        let real = p.canonicalize().unwrap_or(p);
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(real.as_path())) {
            self.active = i;
        }
        self.focus = crate::app::Focus::Editor;
    }

    /// Guarda una nota abierta (si tiene cambios).
    pub fn save_note_doc(&mut self, i: usize) {
        if let Some(nv) = self.docs.get_mut(i).and_then(|d| d.note.as_mut()) {
            if nv.dirty {
                if let Err(e) = nv.save() {
                    self.say(format!("{} {e}", tr("No se pudo guardar la nota:")), true);
                }
                self.notes.last_scan = None;
            }
        }
    }

    /// Una orden para la nota activa (del menú, de un diálogo...).
    pub fn note_cmd(&mut self, c: crate::rich::Cmd) {
        let Some(mut nv) = self.docs.get_mut(self.active).and_then(|d| d.note.take()) else { return };
        self.note_cmd_on(&mut nv, c);
        if let Some(d) = self.docs.get_mut(self.active) {
            d.note = Some(nv);
        }
    }

    pub fn delete_note(&mut self, p: PathBuf) {
        // A la papelera de la carpeta, por si acaso.
        let bin = dir().join(".papelera");
        let _ = std::fs::create_dir_all(&bin);
        let mut to = bin.join(p.file_name().unwrap_or_default());
        if to.exists() {
            // Ya hay una con ese nombre en la papelera (las del diario se llaman igual): no se pisa.
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            to = bin.join(format!("{stem}-{}{ext}", stamp()));
        }
        if std::fs::rename(&p, &to).is_ok() {
            if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(p.as_path())) {
                if let Some(nv) = self.docs[i].note.as_mut() {
                    nv.dirty = false;
                }
                self.close_doc_pub(i);
            }
            self.notes.last_scan = None;
            self.say(format!("{} {}", tr("Nota a la papelera:"), crate::chrome::short_path(&to.to_string_lossy())), false);
        }
    }

    pub fn ask_note_folder(&mut self, parent: PathBuf) {
        self.dialog = Some(crate::dialogs::Dialog::prompt("Nombre de la carpeta nueva", String::new(), crate::dialogs::PromptKind::NoteFolder(parent)));
    }

    pub fn ask_rename_note_folder(&mut self, p: PathBuf) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.dialog = Some(crate::dialogs::Dialog::prompt("Nuevo nombre de la carpeta", name, crate::dialogs::PromptKind::RenameNoteFolder(p)));
    }

    pub fn make_note_folder(&mut self, parent: PathBuf, name: String) {
        let name = name.trim().replace('/', "-");
        if name.is_empty() || name.starts_with('.') || name == "imagenes" {
            return;
        }
        let p = parent.join(&name);
        if std::fs::create_dir_all(&p).is_ok() {
            self.notes.collapsed.remove(&parent);
            self.notes.folder = Some(p);
            self.notes.last_scan = None;
        }
    }

    pub fn rename_note_folder(&mut self, p: PathBuf, name: String) {
        let name = name.trim().replace('/', "-");
        let Some(parent) = p.parent() else { return };
        if name.is_empty() || name.starts_with('.') || name == "imagenes" {
            return;
        }
        let to = parent.join(&name);
        if to.exists() || std::fs::rename(&p, &to).is_err() {
            self.say("No se pudo cambiar el nombre de la carpeta", true);
            return;
        }
        self.repath_open_notes(&p, &to);
        if self.notes.folder.as_ref() == Some(&p) {
            self.notes.folder = Some(to);
        }
        self.notes.last_scan = None;
    }

    /// Las notas abiertas que estaban dentro de `from` pasan a estar en `to`.
    fn repath_open_notes(&mut self, from: &Path, to: &Path) {
        for d in &mut self.docs {
            if let Some(path) = d.path.clone() {
                if let Ok(rel) = path.strip_prefix(from) {
                    let np = to.join(rel);
                    d.path = Some(np.clone());
                    if let Some(nv) = d.note.as_mut() {
                        nv.path = np;
                    }
                }
            }
        }
    }

    pub fn delete_note_folder(&mut self, p: PathBuf) {
        let bin = dir().join(".papelera");
        let _ = std::fs::create_dir_all(&bin);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = bin.join(format!("{name}-{}", stamp()));
        // Las notas abiertas de la carpeta se guardan y se cierran.
        let inside: Vec<usize> = self.docs.iter().enumerate().filter(|(_, d)| d.path.as_ref().is_some_and(|x| x.starts_with(&p))).map(|(i, _)| i).collect();
        for &i in &inside {
            self.save_note_doc(i);
        }
        for i in inside.into_iter().rev() {
            self.close_doc_pub(i);
        }
        if std::fs::rename(&p, &to).is_ok() {
            self.say(format!("{} {}", tr("Carpeta a la papelera:"), name), false);
        }
        if self.notes.folder.as_ref().is_some_and(|f| f.starts_with(&p)) {
            self.notes.folder = None;
        }
        self.notes.last_scan = None;
    }

    /// Mueve una página a otra carpeta (con sus imágenes).
    pub fn move_note(&mut self, p: PathBuf, to_dir: PathBuf) {
        let Some(from_dir) = p.parent().map(Path::to_path_buf) else { return };
        if from_dir == to_dir {
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(p.as_path())) {
            self.save_note_doc(i);
        }
        let to = to_dir.join(p.file_name().unwrap_or_default());
        if to.exists() {
            self.say("Ya hay una página con ese nombre en la carpeta", true);
            return;
        }
        carry_images(&p, &from_dir, &to_dir);
        if std::fs::rename(&p, &to).is_err() {
            self.say("No se pudo mover la página", true);
            return;
        }
        self.repath_open_notes(&p, &to);
        // La agenda guarda dónde está la nota de cada evento.
        let root = dir();
        if let (Ok(a), Ok(b)) = (p.strip_prefix(&root), to.strip_prefix(&root)) {
            self.agenda_renamed(&[(a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned())]);
        }
        self.notes.collapsed.remove(&to_dir);
        self.notes.last_scan = None;
        let name = to_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.say(format!("{} {}", tr("Página movida a"), if to_dir == root { tr("Notas").into_owned() } else { name }), false);
    }

    pub fn notes_tick(&mut self) {
        if !self.settings.notes {
            return;
        }
        if !self.notes.migrated {
            self.notes.migrated = true;
            let renamed = migrate();
            if !renamed.is_empty() {
                self.agenda_renamed(&renamed);
                // Las pestañas de las notas viejas, a las nuevas.
                let root = dir();
                for (a, b) in &renamed {
                    let (pa, pb) = (root.join(a), root.join(b));
                    if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(pa.as_path())) {
                        self.close_doc_pub(i);
                        self.open_path(&pb);
                    }
                }
            }
        }
        // La lista, cada poco (otras ventanas pueden haberla cambiado).
        if self.notes.last_scan.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
            self.notes.last_scan = Some(Instant::now());
            let root = dir();
            let mut folders = Vec::new();
            let mut files = Vec::new();
            walk(&root, &mut folders, &mut files);
            folders.sort_by_key(|f| f.to_string_lossy().to_lowercase());
            let mut list = Vec::new();
            for f in files {
                let m = std::fs::metadata(&f).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                match self.notes.cache.get(&f) {
                    Some((mt, n)) if *mt == m => list.push(n.clone()),
                    _ => {
                        if let Some(n) = read_note(&f, m) {
                            self.notes.cache.insert(f.clone(), (m, n.clone()));
                            list.push(n);
                        }
                    }
                }
            }
            list.sort_by(|a, b| b.modified.cmp(&a.modified));
            self.notes.list = list;
            self.notes.folders = folders;
            // Las abiertas que cambió otra ventana se vuelven a leer.
            for d in &mut self.docs {
                if let Some(nv) = d.note.as_mut() {
                    nv.reload_if_changed();
                }
            }
        }
        // Las pestañas llevan el título de la nota.
        for d in &mut self.docs {
            if let Some(nv) = d.note.as_ref() {
                let t = nv.title();
                if d.name != t {
                    d.name = t;
                }
            }
        }
        // Se guardan solas al dejar de escribir.
        let mut save = Vec::new();
        let mut pending = false;
        for (i, d) in self.docs.iter().enumerate() {
            let Some(nv) = d.note.as_ref().filter(|n| n.dirty) else { continue };
            pending = true;
            let v = nv.version;
            let e = self.notes.idle.entry(d.id).or_insert((v, Instant::now()));
            if e.0 != v {
                *e = (v, Instant::now());
            } else if e.1.elapsed() > Duration::from_millis(700) {
                save.push(i);
            }
        }
        for i in save {
            self.save_note_doc(i);
        }
        if pending {
            self.ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    /// El panel de las notas, en la barra lateral: carpetas y páginas.
    pub fn notes_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let n = self.notes.list.len();
        let top = self.panel_header(ui, rect, lk, "Notas", &n.to_string());
        let b = s * 1.9;
        let plus = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + s * 1.5), vec2(b, b));
        let resp = icon_button(ui, plus, Id::unique("note-new"), Icon::Plus, lk, false, true);
        if resp.clicked() {
            self.actions.push(Action::NewNote);
        }
        resp.on_hover_text(tr("Página nueva"));
        let fold = plus.translate(vec2(-b - 2.0, 0.0));
        let resp = icon_button(ui, fold, Id::unique("note-new-folder"), Icon::Folder, lk, false, true);
        if resp.clicked() {
            let parent = self.notes.folder.clone().filter(|f| f.is_dir()).unwrap_or_else(dir);
            self.actions.push(Action::NewNoteFolder(parent));
        }
        resp.on_hover_text(tr("Carpeta nueva"));
        // Dos vistas: las notas y la agenda.
        let seg_h = (s * 2.0).round();
        let half = ((rect.width() - 16.0) / 2.0).floor();
        for (k, label) in ["Notas", "Agenda"].iter().enumerate() {
            let r = Rect::from_min_size(pos2(rect.left() + 8.0 + k as f32 * half, top), vec2(half - 2.0, seg_h));
            let on = self.agenda.show == (k == 1);
            if crate::widgets::button(ui, r, Id::unique(("notes-seg", k)), label, lk, true, on).clicked() {
                self.agenda.show = k == 1;
            }
        }
        let top = top + seg_h + 8.0;
        if self.agenda.show {
            self.agenda_ui(ui, Rect::from_min_max(pos2(rect.left(), top), rect.max), lk);
            return;
        }
        let fr = Rect::from_min_size(pos2(rect.left() + 8.0, top), vec2(rect.width() - 16.0, (s * 2.1).round()));
        field(ui, fr, Id::unique("note-filter"), &mut self.notes.filter, &tr("Buscar en las notas"), lk, false);
        let list = Rect::from_min_max(pos2(rect.left(), fr.bottom() + 6.0), rect.max);
        let root = dir();
        let f = self.notes.filter.to_lowercase();
        // Las filas: con filtro, las páginas que casan; sin él, el árbol.
        enum Row {
            Folder(PathBuf, usize, usize),
            Page(Note, usize),
        }
        let mut rows: Vec<Row> = Vec::new();
        if !f.is_empty() {
            for nt in self.notes.list.iter().filter(|n| n.text.contains(&f)) {
                rows.push(Row::Page(nt.clone(), 0));
            }
        } else {
            fn add(rows: &mut Vec<Row>, notes: &Notes, d: &Path, depth: usize) {
                for sub in notes.folders.iter().filter(|x| x.parent() == Some(d)) {
                    let count = notes.list.iter().filter(|n| n.path.starts_with(sub)).count();
                    rows.push(Row::Folder(sub.clone(), depth, count));
                    if !notes.collapsed.contains(sub) {
                        add(rows, notes, sub, depth + 1);
                    }
                }
                for nt in notes.list.iter().filter(|n| n.path.parent() == Some(d)) {
                    rows.push(Row::Page(nt.clone(), depth));
                }
            }
            add(&mut rows, &self.notes, &root, 0);
        }
        if rows.is_empty() {
            let msg = if n == 0 { tr("Aún no hay notas: «+» crea una") } else { tr("Ninguna coincide") };
            ui.painter().text(pos2(list.left() + 14.0, list.top() + 16.0), Align2::LEFT_CENTER, msg, ui_font(s * 0.95), t.muted);
        }
        let page_h = (s * 3.4).round();
        let folder_h = (s * 2.2).round();
        let total: f32 = rows.iter().map(|r| if matches!(r, Row::Folder(..)) { folder_h } else { page_h } + 3.0).sum::<f32>() + 8.0;
        let scroll = self.list_scroll(ui, 3, list, total);
        let p = ui.painter_at(list);
        let active = self.doc().and_then(|d| d.path.clone());
        let now = SystemTime::now();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let released = ui.input(|i| i.pointer.primary_released());
        let mut drop_on: Option<PathBuf> = None;
        let mut y = list.top() - scroll;
        // El fondo: clic derecho para crear en la raíz; soltar una página ahí la saca de su carpeta.
        let bg = ui.interact(list, Id::unique("notes-bg"), Sense::CLICK);
        if bg.secondary_clicked() {
            if let Some(at) = bg.interact_pointer_pos() {
                self.menu = Some(crate::dialogs::Menu::new(
                    at,
                    vec![
                        crate::dialogs::MenuItem::new("Página nueva", "", Action::NewNoteIn(root.clone())),
                        crate::dialogs::MenuItem::new("Carpeta nueva…", "", Action::NewNoteFolder(root.clone())),
                    ],
                ));
            }
        }
        if bg.clicked() {
            self.notes.folder = None;
        }
        for (i, row) in rows.iter().enumerate() {
            let h = if matches!(row, Row::Folder(..)) { folder_h } else { page_h };
            let r = Rect::from_min_size(pos2(list.left() + 6.0, y), vec2(list.width() - 12.0, h));
            y += h + 3.0;
            if r.bottom() < list.top() || r.top() > list.bottom() {
                continue;
            }
            match row {
                Row::Folder(path, depth, count) => {
                    let r = Rect::from_min_max(pos2(r.left() + *depth as f32 * 14.0, r.top()), r.max);
                    let resp = ui.interact(r.intersect(list), Id::unique(("note-folder", i)), Sense::CLICK);
                    let chosen = self.notes.folder.as_ref() == Some(path);
                    let target = self.notes.drag.is_some() && pointer.is_some_and(|pp| r.contains(pp));
                    if target {
                        p.rect_stroke(r, 6.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
                        if released {
                            drop_on = Some(path.clone());
                        }
                    } else if chosen || resp.hovered() {
                        p.rect_filled(r, 6.0, if chosen { crate::theme::alpha(t.accent, 0.14) } else { t.raised });
                    }
                    let open = !self.notes.collapsed.contains(path);
                    // El triángulo y la carpeta.
                    let c = pos2(r.left() + 12.0, r.center().y);
                    let tri = if open { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)] };
                    p.add(egui::Shape::convex_polygon(tri, t.muted, Stroke::NONE));
                    draw_icon(&p, Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), vec2(s * 1.05, s * 1.05)), Icon::Folder, t.warn, t.warn);
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let cnt = count.to_string();
                    let cw = crate::widgets::text_w(&p, &cnt, ui_font(s * 0.85));
                    let label = elide(&p, &name, ui_bold(s * 0.95), r.width() - 60.0 - cw);
                    p.text(pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s * 0.95), t.fg);
                    p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, cnt, ui_font(s * 0.85), t.muted);
                    if resp.clicked() {
                        if self.notes.folder.as_ref() == Some(path) || !open {
                            if open {
                                self.notes.collapsed.insert(path.clone());
                            } else {
                                self.notes.collapsed.remove(path);
                            }
                        }
                        self.notes.folder = Some(path.clone());
                    }
                    if resp.secondary_clicked() {
                        let at = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
                        self.menu = Some(crate::dialogs::Menu::new(
                            at,
                            vec![
                                crate::dialogs::MenuItem::new("Página nueva aquí", "", Action::NewNoteIn(path.clone())),
                                crate::dialogs::MenuItem::new("Subcarpeta nueva…", "", Action::NewNoteFolder(path.clone())),
                                crate::dialogs::MenuItem::new("Cambiar el nombre…", "", Action::RenameNoteFolder(path.clone())).sep(),
                                crate::dialogs::MenuItem::new("Mandar la carpeta a la papelera", "", Action::DeleteNoteFolder(path.clone())).sep(),
                            ],
                        ));
                    }
                }
                Row::Page(it, depth) => {
                    let r = Rect::from_min_max(pos2(r.left() + *depth as f32 * 14.0 + if *depth > 0 || !self.notes.folders.is_empty() { 8.0 } else { 0.0 }, r.top()), r.max);
                    let resp = ui.interact(r.intersect(list), Id::unique(("note", i)), Sense::CLICK | Sense::DRAG);
                    let on = active.as_ref() == Some(&it.path);
                    if on || resp.hovered() {
                        p.rect_filled(r, lk.radius.min(8.0), if on { crate::theme::alpha(t.accent, 0.16) } else { t.raised });
                    }
                    let ago = now.duration_since(it.modified).map(|d| d.as_secs()).unwrap_or(0);
                    let when = if ago < 60 {
                        tr("ahora").into_owned()
                    } else if ago < 3600 {
                        tr(&format!("hace {} min", ago / 60)).into_owned()
                    } else if ago < 86400 {
                        tr(&format!("hace {} h", ago / 3600)).into_owned()
                    } else {
                        tr(&format!("hace {} d", ago / 86400)).into_owned()
                    };
                    let ww = crate::widgets::text_w(&p, &when, ui_font(s * 0.8));
                    p.text(pos2(r.right() - 8.0, r.top() + h * 0.3), Align2::RIGHT_CENTER, &when, ui_font(s * 0.8), t.muted);
                    let title = elide(&p, &it.title, ui_bold(s * 0.95), r.width() - ww - 26.0);
                    p.text(pos2(r.left() + 10.0, r.top() + h * 0.3), Align2::LEFT_CENTER, title, ui_bold(s * 0.95), if on { t.accent } else { t.fg });
                    // Con filtro, la carpeta; sin él, el principio del texto.
                    let sub = if !f.is_empty() {
                        it.path.parent().and_then(|d| d.strip_prefix(&root).ok()).map(|d| d.to_string_lossy().into_owned()).filter(|d| !d.is_empty()).map(|d| format!("{d} · {}", it.snippet)).unwrap_or_else(|| it.snippet.clone())
                    } else {
                        it.snippet.clone()
                    };
                    let snip = elide(&p, &sub, ui_font(s * 0.85), r.width() - 20.0);
                    p.text(pos2(r.left() + 10.0, r.top() + h * 0.7), Align2::LEFT_CENTER, snip, ui_font(s * 0.85), t.muted);
                    if resp.drag_started() {
                        self.notes.drag = Some(it.path.clone());
                    }
                    if resp.clicked() {
                        self.actions.push(Action::OpenNote(it.path.clone()));
                    }
                    if resp.secondary_clicked() {
                        let at = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
                        let here = it.path.parent().map(Path::to_path_buf).unwrap_or_default();
                        let mut dests = vec![];
                        if here != root {
                            dests.push(crate::dialogs::MenuItem::new(&tr("Notas (sin carpeta)"), "", Action::MoveNote(it.path.clone(), root.clone())));
                        }
                        for fo in self.notes.folders.iter().filter(|fo| **fo != here) {
                            let rel = fo.strip_prefix(&root).map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                            dests.push(crate::dialogs::MenuItem::new(&rel, "", Action::MoveNote(it.path.clone(), fo.clone())));
                        }
                        let mut items = vec![crate::dialogs::MenuItem::new("Abrir", "", Action::OpenNote(it.path.clone()))];
                        if !dests.is_empty() {
                            items.push(crate::dialogs::MenuItem::sub("Mover a", dests));
                        }
                        items.push(crate::dialogs::MenuItem::new("Mandar la página a la papelera", "", Action::DeleteNote(it.path.clone())).sep());
                        self.menu = Some(crate::dialogs::Menu::new(at, items));
                    }
                }
            }
        }
        // Arrastrando una página: su título bajo el ratón; soltarla fuera de una carpeta la deja en la raíz.
        if let Some(dragged) = self.notes.drag.clone() {
            if let Some(pp) = pointer {
                let title = self.notes.list.iter().find(|n| n.path == dragged).map(|n| n.title.clone()).unwrap_or_default();
                let fg = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("note-drag")));
                let w = crate::widgets::text_w(&fg, &title, ui_font(s)) + 20.0;
                let r = Rect::from_min_size(pp + vec2(12.0, 6.0), vec2(w, s * 1.9));
                fg.rect_filled(r, 6.0, t.raised);
                fg.text(r.center(), Align2::CENTER_CENTER, title, ui_font(s), t.fg);
            }
            if released {
                self.notes.drag = None;
                let target = drop_on.or_else(|| pointer.filter(|pp| list.contains(*pp)).map(|_| root.clone()));
                if let Some(to) = target {
                    self.actions.push(Action::MoveNote(dragged, to));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_conversions() {
        let html = "<meta charset='utf-8'><table><tr><th>A</th><th>B|x</th></tr><tr><td><b>1</b></td><td>dos&nbsp;y</td></tr></table>";
        assert_eq!(html_tables(html).unwrap(), "| A | B\\|x |\n| --- | --- |\n| 1 | dos y |\n");
        assert_eq!(tsv_table("a\tb\n1\t2\n").unwrap(), "| a | b |\n| --- | --- |\n| 1 | 2 |\n");
        assert!(tsv_table("solo una línea\tx").is_none());
        assert!(is_url("https://x.org/a?b=1") && !is_url("hola https://x.org"));
        assert_eq!(html_link("<a href=\"https://x.org\">La web</a>"), Some(("La web".into(), "https://x.org".into())));
    }
}
