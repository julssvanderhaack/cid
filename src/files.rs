//! Los ficheros abiertos: avisar si cambian en el disco, guardar solo,
//! cambiar la codificación y el fin de línea, y verlos en hexadecimal.

use crate::app::{Action, App};
use crate::dialogs::{Dialog, Menu, MenuItem};
use crate::i18n::tr;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Watch {
    pub(crate) last_check: Option<Instant>,
    /// Los documentos ya preguntados por un cambio en el disco (id → mtime avisado).
    asked: HashMap<u64, Option<std::time::SystemTime>>,
    /// Cuándo cambió cada documento por última vez (para el autoguardado).
    edits: HashMap<u64, (u64, Instant)>,
}

/// Un volcado hexadecimal: desplazamiento, 16 bytes y su texto.
pub fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 + 64);
    for (i, chunk) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", i * 16));
        for k in 0..16 {
            match chunk.get(k) {
                Some(b) => out.push_str(&format!("{b:02x} ")),
                None => out.push_str("   "),
            }
            if k == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        out.extend(chunk.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }));
        out.push_str("|\n");
    }
    out
}

const HEX_MAX: usize = 4 * 1024 * 1024;

impl App {
    /// Abre un fichero en hexadecimal (solo para mirar).
    pub fn open_hex(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.say(format!("{} {}: {e}", tr("No se pudo abrir"), path.display()), true);
                return;
            }
        };
        let cut = bytes.len() > HEX_MAX;
        let mut text = hex_dump(&bytes[..bytes.len().min(HEX_MAX)]);
        if cut {
            text.push_str(&format!("… ({} {} MB)\n", tr("solo los primeros"), HEX_MAX / 1024 / 1024));
        }
        let name = format!("{} (hex)", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        self.open_scratch(&name, &text);
    }

    /// Mira cada poco si los ficheros abiertos han cambiado en el disco, y
    /// guarda solos los que lo piden.
    pub fn files_tick(&mut self, ctx: &egui::Context) {
        self.pdf_tick();
        // Los documentos que se estaban repartiendo en páginas.
        let mut failed = Vec::new();
        for d in self.docs.iter_mut() {
            let Some(r) = crate::job::take_result(&mut d.pages_rx) else { continue };
            match r {
                Ok(pdf) => {
                    let mut v = crate::media::PdfView::open(&pdf);
                    // Es una copia hecha páginas: se lee, no se rellena.
                    v.editable = false;
                    // Al volver a leerlo, en la misma página.
                    if let Some(old) = d.pdf.as_ref().or(d.pages_off.as_ref()) {
                        v.scroll = old.scroll;
                        v.zoom = old.zoom;
                        v.two = old.two;
                    }
                    if d.reading {
                        d.pages_off = Some(Box::new(v));
                    } else {
                        d.pdf = Some(Box::new(v));
                    }
                }
                Err(e) => {
                    // Sin páginas: se queda de corrido.
                    d.reading = true;
                    failed.push(format!("{}: {e}", d.name));
                }
            }
        }
        for e in failed {
            self.say(e, true);
        }
        // El autoguardado: 1,5 s después de la última edición.
        if self.settings.autosave {
            let mut save = Vec::new();
            for (i, d) in self.docs.iter().enumerate() {
                if d.path.is_none() || d.temp || d.is_media() || d.format.is_some() || !d.buf.dirty() {
                    continue;
                }
                let v = d.buf.version();
                let e = self.watch.edits.entry(d.id).or_insert((v, Instant::now()));
                if e.0 != v {
                    *e = (v, Instant::now());
                }
                if e.1.elapsed() > Duration::from_millis(1500) && d.io_rested() {
                    // Si ha cambiado en el disco no se pisa: lo decide el aviso de abajo.
                    let disk = d.path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
                    if self.dialog.is_none() && (d.mtime.is_none() || disk == d.mtime) {
                        save.push(i);
                    }
                } else {
                    ctx.request_repaint_after(Duration::from_millis(400));
                }
            }
            for i in save {
                let (id, v) = (self.docs[i].id, self.docs[i].buf.version());
                self.quiet_save = true;
                let ok = self.save_doc_pub(i);
                self.quiet_save = false;
                if !ok {
                    // No se insiste cada segundo y medio: al cambiar el texto,
                    // o dentro de un rato.
                    self.watch.edits.insert(id, (v, Instant::now() + Duration::from_secs(30)));
                }
            }
        }
        // Los cambios en el disco, cada 1,5 s.
        if self.watch.last_check.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
            ctx.request_repaint_after(Duration::from_millis(1500));
            return;
        }
        self.watch.last_check = Some(Instant::now());
        ctx.request_repaint_after(Duration::from_millis(1500));
        if self.dialog.is_some() {
            return;
        }
        let mut reloaded = Vec::new();
        let mut ask = None;
        for d in &mut self.docs {
            let Some(p) = d.path.clone() else { continue };
            if d.is_media() || d.temp || d.mtime.is_none() {
                continue;
            }
            let Ok(m) = std::fs::metadata(&p).and_then(|m| m.modified()) else { continue };
            if Some(m) == d.mtime {
                continue;
            }
            if !d.dirty() {
                // Un registro grande que no para de crecer no se relee sin parar.
                if !d.io_rested() {
                    continue;
                }
                if let Ok(mut fresh) = crate::doc::Doc::open(d.id, &p, &self.syn) {
                    if d.preview.is_some() {
                        fresh.preview = d.preview.take();
                    }
                    // Un CSV visto como tabla sigue así (con el texto nuevo).
                    if let Some(mut sh) = d.sheet.take() {
                        sh.version = u64::MAX;
                        fresh.sheet = Some(sh);
                    }
                    // El texto nuevo, aunque su número de versión coincida con el de antes.
                    if let Some(pv) = fresh.preview.as_mut() {
                        pv.refresh();
                    }
                    fresh.top = d.top;
                    let pos = d.caret.min(fresh.buf.len_chars());
                    fresh.caret = pos;
                    fresh.anchor = pos;
                    fresh.folds.marks = std::mem::take(&mut d.folds.marks);
                    keep_origin(d, &mut fresh);
                    *d = fresh;
                    reloaded.push((d.name.clone(), p));
                }
            } else if self.watch.asked.get(&d.id) != Some(&Some(m)) && ask.is_none() {
                self.watch.asked.insert(d.id, Some(m));
                ask = Some((d.id, d.name.clone()));
            }
        }
        for (_, path) in &reloaded {
            self.index_changed(path);
            self.lsp_saved(path);
        }
        if let Some((name, _)) = reloaded.first() {
            self.say(format!("{name}: {}", tr("ha cambiado en el disco; vuelto a leer")), false);
        }
        if let Some((id, name)) = ask {
            self.dialog = Some(Dialog::confirm(
                format!("{}\n{}", tr("«{}» ha cambiado en el disco y aquí tiene cambios sin guardar.").replace("{}", &name), tr("¿Qué hago?")),
                vec![
                    ("Mantener lo mío".into(), Action::KeepMine(id), false),
                    ("Comparar".into(), Action::CompareDisk(id), false),
                    ("Recargar del disco".into(), Action::ReloadDoc(id), true),
                ],
            ));
        }
    }

    pub fn keep_mine(&mut self, id: u64) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            if let Some(p) = &d.path {
                d.mtime = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            }
        }
    }

    pub fn reload_doc(&mut self, id: u64) {
        let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
        let Some(p) = self.docs[i].path.clone() else { return };
        match crate::doc::Doc::open(id, &p, &self.syn) {
            Ok(mut fresh) => {
                self.index_changed(&p);
                let d = &mut self.docs[i];
                fresh.top = d.top;
                if fresh.office && d.preview.is_some() {
                    fresh.preview = d.preview.take();
                }
                if fresh.office {
                    // Las páginas, otra vez (con el documento nuevo).
                    fresh.reading = d.reading;
                    fresh.pages_rx = Some(crate::office::start_pages(&p, &self.ctx));
                }
                if let Some(pv) = fresh.preview.as_mut() {
                    pv.refresh();
                }
                let pos = d.caret.min(fresh.buf.len_chars());
                fresh.caret = pos;
                fresh.anchor = pos;
                keep_origin(d, &mut fresh);
                *d = fresh;
            }
            Err(e) => self.say(format!("{}: {e}", tr("No se pudo abrir")), true),
        }
    }

    pub fn compare_disk(&mut self, id: u64) {
        let Some(d) = self.docs.iter().find(|d| d.id == id) else { return };
        let Some(p) = d.path.clone() else { return };
        let mine = d.buf.text();
        let name = d.name.clone();
        let disk = std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).replace("\r\n", "\n")).unwrap_or_default();
        self.keep_mine(id);
        self.open_diff(&format!("{name} ({})", tr("disco")), &disk, &format!("{name} ({})", tr("aquí")), &mine);
    }

    /// El menú de la codificación y el fin de línea (desde la barra de abajo).
    pub fn encoding_menu(&mut self, at: egui::Pos2) {
        let Some(d) = self.doc() else { return };
        let (crlf, bom, latin1, utf16, cr_only) = (d.crlf, d.bom, d.latin1, d.utf16, d.cr_only);
        let on = |b: bool, s: &str| if b { format!("• {}", tr(s)) } else { format!("   {}", tr(s)) };
        let items = vec![
            MenuItem::new(&on(!crlf && !cr_only, "Fin de línea LF (Linux, macOS)"), "", Action::SetEol(false)),
            MenuItem::new(&on(crlf, "Fin de línea CRLF (Windows)"), "", Action::SetEol(true)),
            MenuItem::new(&on(!bom && !latin1 && utf16 == 0, "UTF-8"), "", Action::SetEncoding(0)).sep(),
            MenuItem::new(&on(bom && utf16 == 0, "UTF-8 con BOM"), "", Action::SetEncoding(1)),
            MenuItem::new(&on(latin1, "Latin-1 (ISO-8859-1)"), "", Action::SetEncoding(2)),
            MenuItem::new(&on(utf16 == 1, "UTF-16 LE"), "", Action::SetEncoding(3)),
            MenuItem::new("Volver a leerlo como Latin-1", "", Action::ReopenLatin1).sep(),
            MenuItem::new("Ver en hexadecimal", "", Action::HexView),
        ];
        self.menu = Some(Menu::new(at, items));
    }

    pub fn set_encoding(&mut self, which: u8) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        if which == 2 && !crate::textio::fits_latin1(d.buf.rope()) {
            self.say("Hay caracteres que no caben en Latin-1", true);
            return;
        }
        d.bom = which == 1;
        d.latin1 = which == 2;
        d.utf16 = if which == 3 { 1 } else { 0 };
        d.buf.mark_unsaved();
    }

    pub fn reopen_latin1(&mut self) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let Some(p) = d.path.clone() else { return };
        if d.buf.dirty() {
            self.say("Guarda antes los cambios", true);
            return;
        }
        let Ok(bytes) = std::fs::read(&p) else { return };
        // Sin la marca de UTF-8 (si no, se guardaría dos veces).
        let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        let text = crate::encoding::decode_latin1(body);
        d.crlf = crate::encoding::mostly_crlf(&text);
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let end = d.buf.len_chars();
        d.buf.break_group();
        d.replace_range(0, end, &text);
        d.buf.break_group();
        d.bom = false;
        d.latin1 = true;
        d.buf.mark_saved();
    }
}

/// Al volver a leer un fichero, que siga siendo el de otra máquina si lo era
/// (la copia de aquí de un fichero remoto), con su nombre; y que la versión
/// de su texto siga contando.
fn keep_origin(old: &mut crate::doc::Doc, fresh: &mut crate::doc::Doc) {
    fresh.buf.follow(&old.buf);
    if let Some(r) = old.remote.take() {
        fresh.remote = Some(r);
        fresh.upload = old.upload.take();
        fresh.name = old.name.clone();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex() {
        let h = super::hex_dump(b"ELF\x00\x01hola mundo, que tal");
        let first = h.lines().next().unwrap();
        assert!(first.starts_with("00000000  45 4c 46 00 01 68 6f 6c  61 20 6d 75"));
        assert!(first.ends_with("|ELF..hola mundo,|"));
        assert_eq!(h.lines().count(), 2);
    }
}
