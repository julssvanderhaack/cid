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
    /// Los PDF que juntar con este.
    Combine,
    /// El fichero que adjuntar.
    Attach,
}

/// Dónde se guarda algo del PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfSave {
    /// Las páginas elegidas, en otro PDF.
    Extract,
    /// Los datos del formulario.
    Data,
    /// Este y otros PDF, juntos.
    Combine,
    /// Un adjunto.
    Attachment,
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
    OcrDlg,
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
    /// Partir el PDF (el diálogo).
    SplitDlg,
    /// Las propiedades del documento.
    Props,
    /// Girar lo que se ve (no el PDF).
    TurnView(i32),
    /// Leer a pantalla completa, sin nada más.
    ReadMode,
}

/// Los diálogos de PDF.
pub enum PdfDlg {
    Marks(Box<Marks>, [String; 4]),
    Protect { user: String, user2: String, owner: String, print: bool, copy: bool, edit: bool, annotate: bool, error: Option<String> },
    Sign(Box<SignForm>),
    Report(Vec<crate::pdfops::Check>),
    /// Partir: cada cuántas páginas o delante de cuáles.
    Split { before: bool, every: String, pages: String, error: Option<String> },
    Props(Box<PropsDlg>),
    Ocr(Box<OcrDlg>),
}

/// El diálogo de reconocer texto: qué páginas, qué limpiar antes y si revisarlo.
pub struct OcrDlg {
    /// 0: las escaneadas (sin texto); 1: todas; 2: las de `pages`.
    pub scope: u8,
    pub pages: String,
    pub prep: crate::ocrprep::Prep,
    pub review: bool,
    pub error: Option<String>,
}

/// El diálogo de propiedades: lo leído, lo que se está cambiando y la pestaña.
pub struct PropsDlg {
    pub p: crate::pdfmeta::Props,
    pub info: crate::pdfmeta::Info,
    pub tab: usize,
}

/// Los trozos en que partir `n` páginas: cada `every` o delante de las de `before`.
pub fn split_plan(n: usize, every: Option<usize>, before: &[usize]) -> Vec<Vec<usize>> {
    let mut cuts: Vec<usize> = match every {
        Some(e) => (1..=n).step_by(e.max(1)).collect(),
        None => std::iter::once(1).chain(before.iter().copied().filter(|p| *p > 1 && *p <= n)).collect(),
    };
    cuts.sort_unstable();
    cuts.dedup();
    cuts.iter().enumerate().map(|(i, &a)| (a..cuts.get(i + 1).copied().unwrap_or(n + 1)).collect()).collect()
}

/// Lee una lista de páginas («5, 9, 12-14»): los rangos cuentan cada página.
pub fn parse_pages(s: &str, n: usize) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    for part in s.split([',', ';', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
        let num = |x: &str| x.trim().parse::<usize>().ok().filter(|v| *v >= 1 && *v <= n);
        match part.split_once('-') {
            Some((a, b)) => match (num(a), num(b)) {
                (Some(a), Some(b)) if a <= b => out.extend(a..=b),
                _ => return Err(format!("{} «{part}»", tr("No se entiende"))),
            },
            None => out.push(num(part).ok_or_else(|| format!("{} «{part}»", tr("No existe la página")))?),
        }
    }
    Ok(out)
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
    Props(crate::pdfmeta::Props),
    Combined(PathBuf, usize),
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
    /// Los PDF que juntar con el de ahora (a la espera de dónde guardarlo).
    combine: Vec<PathBuf>,
    /// El adjunto que guardar.
    attachment: Option<usize>,
}

fn pdf_mut(app: &mut App) -> Option<&mut PdfView> {
    app.doc_mut().filter(|d| !d.office).and_then(|d| d.pdf.as_deref_mut()).filter(|p| p.editable)
}

