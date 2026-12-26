//! Las pestañas y las ventanas: pasar de una a otra, moverlas, cerrarlas y salir.

use super::*;

impl App {
    pub(super) fn run_windows(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::LayoutApply(i) => self.apply_layout(i),
            Action::LayoutDelete(i) => self.delete_layout(i),
            Action::LayoutSave => self.dialog = Some(Dialog::prompt("Nombre de la disposición", String::new(), PromptKind::Layout)),
            Action::ForTab(id, inner) => {
                let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
                let a = match *inner {
                    Action::Activate(_) => Action::Activate(i),
                    Action::SplitWith(_) => Action::SplitWith(i),
                    Action::CloseTab(_) => Action::CloseTab(i),
                    Action::CloseOthers(_) => Action::CloseOthers(i),
                    Action::MoveTab(_, to) => Action::MoveTab(i, to),
                    other => other,
                };
                self.run(a, ctx);
            }
            Action::CloseTab(i) => {
                // «La de ahora» (la paleta y los atajos la piden así).
                let i = if i == usize::MAX { self.active } else { i };
                self.save_note_doc(i);
                if let Some(doc) = self.docs.get(i) {
                    if doc.dirty() {
                        self.active = i;
                        self.dialog = Some(Dialog::confirm(
                            format!("«{}» tiene cambios sin guardar.", doc.name),
                            vec![("Guardar".into(), Action::SaveAndClose(doc.id), true), ("No guardar".into(), Action::ForceClose(doc.id), false)],
                        ));
                    } else {
                        self.close_doc(i);
                    }
                }
            }
            Action::ForceClose(id) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.remove_doc(i);
                }
            }
            Action::SaveAndClose(id) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.save_doc(i, true, true);
                }
            }
            Action::CloseOthers(i) => {
                if i < self.docs.len() {
                    let keep = self.docs[i].id;
                    let mut k = self.docs.len();
                    while k > 0 {
                        k -= 1;
                        if self.docs[k].id != keep && !self.docs[k].dirty() {
                            self.close_doc(k);
                        }
                    }
                    self.active = self.docs.iter().position(|d| d.id == keep).unwrap_or(0);
                }
            }
            Action::NextTab => {
                if !self.docs.is_empty() {
                    self.active = (self.active + 1) % self.docs.len();
                    self.popup = None;
                }
            }
            Action::PrevTab => {
                if !self.docs.is_empty() {
                    self.active = (self.active + self.docs.len() - 1) % self.docs.len();
                    self.popup = None;
                }
            }
            Action::NewWindow => self.out.push(HostReq::NewWindow),
            Action::MoveTab(i, to) => {
                if let Some(d) = self.docs.get(i) {
                    self.out.push(HostReq::MoveTab(d.id, to));
                }
            }
            Action::CloseWindow => {
                if self.others.is_empty() {
                    // La última ventana: es salir.
                    self.run(Action::Quit, ctx);
                    return;
                }
                for i in 0..self.docs.len() {
                    self.save_note_doc(i);
                }
                // Quedan otras ventanas: se pregunta siempre, también en la
                // principal. Lo que dejara en la sesión no duraría: la ventana
                // que sigue reescribe la sesión con lo suyo y borra lo demás.
                let dirty: Vec<&str> = self.docs.iter().filter(|d| d.dirty()).map(|d| d.name.as_str()).collect();
                if dirty.is_empty() {
                    self.run(Action::ForceCloseWindow, ctx);
                } else {
                    let text = if dirty.len() == 1 {
                        format!("«{}» tiene cambios sin guardar.", dirty[0])
                    } else {
                        format!("Hay {} archivos con cambios sin guardar.", dirty.len())
                    };
                    self.dialog = Some(Dialog::confirm(
                        text,
                        vec![
                            ("Guardar todo y cerrar".into(), Action::SaveAllAndCloseWindow, true),
                            ("Cerrar sin guardar".into(), Action::ForceCloseWindow, false),
                        ],
                    ));
                }
            }
            Action::SaveAllAndCloseWindow => {
                self.run(Action::SaveAll, ctx);
                self.pending_exit = Some(Action::ForceCloseWindow);
                self.finish_pending_exit(ctx);
            }
            Action::ForceCloseWindow => {
                self.save_session(true);
                self.quitting = true;
                self.out.push(HostReq::Close);
            }
            Action::Quit if !self.others.is_empty() => {
                // Salir es de todas las ventanas: lo hace el conjunto.
                self.out.push(HostReq::QuitAll);
            }
            Action::Quit => {
                for i in 0..self.docs.len() {
                    self.save_note_doc(i);
                }
                let dirty: Vec<&str> = self.docs.iter().filter(|d| d.dirty()).map(|d| d.name.as_str()).collect();
                let dirty: Vec<String> = dirty.into_iter().map(str::to_string).collect();
                // Con la sesión, lo que está sin guardar se queda guardado aparte: no se pregunta
                // (si de verdad se ha podido guardar; las notas y los PDF no van en ella).
                if dirty.is_empty() || (!self.docs.iter().any(Doc::needs_explicit_save) && self.save_session(true)) {
                    self.run(Action::ForceQuit, ctx);
                } else {
                    let text = if dirty.len() == 1 {
                        format!("«{}» tiene cambios sin guardar.", dirty[0])
                    } else {
                        format!("Hay {} archivos con cambios sin guardar.", dirty.len())
                    };
                    self.dialog = Some(Dialog::confirm(
                        text,
                        vec![("Guardar todo y salir".into(), Action::SaveAllAndQuit, true), ("Salir sin guardar".into(), Action::ForceQuit, false)],
                    ));
                }
            }
            Action::SaveAllAndQuit => {
                self.run(Action::SaveAll, ctx);
                self.pending_exit = Some(Action::ForceQuit);
                self.finish_pending_exit(ctx);
            }
            Action::ForceQuit => {
                self.save_session(true);
                self.session_release();
                self.quitting = true;
                self.settings.save();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Action::Activate(i) => {
                if i < self.docs.len() {
                    self.active = i;
                    self.focus = Focus::Editor;
                    self.popup = None;
                    release_focus(ctx);
                }
            }
            other => missing(&other),
        }
    }

    pub fn close_doc_pub(&mut self, i: usize) {
        self.close_doc(i);
    }

    pub(super) fn close_doc(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if !self.save_note_doc(i) {
            return;
        }
        self.remove_doc(i);
    }

    pub(super) fn remove_doc(&mut self, i: usize) {
        let doc = self.docs.remove(i);
        if let Some(p) = &doc.path {
            for l in self.lsps.values_mut() {
                l.close(p);
            }
        }
        if self.active > i || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.popup = None;
    }

    /// Cómo se llama esta ventana en los menús de las demás.
    pub fn window_label(&self) -> String {
        let folder = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
        match self.doc() {
            Some(d) if self.docs.len() > 1 => format!("{} (+{}) — {folder}", d.name, self.docs.len() - 1),
            Some(d) => format!("{} — {folder}", d.name),
            None => folder,
        }
    }

    /// La ventana ha cambiado de sitio (pasa a ser la principal): el título
    /// hay que volver a ponérselo a la ventana del sistema.
    pub fn rehome(&mut self) {
        self.secondary = false;
        self.title.clear();
        self.session_saved.clear();
    }

    /// Saca un fichero de esta ventana, tal como está, para llevarlo a otra.
    pub fn take_doc(&mut self, id: u64) -> Option<Doc> {
        let i = self.docs.iter().position(|d| d.id == id)?;
        self.save_note_doc(i);
        let doc = self.docs.remove(i);
        if let Some(p) = &doc.path {
            for l in self.lsps.values_mut() {
                l.close(p);
            }
        }
        if self.active > i || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.tab_drag == Some(id) {
            self.tab_drag = None;
        }
        self.popup = None;
        Some(doc)
    }

    /// Recibe un fichero que viene de otra ventana, con su texto, sus cambios
    /// sin guardar y su historial de deshacer.
    pub fn adopt_doc(&mut self, mut doc: Doc) {
        doc.id = self.next_id;
        self.next_id += 1;
        doc.hot.clear();
        doc.reveal = true;
        self.focus = Focus::Editor;
        self.popup = None;
        // Si ya estaba abierto aquí, no se repite (salvo que los dos tengan cambios).
        let same = doc.path.as_ref().and_then(|p| self.docs.iter().position(|d| d.path.as_ref() == Some(p)));
        if let Some(i) = same {
            let (mine, theirs) = (self.docs[i].dirty(), doc.dirty());
            if !(mine && theirs) {
                if theirs {
                    self.docs[i] = doc;
                }
                self.active = i;
                return;
            }
        }
        // Una pestaña «sin título» vacía y sin tocar deja su sitio.
        let replace = self.docs.len() == 1 && self.docs[0].path.is_none() && self.docs[0].buf.len_chars() == 0 && !self.docs[0].buf.dirty();
        if replace {
            self.docs[0] = doc;
            self.active = 0;
        } else {
            self.docs.push(doc);
            self.active = self.docs.len() - 1;
        }
    }

    pub fn finish_pending_exit(&mut self, ctx: &egui::Context) {
        if self.pending_exit.is_none() || self.docs.iter().any(|d| d.format.is_some() || d.upload.is_some()) {
            return;
        }
        if let Some(action) = self.pending_exit.take() {
            if self.docs.iter().any(Doc::dirty) {
                if !self.note_bad {
                    self.say("Quedan cambios sin guardar", true);
                }
            } else {
                self.run(action, ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (App, egui::Context, PathBuf) {
        let root = std::env::temp_dir().join(format!("cid-ventanas-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.format_on_save = false;
        app.settings.local_history = false;
        for k in 1..=3u64 {
            let p = root.join(format!("{k}.txt"));
            std::fs::write(&p, "en el disco").unwrap();
            app.docs.push(Doc::open(k, &p, &app.syn).unwrap());
        }
        (app, ctx, root)
    }

    fn ids(app: &App) -> Vec<u64> {
        app.docs.iter().map(|d| d.id).collect()
    }

    #[test]
    fn cerrar_pestañas() {
        let (mut app, ctx, root) = setup("pestañas");
        app.docs[1].insert_text("mío ");
        // Con cambios se pregunta; mientras, otra puede cerrarse: va por su id.
        app.run(Action::CloseTab(1), &ctx);
        assert!(matches!(app.dialog, Some(Dialog::Confirm { .. })) && ids(&app) == [1, 2, 3]);
        app.run(Action::CloseTab(0), &ctx);
        assert_eq!(ids(&app), [2, 3]);
        // Cerrar las demás no se lleva la que tiene cambios.
        app.run(Action::CloseOthers(1), &ctx);
        assert_eq!((ids(&app), app.active), (vec![2, 3], 1));
        app.run(Action::SaveAndClose(2), &ctx);
        assert_eq!(ids(&app), [3]);
        assert_eq!(std::fs::read_to_string(root.join("2.txt")).unwrap(), "mío en el disco");
        // Una acción de una pestaña que ya no está no toca otra.
        app.run(Action::ForTab(2, Box::new(Action::CloseTab(0))), &ctx);
        app.run(Action::ForceClose(2), &ctx);
        assert_eq!(ids(&app), [3]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cerrar_la_ventana_y_salir() {
        let (mut app, ctx, root) = setup("salir");
        // Con otras ventanas, salir es de todas: lo hace el conjunto.
        app.others = vec![(2, "otra".into())];
        app.run(Action::Quit, &ctx);
        assert!(matches!(app.out[..], [HostReq::QuitAll]) && !app.quitting);
        app.out.clear();
        // Cerrar esta pregunta por lo que está sin guardar.
        app.docs[0].insert_text("mío ");
        app.run(Action::CloseWindow, &ctx);
        assert!(app.dialog.is_some() && app.out.is_empty() && !app.quitting);
        app.run(Action::SaveAllAndCloseWindow, &ctx);
        assert!(app.quitting && matches!(app.out[..], [HostReq::Close]));
        assert_eq!(std::fs::read_to_string(root.join("1.txt")).unwrap(), "mío en el disco");
        // Si algo no se ha podido guardar, no se cierra.
        let (mut app, ctx, root2) = setup("no-cierra");
        app.others = vec![(2, "otra".into())];
        app.docs[0].insert_text("mío ");
        std::fs::remove_dir_all(&root2).unwrap();
        std::fs::write(&root2, "").unwrap();
        app.run(Action::SaveAllAndCloseWindow, &ctx);
        assert!(!app.quitting && app.docs[0].dirty() && app.docs[0].fault.is_some());
        std::fs::remove_file(root2).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn llevar_una_pestaña_a_otra_ventana() {
        let (mut app, ctx, root) = setup("mover");
        app.docs[1].insert_text("mío ");
        app.run(Action::MoveTab(1, Some(7)), &ctx);
        assert!(matches!(app.out[..], [HostReq::MoveTab(2, Some(7))]));
        // Va con lo que tenía sin guardar.
        let doc = app.take_doc(2).unwrap();
        let mut other = App::new_window(&ctx, root.clone(), 7);
        other.adopt_doc(doc);
        assert_eq!(ids(&app), [1, 3]);
        let d = other.docs.last().unwrap();
        assert!(d.dirty() && d.buf.text() == "mío en el disco" && d.path.as_deref() == Some(&*root.join("2.txt")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
