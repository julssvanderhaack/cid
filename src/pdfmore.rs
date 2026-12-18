//! Más cosas del lector de PDF (es un submódulo de `pdfview.rs`): el
//! autoguardado para recuperar lo que no se guardó si Cid se cierra de golpe,
//! la numeración propia de las páginas, girar la vista, las capas, los
//! adjuntos, partir y juntar, las propiedades y la nitidez con mucho zoom.

use super::*;
use std::hash::{Hash, Hasher};

/// Cada cuánto se guarda una copia de lo que está sin guardar.
const AUTOSAVE_SECS: f64 = 60.0;

/// La carpeta de las copias para recuperar.
fn recover_dir() -> Option<PathBuf> {
    crate::sys::state_base().map(|b| b.join("cid").join("pdf-recuperar"))
}

/// La copia para recuperar de un fichero (y sus datos: de qué fichero es).
pub(super) fn recover_paths(file: &Path) -> Option<(PathBuf, PathBuf)> {
    let canon = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    canon.hash(&mut h);
    let dir = recover_dir()?;
    let k = format!("{:016x}", h.finish());
    Some((dir.join(format!("{k}.pdf")), dir.join(format!("{k}.txt"))))
}

/// El autoguardado en curso.
#[derive(Default)]
pub struct Autosave {
    /// Cuándo se guardó la última copia (o cuándo empezó a estar sin guardar).
    last: Option<f64>,
    /// La versión que se guardó, para no repetirla.
    saved: Option<(usize, usize, usize, usize)>,
    rx: Option<Receiver<Result<(), String>>>,
    /// Hay una copia de la otra vez: se pregunta si recuperarla.
    pub offer: Option<PathBuf>,
}

impl PdfView {
    /// Lo que identifica lo que hay sin guardar (si cambia, hay que volver a copiarlo).
    fn unsaved_key(&self) -> (usize, usize, usize, usize) {
        let vals = self.changed.iter().map(|&i| self.fields.get(i).map(|f| f.value.len() + i * 7919).unwrap_or(0)).sum();
        (self.serial, self.changed.len(), self.stamps.len(), vals)
    }

