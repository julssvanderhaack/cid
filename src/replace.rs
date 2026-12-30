//! Reemplazar en todo el proyecto: lo que va a cambiar se ve antes en la
//! propia lista de lo encontrado, se quita lo que no se quiera, y se deshace
//! de una vez. Los cambios se guardan línea a línea: al deshacer, lo que se
//! haya escrito después en otras líneas se queda como está.

use crate::app::App;
use crate::doc::Doc;
use crate::i18n::tr;
use crate::psearch::{ProjectSearch, Row};
use regex::bytes::{Captures, Regex};
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Cuántos reemplazos se pueden deshacer.
const KEEP: usize = 20;

/// Por qué se cambia.
pub struct With<'a> {
    pub text: &'a str,
    /// `$1` y compañía valen lo que casó cada grupo.
    pub regex: bool,
    pub ignore_case: bool,
}

/// Una línea que cambia, con los bytes del fichero (sin su fin de línea).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub line: usize,
    pub was: Vec<u8>,
    pub now: Vec<u8>,
}

/// Lo que ha cambiado un reemplazo, para deshacerlo.
pub type Batch = BTreeMap<PathBuf, Vec<Change>>;

/// Cómo ha ido: lo cambiado, cuántas líneas se han quedado como estaban,
/// cuántos ficheros abiertos quedan sin guardar (los que ya lo estaban) y el
/// primer error al escribir.
#[derive(Default)]
struct Outcome {
    done: Batch,
    left: usize,
    unsaved: usize,
    error: Option<String>,
}

/// Lo que se cambia en una línea: qué trozo y qué se pone.
pub fn swaps(re: &Regex, line: &[u8], with: &With) -> Vec<(Range<usize>, Vec<u8>)> {
    // `$1_a` es el grupo 1 y «_a», no el grupo «1_a».
    let text = if with.regex { regex::Regex::new(r"\$(\d+)").unwrap().replace_all(with.text, "$${${1}}") } else { with.text.into() };
    let new = |c: &Captures| {
        let mut out = Vec::new();
        if with.regex {
            c.expand(text.as_bytes(), &mut out);
        } else {
            out = crate::search::adapt_case(&String::from_utf8_lossy(&c[0]), &text, with.ignore_case).into_bytes();
        }
        out
    };
    re.captures_iter(line).map(|c| (c.get(0).unwrap().range(), new(&c))).collect()
}

fn swap(re: &Regex, line: &[u8], with: &With, latin1: bool) -> Option<Vec<u8>> {
    let (mut out, mut at) = (Vec::new(), 0);
    for (r, new) in swaps(re, line, with) {
        out.extend(&line[at..r.start]);
        at = r.end;
        if latin1 && !new.is_ascii() {
            // Lo que ya estaba en la línea vuelve tal cual; lo escrito, en Latin-1.
            let new = String::from_utf8(new).ok()?;
            out.extend(new.chars().map(crate::encoding::char_byte).collect::<Option<Vec<u8>>>()?);
        } else {
            out.extend(new);
        }
    }
    out.extend(&line[at..]);
    Some(out)
}

/// Las líneas de un fichero, con su fin de línea. La marca de UTF-8 va aparte.
fn split(bytes: &[u8]) -> (&[u8], Vec<&[u8]>) {
    let (bom, body) = bytes.split_at(if bytes.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 });
    (bom, body.split_inclusive(|b| *b == b'\n').collect())
}

fn end_of(line: &[u8]) -> usize {
    let n = line.strip_suffix(b"\n").unwrap_or(line);
    if n.len() < line.len() {
        n.strip_suffix(b"\r").unwrap_or(n).len()
    } else {
        n.len()
    }
}

/// Cambia esas líneas en el disco sin tocar nada más. Las que ya no sean como
/// eran se dejan. Devuelve las cambiadas.
fn on_disk(path: &Path, changes: &[Change]) -> Result<Vec<Change>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (bom, lines) = split(&bytes);
    let todo: BTreeMap<usize, &Change> = changes.iter().map(|c| (c.line, c)).collect();
    let (mut out, mut done) = (bom.to_vec(), Vec::new());
    for (i, l) in lines.iter().enumerate() {
        let end = end_of(l);
        match todo.get(&i).filter(|c| c.was == l[..end]) {
            Some(c) => {
                out.extend(&c.now);
                out.extend(&l[end..]);
                done.push((*c).clone());
            }
            None => out.extend(*l),
        }
    }
    if !done.is_empty() {
        crate::fsutil::write_atomic(path, &out).map_err(|e| e.to_string())?;
    }
    Ok(done)
}

