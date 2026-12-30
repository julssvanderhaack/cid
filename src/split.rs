//! La vista partida: dos ficheros lado a lado (o un Markdown / HTML junto a
//! su vista previa). El panel con el teclado es el del fichero activo; un
//! clic en el otro los cambia.

use crate::app::{release_focus, Action, App, Focus};
use crate::editor::{editor_ui, EdCx};
use crate::widgets::{elide, icon_button, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Stroke, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Split {
    /// Al lado, otro fichero abierto (su id).
    Doc(u64),
    /// Al lado, la vista previa del fichero activo.
    Preview,
}

#[derive(Default)]
pub struct SplitState {
    pub view: Option<Split>,
    /// El fichero activo está en el panel derecho.
    pub right: bool,
    pub ratio: f32,
    pub preview: Option<(u64, Box<crate::preview::PreviewState>)>,
    /// La vista previa de al lado está en uso (se ha pulsado en ella):
    /// Ctrl+C y Ctrl+A son suyos hasta que se vuelva al editor.
    pub keys: bool,
    /// El ratón está sobre un visor del panel de al lado (la vista previa, una
    /// imagen, un PDF): Ctrl+rueda es suyo, no el tamaño de la letra del editor.
    pub over: bool,
    /// Los dos ficheros se desplazan a la vez.
    pub lock: bool,
    /// Cómo estaban los dos al final del último fotograma: (ids, desplazamientos).
    lock_last: Option<((u64, u64), (f64, f64))>,
    cur: u64,
    prev: u64,
}

impl App {
    pub fn toggle_split(&mut self) {
        if self.split.view.take().is_some() {
            self.split.preview = None;
            return;
        }
        let Some(doc) = self.doc() else { return };
        let id = doc.id;
        let prev = self.split.prev;
        let other = self.docs.iter().find(|d| d.id == prev && d.id != id).or_else(|| self.docs.iter().find(|d| d.id != id)).map(|d| d.id);
        if let Some(o) = other {
            self.split.view = Some(Split::Doc(o));
            self.split.right = false;
        } else if doc.can_preview() {
            self.split.view = Some(Split::Preview);
        } else {
            self.say("Abre otro fichero para verlo al lado", true);
        }
    }

    pub fn split_with(&mut self, i: usize) {
        let Some(d) = self.docs.get(i) else { return };
        if i == self.active {
            return;
        }
        self.split.view = Some(Split::Doc(d.id));
        self.split.right = false;
    }

    pub fn split_preview(&mut self) {
        if self.split.view == Some(Split::Preview) {
            self.split.view = None;
            self.split.preview = None;
        } else if self.doc().is_some_and(|d| d.big() && d.can_preview()) {
            self.say("El documento es demasiado grande para la vista previa", true);
        } else if self.doc().is_some_and(|d| d.can_preview()) {
            self.split.view = Some(Split::Preview);
        }
    }

    /// Reparte el sitio del editor: el del fichero activo y, si la vista
    /// está partida, el del otro. Dibuja sus cabeceras y la raya del medio.
    pub fn split_rects(&mut self, ui: &mut Ui, full: Rect, lk: &Look) -> (Rect, Option<Rect>) {
        // Lo vuelve a decir el panel de al lado, si se dibuja.
        self.split.over = false;
        let Some(active) = self.docs.get(self.active.min(self.docs.len().saturating_sub(1))) else {
            self.split.view = None;
            return (full, None);
        };
        let id = active.id;
        if id != self.split.cur {
            self.split.prev = self.split.cur;
            self.split.cur = id;
        }
        // El otro panel no puede enseñar el mismo fichero, ni uno ya cerrado.
        if let Some(Split::Doc(o)) = self.split.view {
            if o == id {
                let prev = self.split.prev;
                self.split.view = self.docs.iter().any(|d| d.id == prev && d.id != id).then_some(Split::Doc(prev));
            } else if !self.docs.iter().any(|d| d.id == o) {
                self.split.view = None;
            }
        }
        let Some(view) = self.split.view else { return (full, None) };
        if full.width() < 320.0 {
            return (full, None);
        }
        let t = &lk.t;
        let s = lk.size;
        if self.split.ratio <= 0.0 {
            self.split.ratio = 0.5;
        }
        let right = view != Split::Preview && self.split.right;
        let mid = (full.left() + full.width() * self.split.ratio).round();
        let grip = Rect::from_min_max(pos2(mid - 3.0, full.top()), pos2(mid + 3.0, full.bottom()));
        let r = ui.interact(grip, Id::unique("split-grip"), Sense::click_and_drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            self.split.ratio = (self.split.ratio + r.drag_delta().x / full.width()).clamp(0.2, 0.8);
        }
        if r.double_clicked() {
            self.split.ratio = 0.5;
        }
        let head_h = (s * 1.9).round();
        let lrect = Rect::from_min_max(full.min, pos2(mid, full.bottom()));
        let rrect = Rect::from_min_max(pos2(mid + 1.0, full.top()), full.max);
        let (arect, orect) = if right { (rrect, lrect) } else { (lrect, rrect) };
        let active_name = active.name.clone();
        let other_name = match view {
            Split::Doc(o) => self.docs.iter().find(|d| d.id == o).map(|d| d.name.clone()).unwrap_or_default(),
            Split::Preview => format!("{} {active_name}", crate::i18n::tr("Vista previa de")),
        };
        let focused = self.focus == Focus::Editor;
        for (rect, name, is_active) in [(arect, &active_name, true), (orect, &other_name, false)] {
            let head = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + head_h));
            let p = ui.painter_at(head);
            p.rect_filled(head, 0.0, t.bg);
            p.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, t.border));
            let on = is_active && focused;
            if on {
                p.rect_filled(Rect::from_min_size(head.left_bottom() - vec2(0.0, 2.0), vec2(head.width(), 2.0)), 0.0, t.accent);
            }
            let name = elide(&p, name, ui_bold(s * 0.95), head.width() - if is_active { 50.0 } else { 76.0 });
            p.text(pos2(head.left() + 12.0, head.center().y), Align2::LEFT_CENTER, name, if is_active { ui_bold(s * 0.95) } else { ui_font(s * 0.95) }, if on { t.fg } else { t.muted });
            if !is_active {
                let close = Rect::from_center_size(pos2(head.right() - 14.0, head.center().y), vec2(20.0, 20.0));
                let resp = icon_button(ui, close, Id::unique("split-close"), Icon::Close, lk, false, true);
                if resp.clicked() {
                    self.actions.push(Action::ToggleSplit);
                }
                resp.on_hover_text(crate::i18n::tr("Cerrar la vista partida"));
                if matches!(view, Split::Doc(_)) {
                    let lr = Rect::from_center_size(pos2(head.right() - 38.0, head.center().y), vec2(20.0, 20.0));
                    let resp = icon_button(ui, lr, Id::unique("split-lock"), Icon::Lock, lk, self.split.lock, true);
                    if resp.clicked() {
                        self.split.lock = !self.split.lock;
                        self.split.lock_last = None;
                    }
                    resp.on_hover_text(crate::i18n::tr(if self.split.lock { "Desplazarse cada uno por su lado" } else { "Desplazarse los dos a la vez" }));
                }
            }
        }
        ui.painter().vline(mid, full.y_range(), Stroke::new(1.0, if r.hovered() || r.dragged() { t.accent } else { t.border }));
        let cut = |r: Rect| Rect::from_min_max(pos2(r.left(), r.top() + head_h), r.max);
        (cut(arect), Some(cut(orect)))
    }

    /// El panel de al lado.
    pub fn other_pane(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, modal: bool) {
        let Some(view) = self.split.view else { return };
        let ctx = ui.ctx().clone();
        let fs = self.settings.font_size;
        let root = self.root.clone();
        let mut clicked = false;
        let mut link = None;
        let mut action = None;
        let mut swap = None;
        // El menú del botón derecho del visor, y si es el de la vista previa de al lado.
        let mut vmenu = None;
        let mut side_used = false;
        let over = !modal && ui.rect_contains_pointer(rect);
        self.split.over = over
            && match view {
                Split::Preview => true,
                Split::Doc(id) => self.docs.iter().find(|d| d.id == id).is_some_and(|d| d.is_media() || d.preview.is_some()),
            };
        // El pellizco del touchpad, sobre una vista previa: su tamaño.
        let previewing = match view {
            Split::Preview => true,
            Split::Doc(id) => self.docs.iter().find(|d| d.id == id).is_some_and(|d| d.preview.is_some() && !d.is_media()),
        };
        let steps = match self.pinch.as_mut() {
            Some(p) if over && previewing => p.steps(),
            _ => 0,
        };
        let mut zoomed = None;
        // Desplazarse a la vez: lo que se ha movido uno, lo mueve el otro.
        let lock_idx = match view {
            Split::Doc(id) if self.split.lock => self.docs.iter().position(|d| d.id == id).filter(|&i| i != self.active),
            _ => None,
        };
        if let Some(oi) = lock_idx {
            let ids = (self.docs[self.active].id, self.docs[oi].id);
            if let Some((last_ids, (la, lb))) = self.split.lock_last.filter(|l| l.0 == ids) {
                let _ = last_ids;
                let (da, db) = (self.docs[self.active].top - la, self.docs[oi].top - lb);
                if da != 0.0 {
                    self.docs[oi].top += da;
                } else if db != 0.0 {
                    self.docs[self.active].top += db;
                }
            }
        }
        ui.push_id("other-pane", |ui| match view {
            Split::Preview => {
                let Some(doc) = self.docs.get(self.active) else { return };
                // LaTeX: compilado, en el visor de PDF.
                if doc.is_tex() {
                    side_used = self.tex_preview_ui(ui, rect, lk, !modal, steps);
                    return;
                }
                let Some(html) = doc.previewable().filter(|_| !doc.big()) else {
                    ui.painter().rect_filled(rect, 0.0, lk.t.surface);
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, crate::i18n::tr("Este fichero no tiene vista previa"), ui_font(lk.size), lk.t.muted);
                    return;
                };
                if self.split.preview.as_ref().is_none_or(|(id, _)| *id != doc.id) {
                    let pv = crate::preview::PreviewState::new(html).with_zoom(self.settings.preview_zoom);
                    self.split.preview = Some((doc.id, Box::new(pv)));
                }
                let base = doc.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or(root);
                let buf = &doc.buf;
                let caret_line = buf.line_of(doc.caret);
                // Lo que se busca en el panel de Buscar (el del fichero), marcado también aquí.
                let finding = self.settings.sidebar && self.side == crate::app::SideTab::Search && !self.psearch.on;
                let find = if finding { self.search.query.clone() } else { String::new() };
                let ignore_case = self.settings.ignore_case;
                if let Some((_, pv)) = self.split.preview.as_mut() {
                    if self.settings.preview_follow {
                        pv.follow = Some(caret_line);
                    }
                    pv.find = find;
                    pv.find_ignore_case = ignore_case;
                    let before = pv.zoom();
                    crate::preview::repeat_steps(steps, |d| pv.step_zoom(d));
                    if !modal {
                        self.momentum_skip.push(rect);
                    }
                    (side_used, link) = pv.ui(ui, rect, buf.version(), || buf.text(), &base, lk, !modal, false);
                    vmenu = pv.context.take();
                    if pv.zoom() != before {
                        zoomed = Some(pv.zoom());
                    }
                }
            }
            Split::Doc(id) => {
                let Some(idx) = self.docs.iter().position(|d| d.id == id) else { return };
                let diags = self.docs[idx].path.as_ref().and_then(|p| self.code.diags.get(p)).map(|v| v.as_slice()).unwrap_or(&[]);
                let doc = &mut self.docs[idx];
                if let Some(dv) = doc.diff.as_mut() {
                    (clicked, action) = dv.ui(ui, rect, lk, fs, !modal, false);
                    vmenu = dv.context.take();
                } else if let Some(img) = doc.image.as_mut() {
                    clicked = img.ui(ui, rect, lk, !modal, 1.0);
                    vmenu = img.context.take();
                } else if let Some(pdf) = doc.pdf.as_mut() {
                    if !modal {
                        self.momentum_skip.push(rect);
                    }
                    clicked = pdf.ui(ui, rect, lk, !modal, false);
                    vmenu = pdf.context.take();
                } else if let Some(pv) = doc.preview.as_mut() {
                    let base = doc.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or(root);
                    let buf = &doc.buf;
                    let before = pv.zoom();
                    crate::preview::repeat_steps(steps, |d| pv.step_zoom(d));
                    if !modal {
                        self.momentum_skip.push(rect);
                    }
                    (clicked, link) = pv.ui(ui, rect, buf.version(), || buf.text(), &base, lk, !modal, false);
                    vmenu = pv.context.take();
                    if pv.zoom() != before {
                        zoomed = Some(pv.zoom());
                    }
                } else {
                    let cx = EdCx {
                        spell: None,
                        breakpoints: None,
                        exec: None,
                        bulb: None,
                        hints: &[],
                        values: &[],
                        rainbow: self.settings.rainbow,
                unicode: self.settings.unicode_marks,
                block_caret: false,
                ghost: None,
                anchors: &[],
                bands: &[],
                        tests: &[],
                        coverage: &[],
                        theme: &lk.t,
                        syn: &self.syn,
                        font_size: fs,
                        focused: false,
                        matches: &[],
                        current: None,
                        interactive: !modal,
                        block: self.popup_rect,
                        wrap: self.settings.wrap,
                        margin: self.settings.margin,
                guides: self.settings.indent_guides,
                minimap: self.settings.minimap,
                sticky: self.settings.sticky_header,
                colors: self.settings.css_colors,
                git: self.settings.git_gutter,
                blame: None,
                        diags,
                    };
                    let out = editor_ui(ui, rect, doc, &cx);
                    clicked = out.clicked || out.context.is_some();
                }
                if clicked {
                    swap = Some(idx);
                }
            }
        });
        if let Some(oi) = lock_idx {
            let ids = (self.docs[self.active].id, self.docs[oi].id);
            self.split.lock_last = Some((ids, (self.docs[self.active].top, self.docs[oi].top)));
        }
        if let Some(a) = action {
            self.actions.push(a);
        }
        // Las vistas previas que se abran luego, con el tamaño elegido.
        if let Some(z) = zoomed {
            self.settings.preview_zoom = z;
            self.settings_dirty = true;
        }
        if let Some(url) = link {
            self.actions.push(Action::OpenLink(url));
        }
        if side_used {
            self.split.keys = true;
            self.agent.keys = false;
        }
        if let Some(m) = vmenu {
            // Otro fichero pasa a ser el activo al pulsarlo: su menú es ya el del activo.
            self.view_menu(m, if view == Split::Preview { crate::viewsel::Target::Side } else { crate::viewsel::Target::Doc });
        }
        if let Some(idx) = swap {
            // El teclado pasa a ese panel: los dos ficheros cambian de papel.
            let old = self.docs[self.active].id;
            self.active = idx;
            self.split.view = Some(Split::Doc(old));
            self.split.right = !self.split.right;
            self.split.prev = old;
            self.split.cur = self.docs[idx].id;
            self.focus = Focus::Editor;
            self.popup = None;
            release_focus(&ctx);
        }
    }
}
