//! El lector de PDF.

use super::*;

impl App {
    pub(super) fn run_pdf(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::PdfTwoPages => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.two = !pdf.two;
                    // Al cambiar, enteras y sin perder la página por la que se iba.
                    pdf.fit = true;
                }
            }
            Action::PdfSignature(p) => {
                self.settings.pdf_signature = Some(p.to_string_lossy().into_owned());
                self.settings_dirty = true;
                let ctx2 = self.ctx.clone();
                let res = self.doc_mut().and_then(|d| d.pdf.as_mut()).map(|pdf| {
                    pdf.sign_image = Some(p.clone());
                    pdf.begin_stamp(&p, &ctx2)
                });
                if let Some(Err(e)) = res {
                    self.say(format!("No se pudo leer la imagen: {e}"), true);
                }
            }
            Action::PdfPickSignature => {
                let dir = self
                    .settings
                    .pdf_signature
                    .as_ref()
                    .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()))
                    .or_else(crate::sys::home)
                    .unwrap_or_else(|| self.root.clone());
                self.dialog = Some(Dialog::file(FileMode::Signature, dir, String::new()));
            }
            Action::Pdf(cmd) => self.pdf_cmd(cmd),
            Action::PdfFiles(what, files) => self.pdf_picked(what, files),
            Action::PdfSaveTo(what, to) => self.pdf_save_to(what, to),
            Action::PdfFitPage => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.fit = true;
                }
            }
            Action::PdfReadMode => {
                let on = !self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.read_mode);
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.read_mode = on;
                    pdf.two = on && pdf.pages > 1;
                    pdf.fit = true;
                    if on {
                        pdf.tools_bar = false;
                    }
                }
                // Solo el PDF, a pantalla completa (como F11 en «solo el editor»).
                if self.zen != on {
                    self.zen = on;
                    self.zen_side = false;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
                }
                if on {
                    self.say("Modo lectura · Esc para salir", false);
                }
            }
            other => missing(&other),
        }
    }
}