/// Lo mismo en un documento abierto, en un solo paso de deshacer.
fn in_doc(doc: &mut Doc, changes: &[Change]) -> Vec<Change> {
    let latin1 = doc.latin1;
    let to_text = |b: &[u8]| match latin1 {
        true => Some(crate::encoding::decode_latin1(b)),
        false => String::from_utf8(b.to_vec()).ok(),
    };
    let caret = doc.buf.line_col(doc.caret);
    let mut done = Vec::new();
    doc.buf.break_group();
    doc.buf.hold = true;
    let last = doc.buf.len_lines();
    for c in changes.iter().filter(|c| c.line < last) {
        let (Some(was), Some(now)) = (to_text(&c.was), to_text(&c.now)) else { continue };
        if doc.buf.line_text(c.line) == was {
            doc.replace_range(doc.buf.line_start(c.line), doc.buf.line_end(c.line), &now);
            done.push(c.clone());
        }
    }
    doc.buf.hold = false;
    doc.buf.break_group();
    doc.caret = doc.buf.line_start(caret.0) + caret.1.min(doc.buf.line_len(caret.0));
    doc.anchor = doc.caret;
    done
}

impl ProjectSearch {
    pub fn with<'a>(&'a self, text: &'a str) -> With<'a> {
        let (regex, ignore_case) = self.ran.as_ref().map_or((false, false), |r| (r.1, r.3));
        With { text, regex, ignore_case }
    }

    /// Si esa línea va a cambiar.
    pub fn chosen(&self, file: usize, line: usize) -> bool {
        !self.off.contains(&(self.files[file].clone(), line))
    }

    /// Las filas de líneas que van con esa: ella misma, o las de su fichero.
    fn lines_of(&self, i: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let whole = matches!(self.rows[i], Row::File { .. });
        let from = i + whole as usize;
        let rest = self.rows[from..].iter().map_while(|r| if let Row::Hit { file, line, .. } = r { Some((*file, *line)) } else { None });
        rest.take(if whole { usize::MAX } else { 1 })
    }

    /// Si la fila va a cambiar (la de un fichero, si cambia alguna de las suyas).
    pub fn row_chosen(&self, i: usize) -> bool {
        self.lines_of(i).any(|(f, l)| self.chosen(f, l))
    }

    pub fn choose(&mut self, i: usize, on: bool) {
        let keys: Vec<(String, usize)> = self.lines_of(i).map(|(f, l)| (self.files[f].clone(), l)).collect();
        for k in keys {
            if on {
                self.off.remove(&k);
            } else {
                self.off.insert(k);
            }
        }
    }

    /// Las líneas elegidas y sus ficheros.
    pub fn chosen_count(&self) -> (usize, usize) {
        let (mut lines, mut files) = (0, 0);
        let mut last = None;
        for r in &self.rows {
            if let Row::Hit { file, line, .. } = r {
                if self.chosen(*file, *line) {
                    lines += 1;
                    files += (last != Some(*file)) as usize;
                    last = Some(*file);
                }
            }
        }
        (lines, files)
    }
}

