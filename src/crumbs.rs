//! La ruta sobre el editor: las carpetas, el fichero y los bloques (funciones,
//! clases…) donde está el cursor. Pulsar uno lleva a él.

use crate::app::{Action, App, SideTab};
use crate::widgets::{draw_icon, text_w, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};

impl App {
    /// Las definiciones del fichero activo, al día (las comparte con Navegar).
    pub fn ensure_symbols(&mut self) -> bool {
        let Some(doc) = self.docs.get_mut(self.active) else { return false };
        // En un documento grande no hay lista: sale de colorearlo entero.
        if doc.big() {
            self.symbols_key = (doc.id, doc.buf.version(), 0);
            self.symbols.clear();
            return false;
        }
        // En un fichero largo, mientras se escribe se queda la lista de antes:
        // rehacerla (colorear hasta el final y recorrerlo entero) en cada letra
        // frenaba la escritura. Se rehace al parar un momento.
        let big = doc.buf.len_lines() > 3000;
        let same_doc = self.symbols_key.0 == doc.id;
        if big && same_doc && self.symbols_key.1 != doc.buf.version() {
            let idle = doc.buf.idle_for();
            if idle < std::time::Duration::from_millis(500) {
                return true; // que vuelva a mirar
            }
        }
        let last = doc.buf.len_lines().saturating_sub(1);
        let pending = !doc.syn.ensure(&self.syn, &doc.buf, last, std::time::Duration::from_millis(4));
        let key = (doc.id, doc.buf.version(), doc.syn.parsed());
        if key != self.symbols_key {
            self.symbols_key = key;
            let width = if doc.indent == "\t" { 4 } else { doc.indent.len().max(1) };
            self.symbols = doc.syn.symbols(&doc.buf, width);
        }
        pending
    }

    /// Dibuja la ruta en `rect` (una franja sobre el editor).
    pub fn breadcrumbs(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size * 0.92;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        p.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, crate::theme::mix(t.surface, t.border, 0.5)));
        if self.ensure_symbols() {
            ui.ctx().request_repaint();
        }
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        // La ruta, desde la carpeta del proyecto.
        let mut parts: Vec<(String, Option<Action>)> = Vec::new();
        match &doc.path {
            Some(_) if doc.remote.is_some() => {
                let rf = doc.remote.as_ref().unwrap();
                parts.push((format!("{}:", rf.conn.label()), None));
                let comps: Vec<&str> = rf.path.split('/').filter(|c| !c.is_empty()).collect();
                let n = comps.len();
                for (i, c) in comps.iter().enumerate() {
                    parts.push((c.to_string(), (i + 1 == n).then_some(Action::ShowSide(SideTab::Outline))));
                }
            }
            Some(path) => {
                let rel = path.strip_prefix(&self.root).unwrap_or(path);
                let n = rel.components().count();
                for (i, c) in rel.components().enumerate() {
                    let name = c.as_os_str().to_string_lossy().into_owned();
                    let act = if i + 1 == n { Action::ShowSide(SideTab::Outline) } else { Action::ShowSide(SideTab::Explorer) };
                    parts.push((name, Some(act)));
                }
            }
            None => parts.push((doc.name.clone(), None)),
        }
        let n_path = parts.len();
        // Los bloques donde está el cursor.
        let cl = doc.buf.line_of(doc.caret.min(doc.buf.len_chars()));
        let mut chain: Vec<usize> = Vec::new();
        for (i, sym) in self.symbols.iter().enumerate() {
            if sym.line > cl {
                break;
            }
            chain.retain(|j| self.symbols[*j].depth < sym.depth);
            chain.push(i);
        }
        chain.retain(|j| {
            let l = self.symbols[*j].line;
            l == cl || doc.fold_end(l).is_some_and(|e| e + 1 >= cl)
        });
        for j in chain {
            let sym = &self.symbols[j];
            parts.push((sym.name.clone(), Some(Action::GotoLineN(sym.line))));
        }
        let font = ui_font(s);
        let mut x = rect.left() + 12.0;
        let y = rect.center().y;
        for (i, (name, act)) in parts.iter().enumerate() {
            if i > 0 {
                draw_icon(&p, Rect::from_center_size(pos2(x + 6.0, y), vec2(7.0, 7.0)), Icon::ChevronRight, t.muted, t.muted);
                x += 16.0;
            }
            let w = text_w(&p, name, font.clone());
            if x + w > rect.right() - 8.0 {
                p.text(pos2(x, y), Align2::LEFT_CENTER, "…", font.clone(), t.muted);
                break;
            }
            let r = Rect::from_min_size(pos2(x - 4.0, rect.top() + 2.0), vec2(w + 8.0, rect.height() - 4.0));
            let resp = ui.interact(r, Id::unique(("crumb", i)), Sense::click());
            if resp.hovered() && act.is_some() {
                p.rect_filled(r, 4.0, t.raised);
            }
            let color = if i + 1 == n_path {
                t.fg
            } else if i >= n_path {
                t.accent
            } else {
                t.muted
            };
            p.text(pos2(x, y), Align2::LEFT_CENTER, name, font.clone(), color);
            if resp.clicked() {
                if let Some(a) = act {
                    self.actions.push(a.clone());
                }
            }
            x += w + 4.0;
        }
    }
}