impl App {
    /// El menú «Herramientas» de un PDF.
    pub fn pdf_tools_menu(&mut self, at: Pos2) {
        let Some(pdf) = self.doc().and_then(|d| d.pdf.as_ref()) else { return };
        let (bar, enc, form, speaking, layers) = (pdf.tools_bar, pdf.encrypted, pdf.has_form(), pdf.speaking(), pdf.has_layers());
        let c = |cmd| Action::Pdf(cmd);
        let mut items = vec![
            MenuItem::new(if bar { "Ocultar la barra de anotar" } else { "Anotar (resaltar, notas, dibujos)" }, "", c(PdfCmd::Tools)),
            MenuItem::new("Comentarios", "", c(PdfCmd::Side(SideTab::Comments))),
            MenuItem::sub(
                "Ver",
                vec![
                    MenuItem::new("Modo lectura", "", c(PdfCmd::ReadMode)),
                    MenuItem::new("Girar la vista a la derecha", "", c(PdfCmd::TurnView(1))),
                    MenuItem::new("Girar la vista a la izquierda", "", c(PdfCmd::TurnView(-1))),
                    MenuItem::new("Capas", "", c(PdfCmd::Side(SideTab::Layers))).enabled(layers),
                    MenuItem::new("Adjuntos", "", c(PdfCmd::Side(SideTab::Attachments))),
                ],
            ),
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
                    MenuItem::new("Partir el PDF…", "", c(PdfCmd::SplitDlg)),
                    MenuItem::new("Juntar con otros PDF…", "", c(PdfCmd::Pick(PdfPick::Combine))),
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
            MenuItem::new("Reconocer el texto (OCR)…", "", c(PdfCmd::OcrDlg)),
            MenuItem::new("Firmar con certificado…", "", c(PdfCmd::SignCert)).sep(),
            MenuItem::new("Ver las firmas", "", c(PdfCmd::Side(SideTab::Signatures))),
            MenuItem::new(if enc { "Cambiar la protección…" } else { "Proteger con contraseña…" }, "", c(PdfCmd::Protect)),
        ];
        if enc {
            items.push(MenuItem::new("Quitar la protección", "", c(PdfCmd::Unprotect)));
        }
        items.push(MenuItem::sub("Formulario", vec![MenuItem::new("Exportar los datos (XFDF o FDF)…", "", c(PdfCmd::ExportData)), MenuItem::new("Importar datos (XFDF o FDF)…", "", c(PdfCmd::Pick(PdfPick::Data)))]).enabled(form).sep());
        items.push(MenuItem::new("Adjuntar un fichero…", "", c(PdfCmd::Pick(PdfPick::Attach))));
        items.push(MenuItem::new("Propiedades del documento…", "", c(PdfCmd::Props)));
        items.push(MenuItem::new("Comparar con otro PDF…", "", c(PdfCmd::Pick(PdfPick::Compare))));
        items.push(MenuItem::new("Comprobar la accesibilidad", "", c(PdfCmd::Accessibility)));
        items.push(MenuItem::new("Medir", "", c(PdfCmd::Mode(Mode::Measure))));
        items.push(if speaking { MenuItem::new("Dejar de leer", "", c(PdfCmd::StopSpeak)) } else { MenuItem::new("Leer en voz alta", "", c(PdfCmd::Speak)) });
        self.menu = Some(Menu::new(at, items));
    }