impl App {
    /// Reemplaza lo elegido de la lista.
    pub fn replace_in_project(&mut self) {
        let ps = &self.psearch;
        // Con la lista a medias o de otra búsqueda, no: solo lo que se ve.
        let Some(re) = ps.re.as_ref().filter(|_| ps.settled()) else { return };
        let with = ps.with(&ps.replace);
        let (mut batch, mut unfit) = (Batch::new(), 0);
        let mut latin: Option<(usize, bool)> = None;
        for r in &ps.rows {
            let Row::Hit { file, line, raw, .. } = r else { continue };
            if !ps.chosen(*file, *line) {
                continue;
            }
            let path = self.found_path(*file);
            if latin.is_none_or(|l| l.0 != *file) {
                latin = Some((*file, std::fs::read(&path).is_ok_and(|b| std::str::from_utf8(&b).is_err())));
            }
            match swap(re, raw, &with, latin.is_some_and(|l| l.1)) {
                Some(now) if now != *raw => {
                    // (en los usos de un nombre, una línea puede salir dos veces)
                    let list = batch.entry(path).or_default();
                    if list.last().is_none_or(|c| c.line != *line) {
                        list.push(Change { line: *line, was: raw.clone(), now });
                    }
                }
                Some(_) => {}
                None => unfit += 1,
            }
        }
        let mut out = self.change_lines(&batch);
        out.left += unfit;
        self.told(&out, "{} líneas cambiadas en {} ficheros");
        if !out.done.is_empty() {
            self.psearch.undo.push(out.done);
            if self.psearch.undo.len() > KEEP {
                self.psearch.undo.remove(0);
            }
        }
        self.psearch.rerun = true;
    }

    /// Deshace el último reemplazo, en todos los ficheros a la vez.
    pub fn undo_replace(&mut self) {
        let Some(mut batch) = self.psearch.undo.pop() else { return };
        for c in batch.values_mut().flatten() {
            std::mem::swap(&mut c.was, &mut c.now);
        }
        let out = self.change_lines(&batch);
        self.told(&out, "Deshecho: {} líneas en {} ficheros");
        self.psearch.rerun = true;
    }

    fn change_lines(&mut self, batch: &Batch) -> Outcome {
        let mut out = Outcome::default();
        for (path, changes) in batch {
            let real = crate::sys::canon(path);
            let open = self.docs.iter().position(|d| d.path.as_ref().is_some_and(|p| p == path || crate::sys::canon(p) == real));
            let got = match open {
                Some(i) => {
                    let d = &mut self.docs[i];
                    // Una nota o una tabla abiertas no se cambian por debajo.
                    if d.is_media() || d.office || d.temp {
                        vec![]
                    } else {
                        let on_disk = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                        let clean = !d.buf.dirty() && d.mtime == on_disk;
                        let got = in_doc(d, changes);
                        let save = clean && !got.is_empty();
                        if !(save && self.save_doc_to(i, path.clone())) && !got.is_empty() {
                            out.unsaved += 1;
                        }
                        got
                    }
                }
                None => match on_disk(path, changes) {
                    Ok(got) => {
                        if !got.is_empty() {
                            self.index_changed(path);
                            self.lsp_saved(path);
                            self.retest_saved(path);
                        }
                        got
                    }
                    Err(e) => {
                        out.error.get_or_insert(format!("{}: {e}", path.display()));
                        vec![]
                    }
                },
            };
            out.left += changes.len() - got.len();
            if !got.is_empty() {
                out.done.insert(path.clone(), got);
            }
        }
        out
    }