    /// Cada minuto, si hay algo sin guardar, se deja una copia aparte (en
    /// otro hilo); al guardar o al cerrarlo sin guardar, se borra.
    pub(super) fn tick_autosave(&mut self, now: f64, ctx: &egui::Context) {
        if let Some(rx) = &self.autosave.rx {
            match rx.try_recv() {
                Ok(_) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.autosave.rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
            }
        }
        if !self.editable || !self.dirty() {
            self.autosave.last = None;
            return;
        }
        let last = *self.autosave.last.get_or_insert(now);
        if now - last < AUTOSAVE_SECS {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(AUTOSAVE_SECS - (now - last) + 0.5));
            return;
        }
        if self.job.is_some() || !self.queue.is_empty() || self.srx.is_some() {
            return;
        }
        self.autosave.last = Some(now);
        let key = self.unsaved_key();
        if self.autosave.saved == Some(key) {
            return;
        }
        self.autosave.saved = Some(key);
        self.write_recovery();
    }

    /// Escribe la copia para recuperar (en otro hilo).
    pub(super) fn write_recovery(&mut self) {
        let Some((pdf, info)) = recover_paths(&self.file) else { return };
        let (from, fields, widgets, changed, stamps) = (self.path.clone(), self.fields.clone(), self.widgets.clone(), self.changed.clone(), self.stamp_list());
        let (enc, file) = (self.enc.clone(), self.file.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = (|| -> Result<(), String> {
                std::fs::create_dir_all(pdf.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
                let tmp = pdf.with_extension("tmp.pdf");
                crate::pdfdoc::save(&from, &tmp, &fields, &widgets, &changed, &stamps)?;
                // Si el fichero estaba cifrado, la copia también.
                if let Some(state) = enc {
                    let mut d = crate::pdfops::load(&tmp, None)?;
                    d.encryption_state = None;
                    d.encrypt(&state).map_err(|e| e.to_string())?;
                    crate::pdfops::write(&mut d, &tmp)?;
                }
                std::fs::rename(&tmp, &pdf).map_err(|e| e.to_string())?;
                crate::fsutil::write_atomic(&info, file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())
            })();
            let _ = tx.send(r);
        });
        self.autosave.rx = Some(rx);
    }

    /// Borra la copia para recuperar (guardado, o cerrado sin guardar).
    pub(super) fn drop_recovery(&mut self) {
        if let Some(rx) = self.autosave.rx.take() {
            let _ = rx.recv();
        }
        self.autosave.saved = None;
        self.autosave.last = None;
        if let Some((pdf, info)) = recover_paths(&self.file) {
            let _ = std::fs::remove_file(pdf);
            let _ = std::fs::remove_file(info);
        }
    }

    /// Al abrir: si quedó una copia de la otra vez (más nueva que el fichero), se ofrece.
    pub(super) fn find_recovery(&mut self) {
        let Some((pdf, info)) = recover_paths(&self.file) else { return };
        let same = std::fs::read_to_string(&info).is_ok_and(|p| Path::new(p.trim()) == self.file || std::fs::canonicalize(p.trim()).ok() == std::fs::canonicalize(&self.file).ok());
        let newer = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        if same && pdf.is_file() && newer(&pdf) >= newer(&self.file) {
            self.autosave.offer = Some(pdf);
        }
    }

    /// Recupera lo de la otra vez: pasa a ser una versión (se puede deshacer).
    pub fn recover(&mut self) -> Result<(), String> {
        let Some(rec) = self.autosave.offer.take() else { return Ok(()) };
        let mut d = crate::pdfops::load(&rec, self.password.as_deref())?;
        d.encryption_state = None;
        let to = self.next_path();
        crate::pdfops::write(&mut d, &to)?;
        self.versions.push(to.clone());
        self.redo.clear();
        self.switch_to(to);
        Ok(())
    }

    /// Descarta lo de la otra vez.
    pub fn discard_recovery(&mut self) {
        self.autosave.offer = None;
        self.drop_recovery();
    }

    /// El aviso de que hay algo que recuperar (arriba, sobre las páginas).
    pub(super) fn recover_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        if self.autosave.offer.is_none() || self.locked {
            return;
        }
        let t = &lk.t;
        let h = lk.size * 2.6;
        let r = Rect::from_min_size(rect.min + vec2(12.0, 8.0), vec2(rect.width() - 24.0, h));
        let p = ui.painter();
        p.rect_filled(r, lk.radius, mix(t.bg, t.warn, 0.18));
        p.rect_stroke(r, lk.radius, Stroke::new(1.0, t.warn), StrokeKind::Inside);
        let bw = 110.0;
        let id = Id::unique(("pdf-recover", &self.file));
        let msg = tr("Cid se cerró sin guardar los cambios de este PDF. ¿Recuperarlos?");
        p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, msg, ui_font(lk.size), t.fg);
        let b2 = Rect::from_min_size(pos2(r.right() - 8.0 - bw, r.top() + 5.0), vec2(bw, h - 10.0));
        let b1 = b2.translate(vec2(-bw - 8.0, 0.0));
        if crate::widgets::outline_button(ui, b1, id.with("ok"), "Recuperar", lk, true).clicked() {
            if let Err(e) = self.recover() {
                self.notice = Some((e, true));
            }
        }
        if crate::widgets::outline_button(ui, b2, id.with("no"), "Descartar", lk, false).clicked() {
            self.discard_recovery();
        }
    }
}

impl PdfView {
    // ---- cambiado en el disco (por otro programa, o por el agente) ------------------

    fn file_mtime(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(&self.file).and_then(|m| m.modified()).ok()
    }

    /// Lo que hay en el disco ahora es lo de partida.
    pub(super) fn note_disk(&mut self) {
        self.disk = self.file_mtime();
    }