    pub fn pdf_cmd(&mut self, cmd: PdfCmd) {
        // Girar la vista vale en cualquier PDF (también un Word hecho páginas).
        if let PdfCmd::TurnView(by) = cmd {
            if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_deref_mut()) {
                pdf.turn_view(by);
            }
            return;
        }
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
            PdfCmd::Mode(m) if pdf.view_rot != 0 && m != Mode::Select => {
                let _ = m;
                err = Some(tr("Para anotar o cambiar el PDF, pon antes la vista derecha (Girar la vista)").into_owned());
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
            PdfCmd::OcrDlg => {
                let prep = crate::ocrprep::Prep { rotate: true, deskew: true, denoise: true, binarize: false };
                self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Ocr(Box::new(OcrDlg { scope: 0, pages: String::new(), prep, review: true, error: None })))));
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
            PdfCmd::SplitDlg => {
                let every = if pdf.pages > 10 { "10" } else { "1" };
                self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Split { before: false, every: every.into(), pages: String::new(), error: None })));
            }
            PdfCmd::Props => {
                let (path, file, enc, pw) = pdf.props_input();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<crate::pdfmeta::Props, String> {
                        let doc = crate::pdfops::load(&path, None)?;
                        let orig = std::fs::read(&file).map_err(|e| e.to_string())?;
                        Ok(crate::pdfmeta::props(&doc, &orig, enc.as_ref(), pw.as_deref()))
                    }))
                    .unwrap_or_else(|_| Err("no se pudo leer".into()));
                    let _ = tx.send(match r {
                        Ok(p) => Done::Props(p),
                        Err(e) => Done::Fail(e),
                    });
                    ctx.request_repaint();
                });
                self.pdft.jobs.push(rx);
            }
            PdfCmd::TurnView(_) => {}
            PdfCmd::ReadMode => {
                self.actions.push(Action::PdfReadMode);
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
            PdfPick::Attach => pdf.attach_file(&first),
            PdfPick::Combine => {
                let stem = pdf.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let dir = pdf.file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
                self.pdft.combine = files;
                self.dialog = Some(Dialog::file(FileMode::PdfSave(PdfSave::Combine), dir, format!("{stem}-junto.pdf")));
            }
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
        let combine = std::mem::take(&mut self.pdft.combine);
        let attachment = self.pdft.attachment.take();
        let ctx = self.ctx.clone();
        let Some(pdf) = pdf_mut(self) else { return };
        let res = match what {
            PdfSave::Extract => pdf.extract_to(pages, to.clone()),
            PdfSave::Attachment => attachment.ok_or_else(|| "no hay adjunto".to_string()).and_then(|i| pdf.attachment_data(i)).and_then(|(_, b)| crate::fsutil::write_atomic(&to, &b).map_err(|e| e.to_string())),
            PdfSave::Combine => {
                // En otro hilo (pueden ser muchos y grandes); al acabar se abre.
                match pdf.current_for_combine() {
                    Ok((me, stem)) => {
                        let (tx, rx) = channel();
                        let out = to.clone();
                        std::thread::spawn(move || {
                            let r = std::panic::catch_unwind(|| -> Result<usize, String> {
                                let mut docs = vec![(stem, crate::pdfops::load(&me, None)?)];
                                for f in &combine {
                                    let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                                    docs.push((name, crate::pdfops::load(f, None).map_err(|e| format!("{}: {e}", f.display()))?));
                                }
                                let mut d = crate::pdfops::combine(docs)?;
                                let n = crate::pdfops::pages(&d).len();
                                crate::pdfops::write(&mut d, &out)?;
                                Ok(n)
                            })
                            .unwrap_or_else(|_| Err("no se pudieron juntar".into()));
                            let _ = tx.send(match r {
                                Ok(n) => Done::Combined(out, n),
                                Err(e) => Done::Fail(e),
                            });
                            ctx.request_repaint();
                        });
                        self.pdft.jobs.push(rx);
                        self.say(tr("Juntando los PDF…"), false);
                        return;
                    }
                    Err(e) => Err(e),
                }
            }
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
            Some(PdfAsk::Open(p)) => self.actions.push(Action::OpenPath(p)),
            Some(PdfAsk::Attach) => self.pdf_cmd(PdfCmd::Pick(PdfPick::Attach)),
            Some(PdfAsk::LeaveReadMode) => self.actions.push(Action::PdfReadMode),
            Some(PdfAsk::SaveAttachment(i)) => {
                if let Some(pdf) = pdf_mut(self) {
                    let name = pdf.attachment_name(i);
                    let dir = pdf.file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
                    self.pdft.attachment = Some(i);
                    self.dialog = Some(Dialog::file(FileMode::PdfSave(PdfSave::Attachment), dir, name));
                }
            }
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
                Done::Props(p) => {
                    let info = p.info.clone();
                    self.dialog = Some(Dialog::Pdf(Box::new(PdfDlg::Props(Box::new(PropsDlg { p, info, tab: 0 })))));
                }
                Done::Combined(p, n) => {
                    self.say(format!("{} {n} {}: {}", tr("Juntados:"), tr("páginas"), crate::chrome::short_path(&p.to_string_lossy())), false);
                    self.explorer.refresh();
                    self.actions.push(Action::OpenPath(p));
                }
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
            PdfDlg::Split { .. } => ("Partir el PDF", vec2(520.0, 400.0)),
            PdfDlg::Props(_) => ("Propiedades del documento", vec2(680.0, 600.0)),
            PdfDlg::Ocr(_) => ("Reconocer el texto (OCR)", vec2(560.0, 520.0)),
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
            PdfDlg::Split { before, every, pages, error } => {
                let n = pdf_mut(self).map(|p| p.pages).unwrap_or(0);
                child.radio_value(before, false, tr("Cada tantas páginas"));
                child.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add_enabled(!*before, egui::TextEdit::singleline(every).desired_width(60.0));
                    ui.label(label("páginas por fichero"));
                });
                child.add_space(4.0);
                child.radio_value(before, true, tr("Delante de estas páginas"));
                child.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add_enabled(*before, egui::TextEdit::singleline(pages).hint_text(tr("Por ejemplo: 5, 9, 12")).desired_width(ui.available_width()));
                });
                let plan = if *before {
                    parse_pages(pages, n).map(|b| split_plan(n, None, &b))
                } else {
                    every.trim().parse::<usize>().ok().filter(|e| *e >= 1).map(|e| split_plan(n, Some(e), &[])).ok_or_else(|| tr("Escribe cuántas páginas").into_owned())
                };
                child.add_space(10.0);
                match &plan {
                    Ok(p) => {
                        let sizes: Vec<String> = p.iter().take(8).map(|r| match (r.first(), r.last()) {
                            (Some(a), Some(b)) if a == b => a.to_string(),
                            (Some(a), Some(b)) => format!("{a}-{b}"),
                            _ => String::new(),
                        }).collect();
                        let more = if p.len() > 8 { ", …" } else { "" };
                        child.label(egui::RichText::new(tr(&format!("Salen {} ficheros de {n} páginas", p.len()))).strong());
                        child.label(muted(&format!("{}{more}", sizes.join(", "))));
                    }
                    Err(e) => {
                        child.label(egui::RichText::new(e.as_str()).color(t.warn));
                    }
                }
                child.label(muted("Van a una carpeta junto al PDF, con su nombre y «-páginas»; los enlaces, campos, adjuntos y capas de cada trozo se conservan."));
                if let Some(e) = error {
                    child.label(egui::RichText::new(e.as_str()).color(t.red));
                }
                if outline_button(ui, cancel_r, id.with("cancel"), "Cancelar", lk, false).clicked() {
                    return true;
                }
                if outline_button(ui, ok_r, id.with("ok"), "Partir", lk, true).clicked() {
                    let Ok(plan) = plan else { return false };
                    let Some(pdf) = pdf_mut(self) else { return true };
                    let dir = PathBuf::from(format!("{}-páginas", pdf.file.with_extension("").display()));
                    match std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| pdf.split_ranges(plan, &dir)) {
                        Ok(k) => {
                            self.say(format!("{} {k} PDF: {}", tr("Hechos"), crate::chrome::short_path(&dir.to_string_lossy())), false);
                            self.explorer.refresh();
                            return true;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
            }
            PdfDlg::Ocr(d) => {
                let n = pdf_mut(self).map(|p| p.pages).unwrap_or(0);
                child.label(egui::RichText::new(tr("Qué páginas")).strong());
                child.radio_value(&mut d.scope, 0, tr("Las escaneadas (las que no tienen texto)"));
                child.radio_value(&mut d.scope, 1, tr("Todas"));
                child.horizontal(|ui| {
                    ui.radio_value(&mut d.scope, 2, tr("Estas:"));
                    ui.add_enabled(d.scope == 2, egui::TextEdit::singleline(&mut d.pages).hint_text(tr("Por ejemplo: 1-3, 7")).desired_width(ui.available_width()));
                });
                child.add_space(8.0);
                child.label(egui::RichText::new(tr("Antes de leer, limpiar la imagen")).strong());
                child.checkbox(&mut d.prep.rotate, tr("Ponerla derecha si está de lado o boca abajo"));
                child.checkbox(&mut d.prep.deskew, tr("Enderezarla si está torcida"));
                child.checkbox(&mut d.prep.denoise, tr("Quitarle las motas"));
                child.checkbox(&mut d.prep.binarize, tr("Pasarla a blanco y negro"));
                child.label(muted("No cambia cómo se ve la página: solo ayuda a leerla."));
                child.add_space(8.0);
                child.checkbox(&mut d.review, tr("Revisarlo antes de ponerlo en el PDF"));
                child.label(muted("Cada palabra se colorea según lo seguro que está el OCR; Tab salta a la siguiente dudosa para corregirla."));
                if let Some(e) = &d.error {
                    child.label(egui::RichText::new(e.as_str()).color(t.red));
                }
                if outline_button(ui, cancel_r, id.with("cancel"), "Cancelar", lk, false).clicked() {
                    return true;
                }
                if outline_button(ui, ok_r, id.with("ok"), "Reconocer", lk, true).clicked() || enter {
                    let pages = match d.scope {
                        0 => Ok(vec![]),
                        1 => Ok((1..=n).collect()),
                        _ => parse_pages(&d.pages, n).and_then(|p| if p.is_empty() { Err(tr("Escribe qué páginas").into_owned()) } else { Ok(p) }),
                    };
                    let Some(pdf) = pdf_mut(self) else { return true };
                    match pages.and_then(|pages| pdf.ocr(crate::pdfview::OcrOpts { pages, prep: d.prep, review: d.review })) {
                        Ok(()) => return true,
                        Err(e) => d.error = Some(e),
                    }
                }
            }
            PdfDlg::Props(d) => {
                let tabs = ["Descripción", "Documento", "Fuentes", "Seguridad"];
                child.horizontal(|ui| {
                    for (k, name) in tabs.iter().enumerate() {
                        ui.selectable_value(&mut d.tab, k, tr(name));
                    }
                });
                child.separator();
                let row = |ui: &mut Ui, k: &str, v: &str| {
                    ui.horizontal_wrapped(|ui| {
                        ui.allocate_ui_with_layout(vec2(170.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(170.0);
                            ui.label(egui::RichText::new(tr(k)).color(t.muted));
                        });
                        ui.label(if v.is_empty() { "—" } else { v });
                    });
                };
                let editable = pdf_mut(self).is_some();
                match d.tab {
                    0 => {
                        for (k, v) in [("Título", &mut d.info.title), ("Autor", &mut d.info.author), ("Asunto", &mut d.info.subject), ("Palabras clave", &mut d.info.keywords)] {
                            child.label(label(k));
                            child.add_enabled(editable, egui::TextEdit::singleline(v).desired_width(f32::INFINITY));
                        }
                        child.add_space(6.0);
                        row(&mut child, "Creado con", &d.p.creator);
                        row(&mut child, "Hecho PDF con", &d.p.producer);
                        row(&mut child, "Creado", &d.p.created);
                        row(&mut child, "Cambiado", &d.p.modified);
                    }
                    1 => {
                        let yes = |b: bool| tr(if b { "Sí" } else { "No" }).into_owned();
                        row(&mut child, "Versión de PDF", &d.p.version);
                        row(&mut child, "Páginas", &d.p.pages.to_string());
                        row(&mut child, "Tamaño de página", &d.p.page_size);
                        row(&mut child, "Tamaño del fichero", &crate::pdfview::human_size(d.p.file_size));
                        row(&mut child, "Guardado por partes", &d.p.revisions.to_string());
                        row(&mut child, "Para la web (linealizado)", &yes(d.p.linearized));
                        row(&mut child, "Etiquetado (accesible)", &yes(d.p.tagged));
                        row(&mut child, "Campos de formulario", &d.p.fields.to_string());
                        row(&mut child, "Firmas", &d.p.signatures.to_string());
                        row(&mut child, "Capas", &d.p.layers.to_string());
                        row(&mut child, "Adjuntos", &d.p.attachments.to_string());
                    }
                    2 => {
                        if d.p.fonts.is_empty() {
                            child.label(muted("No usa fuentes (solo imágenes o dibujos)."));
                        }
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                            for (name, kind, emb) in &d.p.fonts {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(if *emb { "✔" } else { "✖" }).color(if *emb { t.green } else { t.warn }));
                                    ui.label(egui::RichText::new(name.as_str()).strong());
                                    ui.label(egui::RichText::new(format!("{kind} · {}", tr(if *emb { "incrustada" } else { "sin incrustar" }))).color(t.muted));
                                });
                            }
                        });
                    }
                    _ => {
                        for (k, v) in &d.p.security {
                            row(&mut child, k, v);
                        }
                    }
                }
                if outline_button(ui, cancel_r, id.with("cancel"), "Cerrar", lk, false).clicked() {
                    return true;
                }
                let changed = d.info != d.p.info;
                if editable && changed && outline_button(ui, ok_r, id.with("ok"), "Guardar los cambios", lk, true).clicked() {
                    let info = d.info.clone();
                    if let Some(pdf) = pdf_mut(self) {
                        pdf.set_info(info);
                    }
                    self.say(tr("Se guardan en el PDF con Ctrl+S"), false);
                    return true;
                }
            }
        }
        let _ = (Align2::CENTER_CENTER, ui_font(1.0));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partir_en_trozos() {
        assert_eq!(split_plan(5, Some(2), &[]), vec![vec![1, 2], vec![3, 4], vec![5]]);
        assert_eq!(split_plan(6, None, &[3, 5]), vec![vec![1, 2], vec![3, 4], vec![5, 6]]);
        assert_eq!(split_plan(3, None, &[]), vec![vec![1, 2, 3]]);
        assert_eq!(parse_pages("5, 9-10", 12).unwrap(), vec![5, 9, 10]);
        assert!(parse_pages("40", 12).is_err());
    }
}