    fn told(&mut self, out: &Outcome, what: &str) {
        let lines = out.done.values().map(Vec::len).sum::<usize>();
        let mut msg = tr(what).replacen("{}", &lines.to_string(), 1).replacen("{}", &out.done.len().to_string(), 1);
        if out.unsaved > 0 {
            msg.push_str(&format!(" · {}", tr("{} ficheros sin guardar").replace("{}", &out.unsaved.to_string())));
        }
        if out.left > 0 {
            msg.push_str(&format!(" · {}", tr("{} líneas se han quedado igual").replace("{}", &out.left.to_string())));
        }
        if let Some(e) = &out.error {
            msg.push_str(&format!(" · {e}"));
        }
        self.say(msg, out.left > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(app: &mut App) {
        let began = std::time::Instant::now();
        while !app.psearch.settled() {
            app.search_tick();
            assert!(began.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn grupos_y_mayusculas() {
        let re = |s: &str| regex::bytes::RegexBuilder::new(s).case_insensitive(true).build().unwrap();
        let to = |r: &str, line: &str, text: &str, regex| {
            String::from_utf8(swap(&re(r), line.as_bytes(), &With { text, regex, ignore_case: true }, false).unwrap()).unwrap()
        };
        assert_eq!(to("puerto", "PUERTO, Puerto y puerto", "port", false), "PORT, Port y port");
        assert_eq!(to(r"(\w+)\((\w+)\)", "ab(cd) ef(gh)", "$2_x($1)", true), "cd_x(ab) gh_x(ef)");
        assert_eq!(to("a", "a", "$1", false), "$1");
        assert_eq!(to("^", "x", "// ", true), "// x");
        // En Latin-1, lo que no cabe no se escribe.
        let w = |text| With { text, regex: false, ignore_case: false };
        assert_eq!(swap(&re("a"), b"\xf1a", &w("ñ"), true), Some(b"\xf1\xf1".to_vec()));
        assert_eq!(swap(&re("a"), b"\xf1a", &w("語"), true), None);
    }

    #[test]
    fn reemplaza_en_el_proyecto_y_se_deshace() {
        let dir = std::env::temp_dir().join(format!("cid-reemplaza-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let dir = dir.canonicalize().unwrap();
        // Con BOM y los fines de línea mezclados, sin salto final, en Latin-1,
        // y dos que van a estar abiertos.
        let files: [(&str, &[u8]); 5] = [
            ("a.txt", b"\xEF\xBB\xBFviejo uno\r\nnada\nviejo y viejo"),
            ("sub/b.txt", b"a\xf1o viejo\n"),
            ("c.txt", b"viejo\nviejo no\n"),
            ("d.txt", b"viejo limpio\n"),
            ("e.txt", b"viejo a medias\n\n"),
        ];
        for (n, b) in files {
            std::fs::write(dir.join(n), b).unwrap();
        }
        let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.open_path(&dir.join("d.txt"));
        app.open_path(&dir.join("e.txt"));
        let at = |app: &App, n: &str| app.docs.iter().position(|d| d.name == n).unwrap();
        let e = at(&app, "e.txt");
        let end = app.docs[e].buf.len_chars();
        app.docs[e].replace_range(end, end, "sin guardar");

        app.psearch.query = "viejo".into();
        app.psearch.replace = "nuevo".into();
        app.run_project_search();
        wait(&mut app);
        assert_eq!(app.psearch.chosen_count(), (7, 5));
        app.psearch.off.insert(("c.txt".into(), 1));
        assert_eq!(app.psearch.chosen_count(), (6, 5));
        app.replace_in_project();
        assert_eq!(read("a.txt"), b"\xEF\xBB\xBFnuevo uno\r\nnada\nnuevo y nuevo");
        assert_eq!(read("sub/b.txt"), b"a\xf1o nuevo\n");
        assert_eq!(read("c.txt"), b"nuevo\nviejo no\n");
        // El abierto y guardado se guarda; el que estaba a medias, sigue a medias.
        assert_eq!(read("d.txt"), b"nuevo limpio\n");
        assert!(!app.docs[at(&app, "d.txt")].buf.dirty());
        assert_eq!(read("e.txt"), files[4].1);
        assert_eq!(app.docs[e].buf.text(), "nuevo a medias\n\nsin guardar");

        // La búsqueda se repite y lo que se quitó sigue quitado.
        app.search_tick();
        wait(&mut app);
        assert!(!app.psearch.chosen(app.psearch.files.iter().position(|f| f == "c.txt").unwrap(), 1));

        // Se deshace todo de una vez, menos la línea que se ha tocado después.
        std::fs::write(dir.join("c.txt"), "nuevo de otro\nviejo no\n").unwrap();
        std::fs::write(dir.join("a.txt"), b"\xEF\xBB\xBFnuevo uno\r\notra cosa\nnuevo y nuevo").unwrap();
        app.undo_replace();
        assert_eq!(read("a.txt"), b"\xEF\xBB\xBFviejo uno\r\notra cosa\nviejo y viejo");
        assert_eq!(read("sub/b.txt"), files[1].1);
        assert_eq!(read("c.txt"), b"nuevo de otro\nviejo no\n");
        assert_eq!(read("d.txt"), files[3].1);
        assert_eq!(app.docs[e].buf.text(), "viejo a medias\n\nsin guardar");
        assert!(app.psearch.undo.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
