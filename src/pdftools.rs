//! Las herramientas de PDF de la ventana: el menú «Herramientas», los
//! diálogos (marcas de agua y numeración, proteger, firmar con
//! certificado, el informe de accesibilidad) y lo que se hace en otro hilo
//! (firmar, comparar, comprobar).
//!
//! Lo que cambia el PDF lo hace el lector (`pdfview` / `pdfedit`); aquí se
//! pide y se enseña.

use crate::app::{Action, App};
use crate::dialogs::{dialog_frame, Dialog, FileMode, MenuItem, Menu, PromptKind};
use crate::i18n::tr;
use crate::pdfops::{Marks, Protect, Tool};
use crate::pdfview::{Mode, Need, PdfAsk, PdfView, SideTab};
use crate::widgets::{outline_button, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Pos2, Rect, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// Qué ficheros se eligen para el PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfPick {
    /// Los PDF cuyas páginas se meten.
    Insert,
    /// Una imagen que poner en la página.
    Image,
    /// Los datos del formulario (FDF o XFDF).
    Data,
    /// El otro PDF con el que comparar.
    Compare,
    /// El certificado (.p12 / .pfx).
    Cert,
}

/// Dónde se guarda algo del PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfSave {
    /// Las páginas elegidas, en otro PDF.
    Extract,
    /// Los datos del formulario.
    Data,
}

#[derive(Clone, Debug)]
pub enum PdfCmd {
    /// Ver u ocultar la barra de anotar.
    Tools,
    /// Lo que hace el ratón en las páginas.
    Mode(Mode),
    /// Con lo elegido: resaltar, subrayar o tachar; un comentario; tacharlo de verdad.
    Mark(Tool),
    Note,
    RedactSel,
    Speak,
    StopSpeak,
    /// Un panel de la barra lateral.
    Side(SideTab),
    Rotate(i64),
    DeletePages,
    BlankPage,
    Split,
    Ocr(bool),
    Marks,
    Protect,
    Unprotect,
    SignCert,
    Accessibility,
    ExportData,
    Author,
    Scale,
    Pick(PdfPick),
    Extract,
}

/// Los diálogos de PDF.
pub enum PdfDlg {
    Marks(Box<Marks>, [String; 4]),
    Protect { user: String, user2: String, owner: String, print: bool, copy: bool, edit: bool, annotate: bool, error: Option<String> },
    Sign(Box<SignForm>),
    Report(Vec<crate::pdfops::Check>),
}

/// El formulario de firmar con certificado.
#[derive(Clone, Debug, Default)]
pub struct SignForm {
    pub card: bool,
    pub cert: String,
    pub secret: String,
    pub reason: String,
    pub location: String,
    pub visible: bool,
    pub image: bool,
    pub error: Option<String>,
}

/// Lo que acaba en otro hilo.
pub enum Done {
    Signed(PathBuf, String),
    Compare(String, String, String, String),
    Report(Vec<crate::pdfops::Check>),
    Fail(String),
}

#[derive(Default)]
pub struct PdfTools {
    jobs: Vec<Receiver<Done>>,
    /// Firmar en cuanto se diga dónde (con el recuadro).
    sign: Option<SignForm>,
    /// El último certificado (para no tener que buscarlo cada vez).
    cert: Option<String>,
    /// Las páginas que guardar en otro PDF.
    extract: Vec<usize>,
}

fn pdf_mut(app: &mut App) -> Option<&mut PdfView> {
    app.doc_mut().filter(|d| !d.office).and_then(|d| d.pdf.as_deref_mut()).filter(|p| p.editable)
}

