//! Los ficheros: abrir, guardar, el explorador, las versiones de antes.

use super::*;

impl App {
    pub(super) fn run_files(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewFile => self.new_doc(),
            Action::Templates => self.open_gallery(),
            Action::OpenFileDialog => self.open_file_dialog(FileMode::OpenFile),
            Action::OpenFolderDialog => self.open_file_dialog(FileMode::OpenFolder),
            Action::OpenPath(p) => self.open_path(&p),
            Action::OpenFolder(p) => self.open_folder(&p),
            Action::Save => {
                self.save_doc(self.active, true, false);
            }
            Action::SaveAs => {
                if let Some(d) = self.doc() {
                    self.open_file_dialog(FileMode::SaveAs { doc: d.id, close: false })
                }
            }
            Action::SaveAsPath(id, p, close) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.request_save(i, p, true, true, close);
                }
            }
            Action::SaveAll => {
                for i in 0..self.docs.len() {
                    let d = &self.docs[i];
                    if d.dirty() && d.path.is_some() && (d.upload.is_none() || d.buf.dirty() || d.pdf.as_ref().is_some_and(|p| p.dirty())) {
                        self.save_doc(i, true, false);
                    }
                }
            }
            Action::LocalHistory => self.local_history(),
            Action::Timeline => self.timeline(),
            Action::TimelineCommit(h) => self.timeline_commit(h),
            Action::TimelineCompare(h) => self.timeline_compare(&h),
            Action::TimelineRestore(h) => self.timeline_restore(&h),
            Action::HistoryPick(p) => self.history_pick(p),
            Action::HistoryCompare(p) => self.history_compare(&p),
            Action::HistoryRestore(p) => self.history_restore(&p),
            Action::Reload => {
                let syn = &self.syn;
                let ctx2 = self.ctx.clone();
                if let Some(doc) = self.docs.get_mut(self.active) {
                    if let Some(p) = doc.path.clone() {
                        if doc.image.is_some() {
                            doc.image = Some(Box::new(crate::media::ImageView::open(&p, &ctx2)));
                        } else if doc.pdf.is_some() {
                            let scroll = doc.pdf.as_ref().map(|v| (v.scroll, v.zoom)).unwrap_or((0.0, 1.0));
                            let mut v = crate::media::PdfView::open(&p);
                            (v.scroll, v.zoom) = scroll;
                            doc.pdf = Some(Box::new(v));
                        } else {
                            match Doc::open(doc.id, &p, syn) {
                                Ok(mut fresh) => {
                                    fresh.buf.follow(&doc.buf);
                                    fresh.preview = doc.preview.take();
                                    fresh.top = doc.top;
                                    let pos = doc.caret.min(fresh.buf.len_chars());
                                    fresh.caret = pos;
                                    fresh.anchor = pos;
                                    *doc = fresh;
                                    self.say("Recargado", false);
                                }
                                Err(e) => self.say(format!("No se pudo recargar: {e}"), true),
                            }
                        }
                    }
                }
            }
            Action::ExNewFile(dir) => self.dialog = Some(Dialog::prompt("Nuevo archivo", String::new(), PromptKind::NewFile(dir))),
            Action::ExNewFolder(dir) => self.dialog = Some(Dialog::prompt("Nueva carpeta", String::new(), PromptKind::NewFolder(dir))),
            Action::ExRename(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.dialog = Some(Dialog::prompt("Renombrar", name, PromptKind::Rename(p)))
            }
            Action::ExDelete(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let what = if p.is_dir() { "la carpeta (con todo lo que tiene)" } else { "el archivo" };
                self.dialog =
                    Some(Dialog::confirm(format!("¿Eliminar {what} «{name}»? No se puede deshacer."), vec![("Eliminar".into(), Action::ExDeleteNow(p), true)]));
            }
            Action::ExDeleteNow(p) => {
                let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                match r {
                    Ok(()) => {
                        self.index_changed(&p);
                        self.say(format!("Eliminado {}", p.display()), false);
                        let mut k = self.docs.len();
                        while k > 0 {
                            k -= 1;
                            if self.docs[k].path.as_ref().is_some_and(|d| d.starts_with(&p)) && !self.docs[k].dirty() {
                                self.close_doc(k);
                            }
                        }
                        self.psearch.rerun = true;
                    }
                    Err(e) => self.say(format!("No se pudo eliminar: {e}"), true),
                }
                self.explorer.refresh();
            }
            Action::ExCopy(p) => {
                if p.exists() {
                    let name = file_name(&p);
                    self.file_clip = Some(FileClip { paths: vec![p], cut: false });
                    self.say(format!("Copiado {name}"), false);
                } else {
                    self.say(format!("No existe {}", p.display()), true);
                }
            }
            Action::ExCut(p) => {
                if p.exists() {
                    let name = file_name(&p);
                    self.file_clip = Some(FileClip { paths: vec![p], cut: true });
                    self.say(format!("Cortado {name}"), false);
                } else {
                    self.say(format!("No existe {}", p.display()), true);
                }
            }
            Action::ExPaste(dir) => self.paste_files(&dir),
            Action::Reveal(p) => {
                if !crate::sys::reveal(&p) {
                    self.say(format!("{} {}", crate::i18n::tr("No se pudo abrir"), p.display()), true);
                }
            }
            Action::RefreshExplorer => {
                self.explorer.refresh();
                // Y «Abrir rápido» y el índice, que ven también lo nuevo.
                self.start_index();
                self.say("Carpeta leída de nuevo", false);
            }
            Action::ToggleHidden => {
                self.settings.show_hidden = !self.settings.show_hidden;
                self.settings.save();
            }
            Action::SetExplorerSort(by) => {
                self.settings.explorer_sort = by.key().into();
                self.explorer.set_sort(by, self.settings.explorer_sort_reverse);
                self.settings.save();
            }
            Action::ToggleExplorerSortReverse => {
                self.settings.explorer_sort_reverse = !self.settings.explorer_sort_reverse;
                let by = crate::explorer::SortBy::from_key(&self.settings.explorer_sort);
                self.explorer.set_sort(by, self.settings.explorer_sort_reverse);
                self.settings.save();
            }
            Action::SetExplorerInfo(info) => {
                self.settings.explorer_info = info.key().into();
                self.settings.save();
            }
            Action::TrustFolder(yes) => {
                self.dialog = None;
                self.trust = Some(yes);
                if yes {
                    let root = self.root.to_string_lossy().into_owned();
                    if !self.settings.trusted_folders.contains(&root) {
                        self.settings.trusted_folders.push(root);
                        self.settings.save();
                    }
                    self.lsp_failed.clear();
                    self.say("Carpeta de confianza: se arrancan sus herramientas", false);
                } else {
                    self.say("Modo restringido: sin servidores de lenguaje ni formato al guardar", false);
                }
            }
            Action::OpenLink(url) => {
                if url.contains("://") || url.starts_with("mailto:") {
                    self.open_web(&url);
                } else if let Some(frag) = url.strip_prefix('#') {
                    // Si la vista previa no lo ha encontrado en el documento.
                    self.say(format!("{} «{frag}»", tr("No hay ninguna sección")), true);
                } else {
                    let (rel, frag) = match url.split_once('#') {
                        Some((r, f)) => (r, Some(f)),
                        None => (url.as_str(), None),
                    };
                    let rel = rel.split('?').next().unwrap_or("");
                    let base = self.doc().and_then(|d| d.path.as_ref()).and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or_else(|| self.root.clone());
                    let target = base.join(rel);
                    if target.is_file() {
                        self.open_path(&target);
                        // «otro.md#seccion»: a esa sección, en la vista previa o en el texto.
                        if let Some(frag) = frag.filter(|f| !f.is_empty()) {
                            if let Some(d) = self.docs.get_mut(self.active) {
                                if let Some(pv) = d.preview.as_mut() {
                                    pv.jump = Some(frag.to_string());
                                } else {
                                    let want = crate::preview::slug(frag);
                                    let text = d.buf.text();
                                    let line = text.lines().position(|l| {
                                        let h = l.trim_start();
                                        h.starts_with('#') && crate::preview::slug(h.trim_start_matches('#')) == want
                                    });
                                    if let Some(line) = line {
                                        self.open_at(&target, line, 0);
                                    }
                                }
                            }
                        }
                    } else {
                        self.say(format!("No existe {}", target.display()), true);
                    }
                }
            }
            Action::OpenAt(p, line, col) => self.open_at(&p, line, col),
            Action::QuickOpen => self.quick_open(),
            Action::KeepMine(id) => self.keep_mine(id),
            Action::ShowFault(id) => self.show_fault(id),
            Action::SaveAgain(id) => self.save_again(id),
            Action::SaveElsewhere(id) => self.save_elsewhere(id),
            Action::CompareDisk(id) => self.compare_disk(id),
            Action::ReloadDoc(id) => self.reload_doc(id),
            Action::SetEol(crlf) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    if d.crlf != crlf || d.cr_only {
                        d.crlf = crlf;
                        d.cr_only = false;
                        d.buf.mark_unsaved();
                    }
                }
            }
            Action::SetEncoding(w) => self.set_encoding(w),
            Action::ReopenLatin1 => self.reopen_latin1(),
            Action::HexView => {
                if let Some(p) = self.doc().and_then(|d| d.path.clone()) {
                    self.open_hex(&p);
                }
            }
            Action::EncodingMenu(at) => self.encoding_menu(at),
            // Imprimir y PDF: la ventana con las opciones; HTML y Markdown: dónde y cómo se llama.
            Action::Export(e) => self.export_dialog(e),
            Action::ExportTo(e, p) => self.export_doc(e, Some(p)),
            Action::SavePatch(text) => {
                self.new_doc();
                let syn = &self.syn;
                if let Some(d) = self.docs.last_mut() {
                    d.name = "cambios.patch".into();
                    d.insert_text(&text);
                    d.set_caret(0, false);
                    let s = syn.detect("cambios.patch", "");
                    d.syn.set_syntax(s);
                }
                self.run(Action::SaveAs, ctx);
            }
            Action::ClearRecent => {
                self.settings.recent_files.clear();
                self.settings.recent_folders.clear();
                self.settings.save();
            }
            other => missing(&other),
        }
    }

    pub fn new_doc(&mut self) {
        self.untitled += 1;
        let doc = Doc::untitled(self.next_id, self.untitled, &self.syn);
        self.next_id += 1;
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        self.focus = Focus::Editor;
        self.popup = None;
    }

    pub fn open_path(&mut self, path: &Path) {
        let path = crate::sys::canon(path);
        if let Some((name, text)) = self.compare_pending.take() {
            // Se había pedido un fichero con el que comparar, no abrirlo.
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let other = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.open_diff(&name, &text, &other, &String::from_utf8_lossy(&bytes));
                }
                Err(e) => self.say(format!("No se pudo leer {}: {e}", path.display()), true),
            }
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(&path)) {
            self.active = i;
        } else {
            let opened = if crate::media::is_image(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.image = Some(Box::new(crate::media::ImageView::open(&path, &self.ctx)));
                Ok(doc)
            } else if crate::sheet::is_sheet(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.sheet = Some(Box::new(crate::sheet::SheetView::open(&path, &self.ctx)));
                Ok(doc)
            } else if crate::media::is_pdf(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.pdf = Some(Box::new(crate::media::PdfView::open(&path)));
                Ok(doc)
            } else if crate::notes::is_note(&path) {
                // Una página de las notas: con formato.
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                let nv = crate::rich::NoteView::open(&path);
                doc.name = nv.title();
                doc.note = Some(Box::new(nv));
                Ok(doc)
            } else {
                Doc::open(self.next_id, &path, &self.syn).map(|mut d| {
                    // Un Word se ve con el tamaño de las vistas previas.
                    if d.office {
                        d.preview = d.preview.take().map(|pv| Box::new(pv.with_zoom(self.settings.preview_zoom)));
                        // Y en páginas, en cuanto estén.
                        d.pages_rx = Some(crate::office::start_pages(&path, &self.ctx));
                    }
                    d
                })
            };
            match opened {
                Ok(mut doc) => {
                    self.next_id += 1;
                    let big = doc.big();
                    let note = doc.enc_note.take();
                    // Una pestaña «sin título» vacía y sin tocar deja su sitio.
                    let replace = self.docs.len() == 1 && self.docs[0].path.is_none() && self.docs[0].buf.len_chars() == 0 && !self.docs[0].buf.dirty();
                    if replace {
                        self.docs[0] = doc;
                        self.active = 0;
                    } else {
                        self.docs.push(doc);
                        self.active = self.docs.len() - 1;
                    }
                    Settings::add_recent(&mut self.settings.recent_files, &path.to_string_lossy());
                    self.settings.save();
                    // (al final: antes, el «» de abajo borraba el aviso)
                    match (note, big) {
                        (Some(note), _) => self.say(note, true),
                        (None, true) => self.say(crate::chrome::BIG_NOTE, false),
                        _ => self.say("", false),
                    }
                }
                Err(e) if e.contains("bytes nulos") => {
                    // Un fichero binario: en hexadecimal.
                    self.open_hex(&path);
                    return;
                }
                Err(e) => {
                    self.say(format!("No se pudo abrir {}: {e}", path.display()), true);
                    return;
                }
            }
        }
        self.explorer.reveal(&path);
        self.focus = Focus::Editor;
        self.popup = None;
    }

    pub fn open_folder(&mut self, dir: &Path) {
        let dir = crate::sys::canon(dir);
        if !dir.is_dir() {
            self.say(format!("No es una carpeta: {}", dir.display()), true);
            return;
        }
        // La sesión de la carpeta que se deja, antes de cambiar de raíz.
        self.save_session(true);
        self.session_release();
        self.explorer.set_root(dir.clone());
        self.pending_run = None;
        self.pending_exit = None;
        self.root = dir.clone();
        self.terms.clear(); // la próxima terminal se abre en la carpeta nueva
        self.term_cur = 0;
        self.term_open = false;
        self.lsps.clear();
        self.disk = Default::default();
        self.lsp_failed.clear();
        self.trust = None;
        self.retest = Default::default();
        self.code = Default::default();
        Settings::add_recent(&mut self.settings.recent_folders, &dir.to_string_lossy());
        self.settings.last_root = dir.to_string_lossy().into_owned();
        self.settings.sidebar = true;
        self.side = SideTab::Explorer;
        self.settings.save();
        self.start_index();
        self.git_op(crate::git::GitOp::Refresh);
    }

    pub fn open_file_dialog(&mut self, mode: FileMode) {
        let (dir, name) = match (&mode, self.doc()) {
            (FileMode::SaveAs { .. }, Some(d)) => (
                d.path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_else(|| self.root.clone()),
                // Uno sin guardar que ya tiene nombre de fichero (un informe), con ese.
                d.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .or_else(|| Path::new(&d.name).extension().map(|_| d.name.clone()))
                    .unwrap_or_default(),
            ),
            (FileMode::OpenFolder, _) => (self.root.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.root.clone()), String::new()),
            _ => {
                (self.doc().and_then(|d| d.path.as_ref()).and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_else(|| self.root.clone()), String::new())
            }
        };
        self.dialog = Some(Dialog::file(mode, dir, name));
    }

    pub fn save_for_command(&mut self, i: usize) -> bool {
        self.save_doc(i, true, false)
    }

    pub fn save_doc_pub(&mut self, i: usize) -> bool {
        // Autoguardado y operaciones que necesitan el archivo en disco ya.
        self.save_doc(i, false, false)
    }

    pub(super) fn save_doc(&mut self, i: usize, format: bool, close: bool) -> bool {
        let Some(doc) = self.docs.get(i) else { return false };
        if doc.note.is_some() {
            let saved = self.save_note_doc(i);
            if saved && close {
                self.close_doc(i);
            }
            return saved;
        }
        if doc.temp || doc.office || (doc.is_media() && !doc.pdf.as_ref().is_some_and(|p| p.editable)) {
            if close && !doc.dirty() {
                self.close_doc(i);
            }
            return true;
        }
        if format && doc.format.as_ref().is_some_and(|job| job.save && job.current(doc, &self.root)) {
            if let Some(job) = &mut self.docs[i].format {
                job.close |= close;
            }
            return false;
        }
        let Some(path) = doc.path.clone() else {
            self.active = i;
            self.open_file_dialog(FileMode::SaveAs { doc: doc.id, close });
            return false;
        };
        self.request_save(i, path, format, false, close)
    }

    pub(super) fn request_save(&mut self, i: usize, path: PathBuf, format: bool, save_as: bool, close: bool) -> bool {
        let Some(doc) = self.docs.get_mut(i) else { return false };
        if !doc.is_media() && !doc.temp && !doc.office {
            doc.format = None;
            // Lo que diga el proyecto en su .editorconfig, y si no, los ajustes.
            let trim = crate::edconf::Conf::of(&path).trim.unwrap_or(self.settings.trim_on_save);
            if trim && !doc.big() {
                // Si se guarda solo, sin tocar la línea en la que se escribe.
                let here = self.quiet_save.then(|| doc.buf.line_of(doc.caret));
                doc.trim_trailing_but(here);
            }
            if format && self.settings.format_on_save && self.begin_format(i, &path, true, save_as, close) {
                return false;
            }
        }
        self.commit_save(i, path, save_as, close)
    }

    pub(crate) fn commit_save(&mut self, i: usize, path: PathBuf, save_as: bool, close: bool) -> bool {
        if let Some(doc) = self.docs.get_mut(i).filter(|d| !d.is_media() && !d.temp && !d.office) {
            crate::edconf::Conf::of(&path).prepare(doc);
        }
        if !self.save_doc_to(i, path.clone()) {
            return false;
        }
        if path.file_name().is_some_and(|n| n == ".editorconfig") {
            for d in self.docs.iter_mut().filter(|d| !d.is_media()) {
                if let Some(p) = &d.path {
                    d.indent = crate::edconf::Conf::of(p).indent(&d.indent);
                }
            }
        }
        if save_as {
            Settings::add_recent(&mut self.settings.recent_files, &path.to_string_lossy());
            if !cfg!(test) {
                self.settings.save();
            }
            self.explorer.reveal(&path);
        }
        if close {
            if let Some(upload) = &mut self.docs[i].upload {
                upload.close_after = true;
            } else if !self.docs[i].dirty() {
                self.close_doc(i);
            }
        }
        true
    }

    pub(crate) fn save_doc_to(&mut self, i: usize, path: PathBuf) -> bool {
        let Some(doc) = self.docs.get_mut(i) else { return false };
        let began = std::time::Instant::now();
        let changed_path = doc.path.as_ref() != Some(&path);
        let text = !doc.is_media();
        let result = if let Some(note) = doc.note.as_mut() {
            let result = note.save_to(&path);
            if result.is_ok() {
                self.notes.last_scan = None;
            }
            result
        } else if let Some(pdf) = doc.pdf.as_mut().filter(|p| p.editable && !doc.office) {
            if !changed_path && !pdf.dirty() && doc.remote.is_none() {
                return true;
            }
            if path == pdf.file && !pdf.dirty() {
                Ok(())
            } else {
                pdf.save_to(&path)
            }
        } else if !text || doc.office || doc.temp {
            Err(SaveError::before(SaveWhy::ReadOnly))
        } else {
            doc.save_to(&path)
        };
        if let Err(e) = result {
            let id = doc.id;
            self.failed(id, Fault::Save(e), !self.quiet_save);
            return false;
        }
        let doc = &mut self.docs[i];
        doc.fault = None;
        diag::note(
            Area::Save,
            Level::Info,
            "Guardado",
            &[
                ("tipo", Val::Is(diag::ext(&path))),
                ("tamaño", Val::Bytes(doc.buf.rope().len_bytes() as u64)),
                ("tardó", Val::Ms(began.elapsed().as_millis() as u64)),
            ],
        );
        if changed_path {
            if let Some(old) = &doc.path {
                for l in self.lsps.values_mut() {
                    l.close(old);
                }
            }
            doc.set_path(path.clone(), &self.syn);
            doc.remote = None;
            doc.upload = None;
        }
        if !text {
            doc.mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        } else if self.settings.local_history {
            crate::history::record(&path, doc.buf.rope());
        }
        let remote = doc.remote.is_some();
        match doc.enc_note.take() {
            Some(note) => self.say(note, true),
            None => self.say(format!("Guardado en {}", crate::chrome::short_path(&path.to_string_lossy())), false),
        }
        if remote {
            self.remote_upload(i);
        }
        self.explorer.refresh();
        self.index_changed(&path);
        self.lsp_saved(&path);
        self.retest_saved(&path);
        true
    }

    /// Cambia el nombre de un fichero o una carpeta, sin pisar nada, y pone al
    /// día lo que lo usa: los documentos abiertos, el índice y el explorador.
    pub fn rename_path(&mut self, old: &Path, new: &Path) -> Result<(), String> {
        let used = crate::sys::canon(&self.root).starts_with(old) || crate::notes::dir().starts_with(old);
        if used {
            return Err("Cid está usando esa carpeta (es la del proyecto o la de las notas, o las contiene)".into());
        }
        // En Windows, cambiar solo mayúsculas encuentra el mismo fichero.
        let same = cfg!(windows) && old.to_string_lossy().to_lowercase() == new.to_string_lossy().to_lowercase();
        if new.symlink_metadata().is_ok() && !same {
            return Err(format!("Ya existe {}", new.display()));
        }
        std::fs::rename(old, new).map_err(|e| format!("No se pudo renombrar: {e}"))?;
        self.index_changed(old);
        self.index_changed(new);
        self.retarget_open_docs(old, new);
        self.explorer.refresh();
        self.psearch.rerun = true;
        Ok(())
    }

    /// Si un fichero o una carpeta abiertos se han movido, que la pestaña siga
    /// ese mismo fichero en su sitio nuevo.
    pub(super) fn retarget_open_docs(&mut self, old: &Path, new: &Path) {
        let syn = &self.syn;
        for d in self.docs.iter_mut() {
            if let Some(p) = d.path.clone() {
                if let Ok(rest) = p.strip_prefix(old) {
                    let np = if rest.as_os_str().is_empty() { new.to_path_buf() } else { new.join(rest) };
                    if let Some(nv) = d.note.as_mut() {
                        nv.path = np.clone();
                    }
                    d.set_path(np, syn);
                }
            }
        }
    }

    /// Pegar en `dest` lo copiado o cortado en el explorador. Al copiar, si el
    /// nombre ya está, se pone «(copia)»; al cortar, no se pisa nada.
    pub(super) fn paste_files(&mut self, dest: &Path) {
        let Some(clip) = self.file_clip.clone() else {
            self.say("No hay nada que pegar", false);
            return;
        };
        if !dest.is_dir() {
            self.say(format!("No existe la carpeta {}", dest.display()), true);
            return;
        }
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut done = 0usize;
        let mut error: Option<String> = None;
        for src in &clip.paths {
            if !src.exists() {
                error = Some(format!("No existe {}", src.display()));
                break;
            }
            let is_dir = src.is_dir();
            if is_dir && dest.starts_with(src) {
                error = Some(if clip.cut {
                    "No se puede mover una carpeta dentro de sí misma".into()
                } else {
                    "No se puede copiar una carpeta dentro de sí misma".into()
                });
                break;
            }
            if clip.cut && src.parent() == Some(dest) {
                done += 1;
                continue;
            }
            let Some(name) = src.file_name() else {
                error = Some(format!("No se pudo copiar: {}", src.display()));
                break;
            };
            let base = dest.join(name);
            if clip.cut {
                if base.exists() {
                    error = Some(format!("Ya existe {}", base.display()));
                    break;
                }
                if let Err(e) = crate::fsutil::move_path(src, &base) {
                    error = Some(format!("No se pudo mover: {e}"));
                    break;
                }
                self.index_changed(src);
                self.index_changed(&base);
                moved.push((src.clone(), base));
            } else {
                let dst = crate::fsutil::unique_copy_dest(&base, is_dir);
                if let Err(e) = crate::fsutil::copy_path(src, &dst) {
                    let _ = crate::fsutil::remove_path(&dst);
                    error = Some(format!("No se pudo copiar: {e}"));
                    break;
                }
                self.index_changed(&dst);
            }
            done += 1;
        }
        for (old, new) in &moved {
            self.retarget_open_docs(old, new);
        }
        if done > 0 {
            self.explorer.refresh();
            if dest.starts_with(&self.root) {
                self.explorer.expanded.insert(dest.to_path_buf());
            }
            self.psearch.rerun = true;
        }
        if let Some(err) = error {
            self.say(err, true);
        } else if clip.cut {
            self.file_clip = None;
            self.say(format!("Movido a {}", dest.display()), false);
        } else {
            self.say(format!("Pegado en {}", dest.display()), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_writes_keep_the_document_and_its_destination() {
        let root = std::env::temp_dir().join(format!("cid-save-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.format_on_save = false;
        app.settings.local_history = false;
        let old = root.join("original.txt");
        std::fs::write(&old, "original").unwrap();
        // Un archivo en lugar del directorio padre falla también como administrador.
        let bad = old.join("otro.rs");
        let mut d = Doc::open(1, &old, &app.syn).unwrap();
        d.insert_text("🌍");
        d.latin1 = true;
        d.remote = Some(crate::remote::RemoteFile { conn: Default::default(), path: "/original".into(), unsynced: false });
        app.docs = vec![d];
        app.active = 0;
        app.run(Action::SaveAsPath(1, bad.clone(), false), &ctx);
        let d = &app.docs[0];
        assert_eq!(d.path.as_ref(), Some(&old));
        assert_eq!(d.name, "original.txt");
        assert!(d.dirty() && d.latin1 && d.enc_note.is_none() && d.remote.is_some());
        let copy = root.join("copia.txt");
        assert!(app.save_doc_to(0, copy.clone()));
        let d = &app.docs[0];
        assert_eq!(d.path.as_ref(), Some(&copy));
        assert!(d.remote.is_none() && !d.dirty() && !d.latin1);
        assert!(std::fs::read_to_string(copy).unwrap().contains('🌍'));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "original");

        let mut d = Doc::media(2, &bad, &app.syn);
        let mut note = crate::rich::NoteView::open(&bad);
        note.dirty = true;
        d.note = Some(Box::new(note));
        app.docs = vec![d];
        app.run(Action::CloseTab(0), &ctx);
        assert!(app.docs[0].needs_explicit_save() && app.dialog.is_some());
        app.run(Action::SaveAndClose(2), &ctx);
        assert!(app.docs[0].dirty());
        app.close_doc(0);
        assert_eq!(app.docs.len(), 1);
        let dest = root.join("nota.html");
        assert!(app.save_doc_to(0, dest.clone()));
        assert_eq!(app.docs[0].note.as_ref().unwrap().path, dest);
        assert!(dest.is_file() && !app.docs[0].dirty());
        app.close_doc(0);
        assert!(app.docs.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
