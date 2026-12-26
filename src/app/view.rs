//! Lo que se ve: paneles, tamaños, temas, vistas previas y los diálogos de Cid.

use super::*;

impl App {
    pub(super) fn run_view(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Procs => self.open_procs(),
            Action::Diagnostics => self.diag_show(),
            Action::ToggleShow(sh, from_menu) => {
                use crate::show::Show;
                match sh {
                    Show::Wrap => self.actions.push(Action::ToggleWrap),
                    Show::Ai => self.actions.push(Action::ToggleAiSuggest),
                    _ => {
                        sh.flip(&mut self.settings);
                        if matches!(sh, Show::Words | Show::Snippets) {
                            self.popup = None;
                        }
                        self.settings.save();
                    }
                }
                if from_menu {
                    if let Some(at) = self.show_at {
                        self.menu = Some(self.show_menu(at));
                    }
                }
            }
            Action::Settings => self.dialog = Some(Dialog::Settings),
            Action::About => self.dialog = Some(Dialog::About),
            Action::ToggleSidebar if self.zen => self.zen_side = !self.zen_side,
            Action::ToggleSidebar => {
                self.settings.sidebar = !self.settings.sidebar;
                self.settings_dirty = true;
            }
            Action::ShowSide(tab) => {
                // En «solo el editor», la barra lateral de ese modo.
                if self.zen {
                    if self.zen_side && self.side == tab {
                        self.zen_side = false;
                        return;
                    }
                    self.zen_side = true;
                    self.settings.sidebar = true;
                }
                if self.settings.sidebar && self.side == tab && !self.zen {
                    self.settings.sidebar = false;
                } else {
                    self.settings.sidebar = true;
                    self.side = tab;
                    if tab == SideTab::Search {
                        self.search.focus = 1;
                    }
                }
                self.settings_dirty = true;
            }
            Action::ToggleFullscreen => {
                if self.zen || self.settings.f11_mode == "editor" {
                    // Solo el editor: sin barras ni paneles, a pantalla completa.
                    self.zen = !self.zen;
                    self.zen_side = false;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.zen));
                    if self.zen {
                        self.say("Solo el editor · F11 para volver", false);
                    }
                } else {
                    let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
                }
            }
            Action::Zoom(d) if self.doc().is_some_and(|x| x.pdf.is_some() || x.image.is_some() || x.sheet.is_some()) => {
                // En un PDF, una imagen o una hoja, el tamaño de lo que se ve.
                if let Some(doc) = self.doc_mut() {
                    if let Some(sh) = doc.sheet.as_mut() {
                        sh.step_zoom(d);
                    } else if let Some(pdf) = doc.pdf.as_mut() {
                        if d == 0 {
                            pdf.set_zoom(1.0)
                        } else {
                            pdf.step_zoom(d)
                        };
                    } else if let Some(img) = doc.image.as_mut() {
                        img.step_zoom(d);
                    }
                }
            }
            // La vista previa de al lado, si se está usando (se ha pulsado en ella).
            Action::Zoom(d)
                if self.split.keys
                    && self.split.view == Some(crate::split::Split::Preview)
                    && self.split.preview.as_ref().is_some_and(|(id, _)| self.doc().is_some_and(|x| x.id == *id)) =>
            {
                if let Some((_, pv)) = self.split.preview.as_mut() {
                    pv.step_zoom(d);
                    self.settings.preview_zoom = pv.zoom();
                    self.settings_dirty = true;
                }
            }
            // En una nota, el zoom de las notas (todas a la vez, como la letra del editor).
            Action::Zoom(d) if self.doc().is_some_and(|x| x.note.is_some()) => {
                self.settings.note_zoom = crate::preview::zoom_step(crate::preview::clamp_zoom(self.settings.note_zoom), d);
                self.settings_dirty = true;
            }
            Action::Zoom(d) if self.doc().is_some_and(|x| x.preview.is_some()) => {
                let zoom = self.doc_mut().and_then(|x| x.preview.as_mut()).map(|pv| {
                    pv.step_zoom(d);
                    pv.zoom()
                });
                if let Some(z) = zoom {
                    self.settings.preview_zoom = z;
                    self.settings_dirty = true;
                }
            }
            Action::Zoom(d) => {
                self.settings.font_size = if d == 0 { DEFAULT_FONT } else { (self.settings.font_size + d as f32).clamp(8.0, 40.0) };
                self.settings_dirty = true;
            }
            Action::SetTheme(name) => {
                self.theme = self.themes.iter().find(|t| t.name.eq_ignore_ascii_case(&name)).cloned().unwrap_or_else(|| theme::find(&name));
                self.settings.theme = self.theme.name.to_string();
                self.settings.save();
            }
            Action::TogglePreview if self.doc().is_some_and(|d| d.big() && d.preview.is_none() && d.sheet.is_none() && d.can_preview()) => {
                self.say("El documento es demasiado grande para la vista previa", true);
            }
            Action::TogglePreview if self.doc().is_some_and(|d| d.is_tex()) => {
                // LaTeX se ve compilado, al lado.
                self.split_preview();
                self.popup = None;
            }
            Action::TogglePreview => {
                let zoom = self.settings.preview_zoom;
                if let Some(doc) = self.doc_mut() {
                    if doc.office {
                        // Un documento: en páginas, o de corrido (sin páginas).
                        doc.reading = !doc.reading;
                        if doc.reading {
                            doc.pages_off = doc.pdf.take();
                        } else if doc.pages_off.is_some() {
                            doc.pdf = doc.pages_off.take();
                        }
                    } else if doc.is_csv() {
                        // Un CSV: la tabla, en lugar del texto (y otra vez, el texto).
                        if doc.sheet.is_some() {
                            doc.sheet = None;
                        } else if let Some(p) = doc.path.clone().or_else(|| Some(PathBuf::from(&doc.name))) {
                            doc.sheet = Some(Box::new(crate::sheet::SheetView::from_csv(&p, &doc.buf.text(), doc.buf.version())));
                        }
                    } else if doc.preview.is_some() {
                        doc.preview = None;
                    } else if let Some(html) = doc.previewable() {
                        doc.preview = Some(Box::new(crate::preview::PreviewState::new(html).with_zoom(zoom)));
                    }
                }
                self.popup = None;
            }
            Action::ToggleWrap => {
                self.settings.wrap = !self.settings.wrap;
                self.settings.save();
                for d in self.docs.iter_mut() {
                    d.left = 0.0;
                    d.reveal = true;
                }
            }
            Action::CloseDialog => self.dialog = None,
            Action::KeyF11(shift) => {
                if self.debug_active() {
                    self.debug_cmd(if shift { "stepOut" } else { "stepIn" });
                } else if !shift {
                    self.actions.push(Action::ToggleFullscreen);
                }
            }
            Action::Palette => self.command_palette(),
            Action::SetLang(lang) => {
                crate::i18n::set_lang(&lang);
                self.settings.lang = lang;
                self.settings.save();
            }
            Action::ToggleSplit => self.toggle_split(),
            Action::SplitWith(i) => self.split_with(i),
            Action::SplitPreview => self.split_preview(),
            Action::Stats => {
                if let Some(d) = self.doc().filter(|d| !d.is_media()) {
                    self.dialog = Some(Dialog::confirm(d.stats(), vec![]));
                }
            }
            Action::PickFont(ui) => {
                let all = self.fonts.get_or_insert_with(crate::fonts::list).clone();
                let own = if ui { "Ubuntu (la de Cid)" } else { "JetBrains Mono (la de Cid)" };
                let mut items = vec![(own.to_string(), Action::SetFont(ui, String::new()))];
                items.extend(all.iter().filter(|f| ui || f.mono).map(|f| (f.name.clone(), Action::SetFont(ui, f.name.clone()))));
                self.dialog = Some(Dialog::picker(if ui { "Tipografía de la interfaz" } else { "Tipografía del editor" }, items));
            }
            Action::SetFont(ui, name) => {
                if ui {
                    self.settings.ui_font = name;
                } else {
                    self.settings.font = name;
                }
                self.settings.save();
                self.note_font_italic = crate::fonts::install(ctx, &self.settings.font, &self.settings.ui_font, &self.note_fonts);
                for d in self.docs.iter_mut() {
                    d.max_w = 0.0;
                }
            }
            other => missing(&other),
        }
    }
}