impl App {
    /// El menú «Herramientas» de un PDF.
    pub fn pdf_tools_menu(&mut self, at: Pos2) {
        let Some(pdf) = self.doc().and_then(|d| d.pdf.as_ref()) else { return };
        let (bar, enc, form, speaking) = (pdf.tools_bar, pdf.encrypted, pdf.has_form(), pdf.speaking());
        let c = |cmd| Action::Pdf(cmd);
        let mut items = vec![
            MenuItem::new(if bar { "Ocultar la barra de anotar" } else { "Anotar (resaltar, notas, dibujos)" }, "", c(PdfCmd::Tools)),
            MenuItem::new("Comentarios", "", c(PdfCmd::Side(SideTab::Comments))),
            MenuItem::new("Tu nombre en los comentarios…", "", c(PdfCmd::Author)),
            MenuItem::sub(
                "Páginas",
                vec![
                    MenuItem::new("Girar a la derecha", "", c(PdfCmd::Rotate(90))),
                    MenuItem::new("Girar a la izquierda", "", c(PdfCmd::Rotate(-90))),
                    MenuItem::new("Borrar la página", "", c(PdfCmd::DeletePages)),
                    MenuItem::new("Insertar una página en blanco", "", c(PdfCmd::BlankPage)),
                    MenuItem::new("Insertar las páginas de otro PDF…", "", c(PdfCmd::Pick(PdfPick::Insert))).sep(),
                    MenuItem::new("Guardar páginas en otro PDF…", "", c(PdfCmd::Extract)),
                    MenuItem::new("Partir en un PDF por página", "", c(PdfCmd::Split)),
                    MenuItem::new("Ordenar las páginas (miniaturas)", "", c(PdfCmd::Side(SideTab::Pages))).sep(),
                ],
            )
            .sep(),
            MenuItem::sub(
                "Editar",
                vec![
                    MenuItem::new("Editar texto", "", c(PdfCmd::Mode(Mode::EditText))),
                    MenuItem::new("Insertar una imagen…", "", c(PdfCmd::Pick(PdfPick::Image))),
                    MenuItem::new("Marca de agua, encabezado y números de página…", "", c(PdfCmd::Marks)),
                    MenuItem::new("Tachar de verdad (borra lo de debajo)", "", c(PdfCmd::Mode(Mode::Redact))).sep(),
                ],
            ),
            MenuItem::sub(
                "Reconocer texto (OCR)",
                vec![MenuItem::new("En las páginas escaneadas", "", c(PdfCmd::Ocr(false))), MenuItem::new("En todas las páginas", "", c(PdfCmd::Ocr(true)))],
            ),
            MenuItem::new("Firmar con certificado…", "", c(PdfCmd::SignCert)).sep(),
            MenuItem::new("Ver las firmas", "", c(PdfCmd::Side(SideTab::Signatures))),
            MenuItem::new(if enc { "Cambiar la protección…" } else { "Proteger con contraseña…" }, "", c(PdfCmd::Protect)),
        ];
        if enc {
            items.push(MenuItem::new("Quitar la protección", "", c(PdfCmd::Unprotect)));
        }
        items.push(MenuItem::sub("Formulario", vec![MenuItem::new("Exportar los datos (XFDF o FDF)…", "", c(PdfCmd::ExportData)), MenuItem::new("Importar datos (XFDF o FDF)…", "", c(PdfCmd::Pick(PdfPick::Data)))]).enabled(form).sep());
        items.push(MenuItem::new("Comparar con otro PDF…", "", c(PdfCmd::Pick(PdfPick::Compare))));
        items.push(MenuItem::new("Comprobar la accesibilidad", "", c(PdfCmd::Accessibility)));
        items.push(MenuItem::new("Medir", "", c(PdfCmd::Mode(Mode::Measure))));
        items.push(if speaking { MenuItem::new("Dejar de leer", "", c(PdfCmd::StopSpeak)) } else { MenuItem::new("Leer en voz alta", "", c(PdfCmd::Speak)) });
        self.menu = Some(Menu::new(at, items));
    }