    /// Si el fichero ha cambiado en el disco y aquí no hay nada sin guardar,
    /// se vuelve a leer (sin perder la página); si hay algo, se avisa una vez.
    pub(super) fn tick_disk(&mut self, now: f64) {
        if now - self.disk_t < 1.0 || !self.editable || self.locked {
            return;
        }
        self.disk_t = now;
        let m = self.file_mtime();
        if m.is_none() || m == self.disk {
            return;
        }
        if self.dirty() || self.job.is_some() || !self.queue.is_empty() {
            if self.disk_warned != m {
                self.disk_warned = m;
                self.notice = Some((tr("El PDF ha cambiado en el disco; al guardar, se quedará lo de aquí").into_owned(), true));
            }
            return;
        }
        self.disk = m;
        self.redo.clear();
        if let Some(pw) = self.password.clone() {
            if self.unlock(&pw).is_err() {
                return;
            }
        } else {
            self.base = self.file.clone();
            self.enc = None;
            self.remember_encryption();
            self.switch_to(self.file.clone());
        }
        self.notice = Some((tr("El PDF ha cambiado en el disco; vuelto a leer").into_owned(), false));
    }

    // ---- la numeración de las páginas -------------------------------------------------

    /// Cómo se llama la página `n` (la del PDF, si tiene, o su número).
    pub fn page_label(&self, n: usize) -> String {
        self.labels.get(n.wrapping_sub(1)).filter(|l| !l.is_empty()).cloned().unwrap_or_else(|| n.to_string())
    }

    /// Lo de detrás del número de página en la barra: «/ 120», o con
    /// numeración propia, «(4 de 120)».
    pub(super) fn of_text(&self) -> String {
        if self.has_labels() {
            tr(&format!("({} de {})", self.current, self.pages)).into_owned()
        } else {
            format!("/ {}", self.pages)
        }
    }

    /// Tiene numeración propia (distinta de 1, 2, 3…).
    pub fn has_labels(&self) -> bool {
        self.labels.iter().enumerate().any(|(i, l)| *l != (i + 1).to_string())
    }

    /// La página que se pide escribiendo (su nombre, como «iv», o su número).
    pub fn page_from_label(&self, s: &str) -> Option<usize> {
        let s = s.trim();
        if let Some(i) = self.labels.iter().position(|l| l.eq_ignore_ascii_case(s)) {
            return Some(i + 1);
        }
        s.parse::<usize>().ok().filter(|n| *n >= 1 && *n <= self.pages)
    }

    // ---- las miniaturas --------------------------------------------------------------

    /// El ancho en píxeles al que se dibujan las miniaturas (nunca múltiplo de 64).
    pub(super) fn thumb_w(&self) -> u32 {
        let w = (THUMB_W as f32 * self.thumb_zoom.max(1.0)).round() as u32;
        if w % 64 == 0 {
            w + 1
        } else {
            w
        }
    }

    /// Más pequeñas o más grandes (del 50 al 150 %).
    pub fn set_thumb_zoom(&mut self, z: f32) {
        let z = (z * 4.0).round() / 4.0;
        let z = z.clamp(0.5, 1.5);
        if z != self.thumb_zoom {
            // Más grandes: hacen falta con más detalle.
            if self.thumb_w() != { let old = self.thumb_zoom; self.thumb_zoom = z; let w = self.thumb_w(); self.thumb_zoom = old; w } {
                self.thumbs.clear();
                self.thumb_pending.clear();
            }
            self.thumb_zoom = z;
        }
    }

    /// La fila de «tamaño de las miniaturas»: − 100 % +.
    pub(super) fn thumb_size_bar(&mut self, ui: &mut Ui, r: Rect, lk: &Look) -> bool {
        let t = &lk.t;
        let h = r.height() - 4.0;
        let p = ui.painter().clone();
        p.text(pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, tr("Tamaño"), ui_font(lk.size * 0.85), t.muted);
        let plus = Rect::from_min_size(pos2(r.right() - h, r.top() + 2.0), vec2(h, h));
        let label = Rect::from_min_size(pos2(plus.left() - 52.0, plus.top()), vec2(50.0, h));
        let minus = Rect::from_min_size(pos2(label.left() - h - 2.0, plus.top()), vec2(h, h));
        let rm = icon_button(ui, minus, Id::unique(("pdf-thumb-small", &self.file)), Icon::Minimize, lk, false, true);
        let rp = icon_button(ui, plus, Id::unique(("pdf-thumb-big", &self.file)), Icon::Plus, lk, false, true);
        p.text(label.center(), Align2::CENTER_CENTER, format!("{:.0} %", self.thumb_zoom * 100.0), ui_font(lk.size * 0.85), t.fg);
        let mut clicked = false;
        if rm.clicked() {
            self.set_thumb_zoom(self.thumb_zoom - 0.25);
            clicked = true;
        }
        if rp.clicked() {
            self.set_thumb_zoom(self.thumb_zoom + 0.25);
            clicked = true;
        }
        rm.on_hover_text(tr("Miniaturas más pequeñas (se ven más páginas)"));
        rp.on_hover_text(tr("Miniaturas más grandes"));
        clicked
    }

    // ---- girar la vista ----------------------------------------------------------------

    /// Gira lo que se ve (no el PDF) `by` cuartos de vuelta a la derecha.
    pub fn turn_view(&mut self, by: i32) {
        // Lo puesto sin guardar va antes al PDF (sus sitios cambian al girar).
        if let Err(e) = self.bake() {
            self.notice = Some((e, true));
            return;
        }
        self.view_rot = (self.view_rot as i32 + by).rem_euclid(4) as u8;
        if self.view_rot != 0 && !matches!(self.mode, Mode::Select) {
            self.mode = Mode::Select;
        }
        self.drawing = None;
        self.typing_box = None;
        self.measures.clear();
        self.measure_from = None;
        self.redactions.clear();
        self.switch_to(self.path.clone());
    }

    // ---- las capas -----------------------------------------------------------------------

    /// Enciende o apaga una capa (solo en lo que se ve).
    pub fn toggle_layer(&mut self, id: lopdf::ObjectId) {
        if !self.layers_off.remove(&id) {
            self.layers_off.insert(id);
        }
        self.apply_layers();
    }

    /// Vuelve a dibujar con las capas como estén (en otro hilo).
    pub(super) fn apply_layers(&mut self) {
        let (path, off, bare) = (self.path.clone(), self.layers_off.clone(), self.bare.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = (|| -> Result<(), String> {
                let base = match bare {
                    Some(b) => (*b).clone(),
                    None => std::fs::read(&path).map_err(|e| e.to_string())?,
                };
                let bytes = if off.is_empty() { base } else { crate::pdfmeta::with_layers(&base, &off)? };
                crate::pdf::set_bare(&path, bytes)
            })();
            let _ = tx.send(r);
        });
        self.layer_rx = Some(rx);
    }

    pub(super) fn tick_layers(&mut self) {
        if let Some(Ok(r)) = self.layer_rx.as_ref().map(|rx| rx.try_recv()) {
            self.layer_rx = None;
            if let Err(e) = r {
                self.notice = Some((e, true));
            }
            self.redraw();
            self.tiles.clear();
        }
    }

    pub(super) fn layers_ui(&mut self, ui: &mut Ui, list: Rect, lk: &Look) -> bool {
        let t = lk.t.clone();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(6.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(list);
        child.add_space(4.0);
        child.add(egui::Label::new(egui::RichText::new(tr("Enciende o apaga cada capa: cambia lo que se ve, no el PDF.")).color(t.muted).size(lk.size * 0.85)).wrap());
        child.add_space(6.0);
        let mut flip = None;
        egui::ScrollArea::vertical().id_salt(("pdf-layers", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
            for l in &self.layers {
                let mut on = !self.layers_off.contains(&l.id);
                ui.horizontal(|ui| {
                    ui.add_space(14.0 * l.level as f32);
                    if ui.checkbox(&mut on, l.name.as_str()).changed() {
                        flip = Some(l.id);
                    }
                });
            }
        });
        if let Some(id) = flip {
            self.toggle_layer(id);
            return true;
        }
        false
    }

    pub fn has_layers(&self) -> bool {
        !self.layers.is_empty()
    }

    // ---- los adjuntos --------------------------------------------------------------------

    pub fn attachment_name(&self, i: usize) -> String {
        self.attachments.get(i).map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "adjunto".into())
    }

    /// Los bytes de un adjunto.
    pub fn attachment_data(&self, i: usize) -> Result<(String, Vec<u8>), String> {
        let a = self.attachments.get(i).ok_or("no está el adjunto")?;
        let d = crate::pdfops::load(&self.path, None)?;
        Ok((a.name.clone(), crate::pdfmeta::attachment_bytes(&d, &a.at)?))
    }

    /// Abre un adjunto (una copia, en la carpeta de trabajo).
    pub fn open_attachment(&mut self, i: usize) {
        match self.attachment_data(i) {
            Ok((name, bytes)) => {
                let safe: String = name.chars().map(|c| if c == '/' || c == '\\' || c == ':' { '_' } else { c }).collect();
                let dir = self.work.join(format!("adjunto-{i}"));
                let to = dir.join(if safe.is_empty() { "adjunto".to_string() } else { safe });
                match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&to, bytes)) {
                    Ok(()) => self.ask = Some(PdfAsk::Open(to)),
                    Err(e) => self.notice = Some((e.to_string(), true)),
                }
            }
            Err(e) => self.notice = Some((e, true)),
        }
    }

    /// Mete un fichero como adjunto.
    pub fn attach_file(&mut self, path: &Path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "adjunto".into());
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.notice = Some((e.to_string(), true));
                return;
            }
        };
        self.queue_op("Adjuntando…", move |_, d, _| crate::pdfmeta::add_attachment(d, &name, &bytes).map(|_| tr("Adjuntado").into_owned()));
        self.side = SideTab::Attachments;
    }

    pub fn remove_attachment(&mut self, i: usize) {
        let Some(a) = self.attachments.get(i).cloned() else { return };
        match a.at {
            crate::pdfmeta::AttAt::Names(k) => self.queue_op("Quitando el adjunto…", move |_, d, _| crate::pdfmeta::remove_attachment(d, &k).map(|_| String::new())),
            crate::pdfmeta::AttAt::Annot(id) => {
                let page = a.page.unwrap_or(1);
                self.queue_op("Quitando el adjunto…", move |_, d, _| crate::pdfops::delete_annot(d, page, id).map(|_| String::new()));
            }
        }
    }

    pub(super) fn attachments_ui(&mut self, ui: &mut Ui, list: Rect, lk: &Look) -> bool {
        let t = lk.t.clone();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(6.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(list);
        child.add_space(4.0);
        let mut clicked = false;
        if self.editable && self.chrome && child.add_sized(vec2(child.available_width(), lk.size * 2.0), egui::Button::new(tr("Adjuntar un fichero…"))).clicked() {
            self.ask = Some(PdfAsk::Attach);
            clicked = true;
        }
        child.add_space(6.0);
        if self.attachments.is_empty() {
            child.add(egui::Label::new(egui::RichText::new(tr("Este PDF no lleva ficheros adjuntos.")).color(t.muted)).wrap());
            return clicked;
        }
        let (mut open, mut save, mut remove, mut go) = (None, None, None, None);
        egui::ScrollArea::vertical().id_salt(("pdf-atts", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
            for (i, a) in self.attachments.iter().enumerate() {
                egui::Frame::new().fill(t.surface).corner_radius(lk.radius).inner_margin(egui::Margin::symmetric(8, 6)).stroke(Stroke::new(1.0, t.border)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new(a.name.as_str()).strong());
                    let mut info = Vec::new();
                    if let Some(sz) = a.size {
                        info.push(human_size(sz));
                    }
                    if let Some(p) = a.page {
                        info.push(tr(&format!("en la página {}", self.page_label(p))).into_owned());
                    }
                    if !info.is_empty() {
                        ui.label(egui::RichText::new(info.join(" · ")).color(t.muted).size(lk.size * 0.85));
                    }
                    if !a.desc.trim().is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(a.desc.as_str()).color(t.fg)).wrap());
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("Abrir")).clicked() {
                            open = Some(i);
                        }
                        if ui.button(tr("Guardar…")).clicked() {
                            save = Some(i);
                        }
                        if a.page.is_some() && ui.button(tr("Ir")).clicked() {
                            go = a.page;
                        }
                        if self.editable && self.chrome && ui.button(tr("Quitar")).clicked() {
                            remove = Some(i);
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
        if let Some(i) = open {
            self.open_attachment(i);
            clicked = true;
        }
        if let Some(i) = save {
            self.ask = Some(PdfAsk::SaveAttachment(i));
            clicked = true;
        }
        if let Some(i) = remove {
            self.remove_attachment(i);
            clicked = true;
        }
        if let Some(p) = go {
            self.go = Some((p, None));
            clicked = true;
        }
        clicked
    }

    // ---- partir, juntar y las propiedades -------------------------------------------

    /// Parte el PDF en trozos (cada uno, las páginas de un `Vec`), en `dir`.
    pub fn split_ranges(&mut self, ranges: Vec<Vec<usize>>, dir: &Path) -> Result<usize, String> {
        self.bake()?;
        let d = crate::pdfops::load(&self.path, None)?;
        let stem = self.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "documento".into());
        let mut k = 0;
        for which in ranges.into_iter().filter(|r| !r.is_empty()) {
            k += 1;
            let mut out = crate::pdfops::extract(&d, &which)?;
            crate::pdfops::write(&mut out, &dir.join(format!("{stem}-{k}.pdf")))?;
        }
        Ok(k)
    }

    /// Lo de ahora (con lo puesto sin guardar), para juntarlo con otros: su ruta y su nombre.
    pub fn current_for_combine(&mut self) -> Result<(PathBuf, String), String> {
        self.bake()?;
        let stem = self.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "documento".into());
        Ok((self.path.clone(), stem))
    }

    /// Lo necesario para leer las propiedades en otro hilo: lo de ahora, el
    /// fichero, su cifrado y la contraseña con que se abrió.
    pub fn props_input(&self) -> (PathBuf, PathBuf, Option<lopdf::EncryptionState>, Option<String>) {
        (self.path.clone(), self.file.clone(), self.enc.clone(), self.password.clone())
    }

    /// Cambia el título, el autor, el asunto y las palabras clave.
    pub fn set_info(&mut self, info: crate::pdfmeta::Info) {
        self.queue_op("Cambiando las propiedades…", move |_, d, _| crate::pdfmeta::set_info(d, &info).map(|_| tr("Propiedades cambiadas").into_owned()));
    }

    // ---- nítido con mucho zoom -------------------------------------------------------

    /// Con más aumento del que cabe en una imagen de la página entera, se
    /// dibuja aparte, con todo detalle, el trozo que se ve (cuando se queda quieto).
    pub(super) fn tile(&mut self, page: usize, r: Rect, view: Rect, full_w: u32, settled: bool, ctx: &egui::Context) -> Option<(egui::TextureId, Rect)> {
        let vis = r.intersect(view);
        if vis.width() < 1.0 || vis.height() < 1.0 {
            return None;
        }
        let uv_of = |q: Rect| Rect::from_min_max(pos2((q.left() - r.left()) / r.width(), (q.top() - r.top()) / r.height()), pos2((q.right() - r.left()) / r.width(), (q.bottom() - r.top()) / r.height()));
        let need = uv_of(vis);
        let have = self.tiles.get(&page).map(|(uv, w, tex)| (*uv, *w, tex.id()));
        let good = have.is_some_and(|(uv, w, _)| w == full_w && uv.contains_rect(need));
        if !good && settled && !self.tile_pending.contains(&page) {
            // Un poco más de lo que se ve, para poder moverse sin volver a pedirlo.
            let m = vec2(need.width() * 0.15, need.height() * 0.15);
            let want = Rect::from_min_max((need.min - m).max(pos2(0.0, 0.0)), (need.max + m).min(pos2(1.0, 1.0)));
            self.tile_pending.insert(page);
            let (tx, path, c, rot) = (self.tile_tx.clone(), self.path.clone(), ctx.clone(), self.view_rot);
            std::thread::spawn(move || {
                let res = std::panic::catch_unwind(|| crate::pdf::render_view(&path, page, full_w, rot, Some([want.left(), want.top(), want.right(), want.bottom()]))).unwrap_or_else(|_| Err("no se pudo dibujar".into()));
                let _ = tx.send((page, full_w, want, res));
                c.request_repaint();
            });
        }
        // Lo que haya (aunque sea de otro tamaño: está en su sitio).
        let (uv, _, id) = have?;
        let sr = Rect::from_min_max(pos2(r.left() + uv.left() * r.width(), r.top() + uv.top() * r.height()), pos2(r.left() + uv.right() * r.width(), r.top() + uv.bottom() * r.height()));
        Some((id, sr))
    }

    pub(super) fn tick_tiles(&mut self, ctx: &egui::Context) {
        while let Ok((page, w, uv, res)) = self.tile_rx.try_recv() {
            self.tile_pending.remove(&page);
            if let Ok(img) = res {
                let tex = ctx.load_texture(format!("{}#z{page}", self.path.display()), img, TextureOptions::LINEAR);
                self.tiles.insert(page, (uv, w, tex));
            }
        }
    }
}