    pub fn pdf_cmd(&mut self, cmd: PdfCmd) {
        let ctx = self.ctx.clone();
        let Some(pdf) = pdf_mut(self) else { return };
        let mut err: Option<String> = None;
        let mut ok: Option<String> = None;
        match cmd {
            PdfCmd::Tools => {
                pdf.tools_bar = !pdf.tools_bar;
                if !pdf.tools_bar && matches!(pdf.mode, Mode::Annot(_)) {
                    pdf.mode = Mode::Select;
                }
            }
            PdfCmd::Mode(m) => {
                pdf.mode = if pdf.mode == m { Mode::Select } else { m };
                if matches!(m, Mode::Annot(_) | Mode::Redact | Mode::EditText | Mode::Measure) {
                    pdf.tools_bar = true;
                }
            }
            PdfCmd::Mark(t) => pdf.mark_selection(t),
            PdfCmd::Note => pdf.note_on_selection(),
            PdfCmd::RedactSel => pdf.redact_selection(),
            PdfCmd::Speak => {
                let text = pdf.speech_text();
                if let Err(e) = pdf.speak(text) {
                    err = Some(e);
                }
            }
            PdfCmd::StopSpeak => pdf.stop_speaking(),
            PdfCmd::Side(tab) => {
                pdf.side = tab;
                self.settings.sidebar = true;
                self.side = crate::app::SideTab::Pdf;
            }
            PdfCmd::Rotate(by) => pdf.rotate_pages(by),
            PdfCmd::DeletePages => pdf.delete_pages(),
            PdfCmd::BlankPage => pdf.insert_blank(),
            PdfCmd::Split => {
                let dir = pdf.file.with_extension("");
                let dir = PathBuf::from(format!("{}-páginas", dir.display()));
                match std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| pdf.split_every(1, &dir)) {
                    Ok(n) => {
                        ok = Some(format!("{} {n} PDF: {}", tr("Hechos"), crate::chrome::short_path(&dir.to_string_lossy())));
                        self.explorer.refresh();
                    }
                    Err(e) => err = Some(e),
                }
            }
            PdfCmd::Ocr(all) => {
                if let Err(e) = pdf.ocr(all) {
                    err = Some(e);
                }
            }
            PdfCmd::Marks => {
                let mut m = Marks::default();
                m.last = pdf.pages;
                self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Marks(Box::new(m), ["1".into(), pdf.pages.to_string(), "1".into(), "60".into()]))));
            }
            PdfCmd::Protect => {
                self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Protect { user: String::new(), user2: String::new(), owner: String::new(), print: true, copy: true, edit: false, annotate: true, error: None })));
            }
            PdfCmd::Unprotect => {
                pdf.protect = Some(None);
                ok = Some(tr("Se quitará la protección al guardar (Ctrl+S)").into_owned());
            }
            PdfCmd::SignCert => self.open_sign(None),
            PdfCmd::Accessibility => {
                let path = pdf.path.clone();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let r = std::panic::catch_unwind(|| crate::pdfops::accessibility(&path)).unwrap_or_else(|_| Err("no se pudo leer".into()));
                    let _ = tx.send(match r {
                        Ok(c) => Done::Report(c),
                        Err(e) => Done::Fail(e),
                    });
                    ctx.request_repaint();
                });
                self.pdft.jobs.push(rx);
            }
            PdfCmd::ExportData => {
                let stem = pdf.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let dir = pdf.file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
                self.dialog = Some(Dialog::file(FileMode::PdfSave(PdfSave::Data), dir, format!("{stem}.xfdf")));
            }
            PdfCmd::Author => {
                let name = self.settings.pdf_author.clone();
                self.dialog = Some(Dialog::prompt("Tu nombre en los comentarios", name, PromptKind::PdfAuthor));
            }
            PdfCmd::Scale => {
                let s = pdf.scale;
                self.dialog = Some(Dialog::prompt("La escala del plano (1:N)", format!("{s}"), PromptKind::PdfScale));
            }
            PdfCmd::Pick(what) => {
                let here = pdf.file.parent().map(Path::to_path_buf);
                let dir = match what {
                    PdfPick::Cert => self.pdft.cert.as_ref().and_then(|c| Path::new(c).parent().map(Path::to_path_buf)),
                    _ => None,
                }
                .or(here)
                .unwrap_or_else(|| self.root.clone());
                self.dialog = Some(Dialog::file(FileMode::PdfPick(what), dir, String::new()));
            }
            PdfCmd::Extract => {
                let pages = pdf.chosen_pages();
                self.pdf_extract(pages);
            }
        }
        if let Some(e) = err {
            self.say(e, true);
        } else if let Some(m) = ok {
            self.say(m, false);
        }
    }

    /// Dónde guardar las páginas `pages` (en otro PDF).
    pub fn pdf_extract(&mut self, pages: Vec<usize>) {
        let Some(pdf) = pdf_mut(self) else { return };
        let stem = pdf.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = pdf.file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
        let name = match (pages.first(), pages.last()) {
            (Some(a), Some(b)) if a == b => format!("{stem}-p{a}.pdf"),
            (Some(a), Some(b)) => format!("{stem}-p{a}-{b}.pdf"),
            _ => format!("{stem}-páginas.pdf"),
        };
        self.pdft.extract = pages;
        self.dialog = Some(Dialog::file(FileMode::PdfSave(PdfSave::Extract), dir, name));
    }

    /// Los ficheros elegidos para el PDF.
    pub fn pdf_picked(&mut self, what: PdfPick, files: Vec<PathBuf>) {
        let ctx = self.ctx.clone();
        let Some(first) = files.first().cloned() else { return };
        let Some(pdf) = pdf_mut(self) else { return };
        match what {
            PdfPick::Insert => pdf.insert_pdfs(files, false),
            PdfPick::Image => {
                if let Err(e) = pdf.add_image(&first, &ctx) {
                    self.say(e, true);
                } else {
                    self.say(tr("Mueve la imagen o agrándala desde su esquina; se pone al guardar"), false);
                }
            }
            PdfPick::Data => {
                let res = std::fs::read(&first).map_err(|e| e.to_string()).and_then(|b| crate::pdfops::read_form_data(&b));
                match res {
                    Ok(values) => {
                        let n = pdf.import_values(&values);
                        self.say(tr(&format!("{n} campos rellenados")), false);
                    }
                    Err(e) => self.say(e, true),
                }
            }
            PdfPick::Compare => {
                let me = pdf.path.clone();
                let me_name = pdf.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let other_name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let read = |p: &Path| std::panic::catch_unwind(|| crate::pdf::plain_text(p)).unwrap_or_else(|_| Err("no se pudo leer".into()));
                    let r = read(&me).and_then(|a| read(&first).map(|b| (a, b)));
                    let _ = tx.send(match r {
                        Ok((a, b)) => Done::Compare(me_name, a, other_name, b),
                        Err(e) => Done::Fail(e),
                    });
                    ctx.request_repaint();
                });
                self.pdft.jobs.push(rx);
            }
            PdfPick::Cert => {
                let p = first.to_string_lossy().into_owned();
                self.pdft.cert = Some(p.clone());
                if let Some(Dialog::Pdf(d)) = self.dialog.as_mut() {
                    if let PdfDlg::Sign(f) = d.as_mut() {
                        f.cert = p;
                        return;
                    }
                }
                let mut f = self.pdft.sign.take().unwrap_or_default();
                f.cert = p;
                self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Sign(Box::new(f)))));
            }
        }
    }

    /// Guardar algo del PDF en `to`.
    pub fn pdf_save_to(&mut self, what: PdfSave, to: PathBuf) {
        let pages = std::mem::take(&mut self.pdft.extract);
        let Some(pdf) = pdf_mut(self) else { return };
        let res = match what {
            PdfSave::Extract => pdf.extract_to(pages, to.clone()),
            PdfSave::Data => {
                let values = pdf.form_values();
                let name = pdf.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let fdf = to.extension().is_some_and(|e| e.eq_ignore_ascii_case("fdf"));
                let bytes = if fdf { crate::pdfops::to_fdf(&values, &name) } else { crate::pdfops::to_xfdf(&values, &name).into_bytes() };
                crate::fsutil::write_atomic(&to, &bytes).map_err(|e| e.to_string())
            }
        };
        match res {
            Ok(()) => {
                self.say(format!("{} {}", tr("Guardado en"), crate::chrome::short_path(&to.to_string_lossy())), false);
                self.explorer.refresh();
            }
            Err(e) => self.say(e, true),
        }
    }

    /// El diálogo de firmar con certificado (con el sitio, si ya se ha dicho).
    fn open_sign(&mut self, at: Option<(usize, [f64; 4])>) {
        if let (Some(at), Some(f)) = (at, self.pdft.sign.take()) {
            self.sign_now(f, Some(at));
            return;
        }
        let card = crate::pdfsign::card_module().is_some() && self.pdft.cert.is_none();
        let f = SignForm { card, cert: self.pdft.cert.clone().unwrap_or_default(), visible: true, image: self.settings.pdf_signature.is_some(), ..Default::default() };
        self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Sign(Box::new(f)))));
    }

    /// Firma (en otro hilo): deja «nombre-firmado.pdf» y lo abre.
    fn sign_now(&mut self, f: SignForm, at: Option<(usize, [f64; 4])>) {
        let ctx = self.ctx.clone();
        let image = if f.image { self.settings.pdf_signature.clone().map(PathBuf::from).filter(|p| p.is_file()) } else { None };
        // Lo de ahora (con lo rellenado), guardado antes.
        let i = self.active;
        if self.docs.get(i).and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.dirty()) && !self.save_doc_pub(i) {
            return;
        }
        let Some(pdf) = pdf_mut(self) else { return };
        let input = pdf.path.clone();
        let stem = pdf.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = pdf.file.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut out = dir.join(format!("{stem}-firmado.pdf"));
        let mut k = 2;
        while out.exists() {
            out = dir.join(format!("{stem}-firmado-{k}.pdf"));
            k += 1;
        }
        let cert = if f.card {
            match crate::pdfsign::card_module() {
                Some(m) => crate::pdfsign::Cert::Card(m, f.secret.clone()),
                None => {
                    self.say(tr("No se encuentra OpenSC (para el DNIe y otras tarjetas: sudo pacman -S opensc ccid pcsclite)"), true);
                    return;
                }
            }
        } else {
            crate::pdfsign::Cert::File(PathBuf::from(&f.cert), f.secret.clone())
        };
        let opts = crate::pdfsign::SignOpts { reason: f.reason.clone(), location: f.location.clone(), visible: at, image, ..Default::default() };
        let (tx, rx) = channel();
        let o = out.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| crate::pdfsign::sign_pdf(&input, &o, &cert, &opts)).unwrap_or_else(|_| Err("no se pudo firmar".into()));
            let _ = tx.send(match r {
                Ok(who) => Done::Signed(o, who),
                Err(e) => Done::Fail(e),
            });
            ctx.request_repaint();
        });
        self.pdft.jobs.push(rx);
        self.say(tr("Firmando…"), false);
    }

    /// Lo que pide el lector (firmar en un sitio…) y lo que ha acabado en otro hilo.
    pub fn pdf_tick(&mut self) {
        // El lector: lo que dice y lo que pide.
        let (mut notice, mut need, mut ask) = (None, None, None);
        if let Some(pdf) = self.docs.get_mut(self.active).and_then(|d| d.pdf.as_mut()) {
            notice = pdf.notice.take();
            need = pdf.need.take();
            ask = pdf.ask.take_if(|a| *a != PdfAsk::PickSignature);
        }
        if let Some((m, bad)) = notice {
            self.say(m, bad);
        }
        match need {
            Some(Need::SignAt(page, r)) => self.open_sign(Some((page, r))),
            Some(Need::SignCert) => self.open_sign(None),
            None => {}
        }
        match ask {
            Some(PdfAsk::InsertPdf) => self.pdf_cmd(PdfCmd::Pick(PdfPick::Insert)),
            Some(PdfAsk::Extract(pages)) => self.pdf_extract(pages),
            Some(PdfAsk::Scale) => self.pdf_cmd(PdfCmd::Scale),
            _ => {}
        }
        let mut done = Vec::new();
        self.pdft.jobs.retain(|rx| match rx.try_recv() {
            Ok(d) => {
                done.push(d);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for d in done {
            match d {
                Done::Signed(p, who) => {
                    self.say(format!("{} {who}: {}", tr("Firmado por"), crate::chrome::short_path(&p.to_string_lossy())), false);
                    self.explorer.refresh();
                    self.actions.push(Action::OpenPath(p));
                }
                Done::Compare(a_name, a, b_name, b) => self.open_diff(&b_name, &b, &a_name, &a),
                Done::Report(checks) => self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Report(checks)))),
                Done::Fail(e) => self.say(e, true),
            }
        }
    }

    /// Los diálogos de PDF; devuelve si hay que cerrarlo.
    pub fn pdf_dlg_ui(&mut self, ui: &mut Ui, full: Rect, d: &mut PdfDlg, lk: &Look, id: Id, enter: bool, bh: f32) -> bool {
        let t = lk.t.clone();
        let (title, size) = match d {
            PdfDlg::Marks(..) => ("Marca de agua, encabezado y números de página", vec2(640.0, 560.0)),
            PdfDlg::Protect { .. } => ("Proteger el PDF", vec2(520.0, 470.0)),
            PdfDlg::Sign(_) => ("Firmar con certificado", vec2(580.0, 520.0)),
            PdfDlg::Report(_) => ("Accesibilidad del PDF", vec2(660.0, 560.0)),
        };
        let rect = dialog_frame(ui, full, size, lk, id, title);
        let body = Rect::from_min_max(rect.min + vec2(24.0, 60.0), pos2(rect.right() - 24.0, rect.bottom() - bh - 30.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(body);
        child.spacing_mut().item_spacing = vec2(8.0, 8.0);
        // Las cajas de escribir, que se vean sobre el fondo del diálogo.
        {
            let v = child.visuals_mut();
            v.extreme_bg_color = t.bg;
            v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, t.border);
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.muted);
        }
        let by = rect.bottom() - 20.0 - bh;
        let ok_r = Rect::from_min_size(pos2(rect.right() - 24.0 - 140.0, by), vec2(140.0, bh));
        let cancel_r = Rect::from_min_size(pos2(ok_r.left() - 120.0, by), vec2(110.0, bh));
        let muted = |s: &str| egui::RichText::new(tr(s)).color(t.muted);
        let label = |s: &str| egui::RichText::new(tr(s));
        match d {
            PdfDlg::Marks(m, nums) => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                    ui.label(egui::RichText::new(tr("Marca de agua")).strong());
                    ui.add(egui::TextEdit::singleline(&mut m.watermark).hint_text(tr("Por ejemplo: BORRADOR o CONFIDENCIAL")).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut m.wm_diagonal, tr("En diagonal"));
                        ui.label(label("Tamaño"));
                        ui.add(egui::TextEdit::singleline(&mut nums[3]).desired_width(40.0));
                        ui.label(label("Opacidad"));
                        let mut o = (m.wm_opacity * 100.0) as f32;
                        if ui.add(egui::Slider::new(&mut o, 5.0..=100.0).suffix(" %")).changed() {
                            m.wm_opacity = o as f64 / 100.0;
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(tr("Encabezado (izquierda, centro, derecha)")).strong());
                    ui.columns(3, |c| {
                        for (k, col) in c.iter_mut().enumerate() {
                            col.add(egui::TextEdit::singleline(&mut m.header[k]).desired_width(f32::INFINITY));
                        }
                    });
                    ui.label(egui::RichText::new(tr("Pie de página (izquierda, centro, derecha)")).strong());
                    ui.columns(3, |c| {
                        for (k, col) in c.iter_mut().enumerate() {
                            col.add(egui::TextEdit::singleline(&mut m.footer[k]).desired_width(f32::INFINITY));
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button(tr("Números de página")).clicked() {
                            m.footer[1] = tr("Página {n} de {total}").into_owned();
                        }
                        if ui.button(tr("Número Bates")).clicked() {
                            m.footer[2] = "{bates}".into();
                            if m.bates.is_empty() {
                                m.bates = "DOC".into();
                            }
                        }
                    });
                    ui.label(muted("Se pueden usar {n} (la página), {total}, {fecha} y {bates} (el prefijo y seis cifras)."));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(label("Páginas de"));
                        ui.add(egui::TextEdit::singleline(&mut nums[0]).desired_width(40.0));
                        ui.label(label("a"));
                        ui.add(egui::TextEdit::singleline(&mut nums[1]).desired_width(40.0));
                        ui.label(label("empezando a contar en"));
                        ui.add(egui::TextEdit::singleline(&mut nums[2]).desired_width(50.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label(label("Prefijo Bates"));
                        ui.add(egui::TextEdit::singleline(&mut m.bates).desired_width(120.0));
                    });
                });
                if outline_button(ui, cancel_r, id.with("cancel"), "Cancelar", lk, false).clicked() {
                    return true;
                }
                if outline_button(ui, ok_r, id.with("ok"), "Poner", lk, true).clicked() {
                    let n = |s: &str, d: usize| s.trim().parse::<usize>().unwrap_or(d);
                    let mut m = (**m).clone();
                    m.first = n(&nums[0], 1).max(1);
                    m.last = n(&nums[1], usize::MAX);
                    m.start = n(&nums[2], 1);
                    m.wm_size = nums[3].trim().parse::<f64>().unwrap_or(60.0).clamp(6.0, 300.0);
                    if let Some(pdf) = pdf_mut(self) {
                        pdf.add_marks(m);
                    }
                    return true;
                }
            }
            PdfDlg::Protect { user, user2, owner, print, copy, edit, annotate, error } => {
                child.label(label("Contraseña para abrirlo (vacía: se abre sin ella, pero con los permisos de abajo)"));
                child.add(egui::TextEdit::singleline(user).password(true).desired_width(f32::INFINITY));
                child.label(label("Repítela"));
                child.add(egui::TextEdit::singleline(user2).password(true).desired_width(f32::INFINITY));
                child.label(label("Contraseña para cambiar los permisos (vacía: una al azar)"));
                child.add(egui::TextEdit::singleline(owner).password(true).desired_width(f32::INFINITY));
                child.add_space(6.0);
                child.label(egui::RichText::new(tr("Se permite")).strong());
                child.checkbox(print, tr("Imprimir"));
                child.checkbox(copy, tr("Copiar el texto y las imágenes"));
                child.checkbox(edit, tr("Cambiar el documento"));
                child.checkbox(annotate, tr("Comentar y rellenar formularios"));
                child.label(muted("Se cifra con AES de 256 bits al guardar (Ctrl+S)."));
                if let Some(e) = error {
                    child.label(egui::RichText::new(e.as_str()).color(t.red));
                }
                if outline_button(ui, cancel_r, id.with("cancel"), "Cancelar", lk, false).clicked() {
                    return true;
                }
                if outline_button(ui, ok_r, id.with("ok"), "Proteger", lk, true).clicked() {
                    if user != user2 {
                        *error = Some(tr("Las dos contraseñas no son iguales").into_owned());
                        return false;
                    }
                    let p = Protect { user: user.clone(), owner: owner.clone(), print: *print, copy: *copy, edit: *edit, annotate: *annotate };
                    if let Some(pdf) = pdf_mut(self) {
                        pdf.protect = Some(Some(p));
                    }
                    self.say(tr("Se protegerá al guardar (Ctrl+S)"), false);
                    return true;
                }
            }
            PdfDlg::Sign(f) => {
                let has_card = crate::pdfsign::card_module().is_some();
                child.horizontal(|ui| {
                    ui.radio_value(&mut f.card, false, tr("Un certificado en un fichero (.p12, .pfx)"));
                    ui.radio_value(&mut f.card, true, tr("Una tarjeta (DNIe…)"));
                });
                let mut pick = false;
                if f.card {
                    if !has_card {
                        child.label(egui::RichText::new(tr("Hace falta OpenSC y un lector de tarjetas (en Arch: sudo pacman -S opensc ccid pcsclite, y activar pcscd)")).color(t.warn));
                    }
                    child.label(label("PIN"));
                    child.add(egui::TextEdit::singleline(&mut f.secret).password(true).desired_width(f32::INFINITY));
                } else {
                    child.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.cert).hint_text(tr("El fichero del certificado")).desired_width(ui.available_width() - 110.0));
                        pick = ui.button(tr("Elegir…")).clicked();
                    });
                    child.label(label("Contraseña del certificado"));
                    child.add(egui::TextEdit::singleline(&mut f.secret).password(true).desired_width(f32::INFINITY));
                }
                child.label(label("Motivo"));
                child.add(egui::TextEdit::singleline(&mut f.reason).hint_text(tr("Por ejemplo: Conforme")).desired_width(f32::INFINITY));
                child.label(label("Lugar"));
                child.add(egui::TextEdit::singleline(&mut f.location).desired_width(f32::INFINITY));
                child.checkbox(&mut f.visible, tr("Que se vea en la página (luego eliges dónde)"));
                if f.visible && self.settings.pdf_signature.is_some() {
                    child.checkbox(&mut f.image, tr("Con la imagen de mi firma"));
                }
                child.label(muted("Se guarda como otro PDF («-firmado»); el de ahora no cambia."));
                if let Some(e) = &f.error {
                    child.label(egui::RichText::new(e.as_str()).color(t.red));
                }
                if pick {
                    self.pdft.sign = Some((**f).clone());
                    self.pdf_cmd(PdfCmd::Pick(PdfPick::Cert));
                    return false;
                }
                if outline_button(ui, cancel_r, id.with("cancel"), "Cancelar", lk, false).clicked() {
                    return true;
                }
                if outline_button(ui, ok_r, id.with("ok"), "Firmar", lk, true).clicked() {
                    // Antes de seguir, que el certificado se pueda abrir.
                    let cert = if f.card { crate::pdfsign::card_module().map(|m| crate::pdfsign::Cert::Card(m, f.secret.clone())) } else { Some(crate::pdfsign::Cert::File(PathBuf::from(&f.cert), f.secret.clone())) };
                    let Some(cert) = cert else {
                        f.error = Some(tr("No se encuentra OpenSC").into_owned());
                        return false;
                    };
                    if let Err(e) = crate::pdfsign::who(&cert) {
                        f.error = Some(e);
                        return false;
                    }
                    if !f.card {
                        self.pdft.cert = Some(f.cert.clone());
                    }
                    if f.visible {
                        self.pdft.sign = Some((**f).clone());
                        if let Some(pdf) = pdf_mut(self) {
                            pdf.mode = Mode::PlaceSig;
                        }
                    } else {
                        let form = (**f).clone();
                        self.sign_now(form, None);
                    }
                    return true;
                }
            }
            PdfDlg::Report(checks) => {
                let bad = checks.iter().filter(|c| !c.ok).count();
                child.label(egui::RichText::new(if bad == 0 { tr("No se ha visto ningún problema.").into_owned() } else { tr(&format!("{bad} cosas que mejorar")).into_owned() }).strong());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                    for c in checks.iter() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(if c.ok { "✔" } else { "✖" }).color(if c.ok { t.green } else { t.red }).strong());
                            ui.label(egui::RichText::new(tr(&c.what)).strong());
                        });
                        if !c.detail.is_empty() {
                            ui.label(egui::RichText::new(tr(&c.detail)).color(t.muted));
                        }
                        ui.add_space(4.0);
                    }
                    ui.add_space(6.0);
                    ui.label(muted("Es una comprobación automática (como la de Acrobat): no sustituye a revisarlo con un lector de pantalla."));
                });
                if outline_button(ui, ok_r, id.with("ok"), "Cerrar", lk, true).clicked() || enter {
                    return true;
                }
            }
        }
        let _ = (Align2::CENTER_CENTER, ui_font(1.0));
        false
    }
}