/// Un tamaño de fichero para leerlo (12 KB, 3,4 MB…).
pub fn human_size(n: u64) -> String {
    let f = n as f64;
    let s = if f < 1024.0 {
        format!("{n} B")
    } else if f < 1024.0 * 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", f / 1048576.0)
    } else {
        format!("{:.1} GB", f / 1073741824.0)
    };
    if crate::i18n::english() {
        s
    } else {
        s.replace('.', ",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recuperar_lo_no_guardado() {
        let dir = std::env::temp_dir().join(format!("cid-pdfrec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("form.pdf");
        std::fs::write(&src, crate::pdfdoc::tests::sample()).unwrap();
        let mut v = PdfView::open(&src);
        let inside = read_inside(&v.path).unwrap();
        v.srx = None;
        v.apply_inside(inside);
        v.set_value(0, "Rescatado".into());
        v.write_recovery();
        let _ = v.autosave.rx.take().unwrap().recv().unwrap();
        // Como si se hubiera cerrado de golpe: no se borra la copia.
        v.editable = false;
        drop(v);
        let mut w = PdfView::open(&src);
        assert!(w.autosave.offer.is_some());
        w.recover().unwrap();
        assert!(w.dirty());
        let inside = read_inside(&w.path).unwrap();
        w.srx = None;
        w.apply_inside(inside);
        assert_eq!(w.fields[0].value, "Rescatado");
        drop(w);
        // Al cerrarlo (sin guardar, tras preguntar) la copia se va.
        assert!(PdfView::open(&src).autosave.offer.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numeracion_girar_capas_adjuntos_y_respuestas() {
        let dir = std::env::temp_dir().join(format!("cid-pdfmore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.pdf");
        // Con numeración propia, una capa y un adjunto.
        #[allow(deprecated)]
        let mut d = lopdf::Document::load_mem(&crate::pdfdoc::tests::sample()).unwrap();
        let tree = lopdf::dictionary! { "Nums" => vec![0.into(), lopdf::Object::Dictionary(lopdf::dictionary! { "S" => "r" })] };
        d.catalog_mut().unwrap().set("PageLabels", lopdf::Object::Dictionary(tree));
        let l1 = d.add_object(lopdf::dictionary! { "Type" => "OCG", "Name" => lopdf::text_string("Borrador") });
        d.catalog_mut().unwrap().set("OCProperties", lopdf::dictionary! { "OCGs" => vec![l1.into()], "D" => lopdf::dictionary! {} });
        crate::pdfmeta::add_attachment(&mut d, "hola.txt", b"hola").unwrap();
        crate::pdfops::write(&mut d, &src).unwrap();
        let mut v = PdfView::open(&src);
        let load = |v: &mut PdfView| {
            let inside = read_inside_with(&v.path, v.view_rot, &v.layers_off).unwrap();
            v.srx = None;
            v.apply_inside(inside);
        };
        load(&mut v);
        assert_eq!(v.page_label(2), "ii");
        assert_eq!(v.page_from_label("II"), Some(2));
        assert_eq!(v.page_from_label("1"), Some(1));
        assert_eq!(v.of_text(), "(1 de 2)");
        assert_eq!(v.layers.len(), 1);
        assert_eq!(v.attachments.len(), 1);
        assert_eq!(v.attachment_data(0).unwrap().1, b"hola");
        // Apagar la capa: se dibuja con ella apagada (el fichero no cambia).
        v.toggle_layer(l1);
        let _ = v.layer_rx.as_ref().unwrap().recv().unwrap();
        assert!(!v.dirty());
        // Girar la vista: la página se ve apaisada; el PDF no cambia.
        let (w0, h0) = v.page_size(1);
        v.turn_view(1);
        load(&mut v);
        let (w1, h1) = v.page_size(1);
        assert!((w0 - h1).abs() < 0.5 && (h0 - w1).abs() < 0.5);
        assert!(!v.dirty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
