//! Elegir y copiar lo que se ve en los visores (la vista previa, el
//! comparador, los PDF y las imágenes): lo que comparten. Cada visor guarda
//! su selección a su manera (trozos de texto, filas, palabras de una
//! página); aquí están el menú del botón derecho, el dibujo de lo elegido en
//! un texto ya colocado y cortar un texto por letras.

use crate::app::{Action, App};
use crate::dialogs::{Menu, MenuItem};
use egui::text::CCursor;
use egui::{pos2, Color32, Galley, Painter, PointerButton, Pos2, Rect, Ui};
use std::path::PathBuf;
use std::sync::Arc;

/// De qué visor es un menú o una orden: el del fichero activo, la vista
/// previa de al lado (la del panel que no tiene el teclado) o la
/// conversación con Claude.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Doc,
    Side,
    Agent,
    /// El chat paralelo.
    SideChat,
}

/// Lo que pide un visor al pulsar con el botón derecho: dónde va el menú y
/// qué hay ahí (lo elegido, el vínculo de debajo, la imagen).
#[derive(Default)]
pub struct ViewMenu {
    pub at: Pos2,
    pub copy: Option<String>,
    pub link: Option<String>,
    pub image: Option<PathBuf>,
    /// En un PDF que se puede cambiar: resaltar, comentar, tachar, leer.
    pub pdf: bool,
}

/// Las letras [s, e) de un texto.
pub fn chars(text: &str, s: usize, e: usize) -> String {
    text.chars().skip(s).take(e.saturating_sub(s)).collect()
}

/// La palabra (o el signo, o el hueco) que hay en la letra `c` de un texto.
pub fn word_range(text: &str, c: usize) -> (usize, usize) {
    let v: Vec<char> = text.chars().collect();
    if v.is_empty() {
        return (0, 0);
    }
    let class = |ch: char| if crate::doc::is_word(ch) { 1 } else if ch.is_whitespace() { 0 } else { 2 };
    let c = c.min(v.len() - 1);
    let k = class(v[c]);
    let (mut a, mut b) = (c, c + 1);
    while a > 0 && class(v[a - 1]) == k && v[a - 1] != '\n' {
        a -= 1;
    }
    while b < v.len() && class(v[b]) == k && v[b] != '\n' {
        b += 1;
    }
    (a, b)
}

/// Pinta el fondo de las letras [s, e) de un texto ya colocado en `origin`.
/// `tail`: la selección sigue más allá de este texto (se alarga un poco el
/// final de su última línea, como el salto de línea elegido en el editor).
pub fn paint(p: &Painter, g: &Galley, origin: Pos2, s: usize, e: usize, tail: bool, col: Color32) {
    let end = g.end().index.0;
    let e = e.min(end);
    if s > e || (s == e && !tail) {
        return;
    }
    let cur = |c: usize, next_row: bool| CCursor { prefer_next_row: next_row, ..CCursor::new(c.min(end)) };
    let mut idx = 0;
    for row in &g.rows {
        let n = row.char_count_excluding_newline().0;
        let (rs, re) = (idx, idx + n);
        idx += row.char_count_including_newline().0;
        let (a, z) = (s.max(rs), e.min(re));
        let more = e > re || (tail && e >= end);
        if a > z || (a == z && !more) {
            continue;
        }
        let xa = g.pos_from_cursor(cur(a, true)).left();
        let xz = g.pos_from_cursor(cur(z, false)).left() + if more && z == re { 6.0 } else { 0.0 };
        let r = Rect::from_min_max(pos2(origin.x + xa, origin.y + row.min_y()), pos2(origin.x + xz, origin.y + row.max_y()));
        p.rect_filled(r, 2.0, col);
    }
}

// ---- unos textos ya colocados (la vista previa, la conversación con Claude) ----

/// Un sitio de lo que se ve: el trozo de texto (en su orden) y la letra.
pub type TPos = (usize, usize);

/// Un texto ya colocado: dónde, y qué lo separa del anterior al copiarlo.
pub struct Piece {
    pub at: Pos2,
    pub galley: Arc<Galley>,
    pub sep: &'static str,
    /// La marca de la lista («•», «1.») que lleva delante.
    pub lead: String,
}

/// El trozo más cercano a `pos` y la letra de ese sitio.
pub fn hit(pieces: &[Piece], pos: Pos2) -> Option<TPos> {
    let mut best: Option<(f32, f32, usize)> = None;
    for (i, pc) in pieces.iter().enumerate() {
        let r = Rect::from_min_size(pc.at, pc.galley.size());
        let dy = (r.top() - pos.y).max(pos.y - r.bottom()).max(0.0);
        let dx = (r.left() - pos.x).max(pos.x - r.right()).max(0.0);
        if best.is_none_or(|(by, bx, _)| dy < by || (dy == by && dx < bx)) {
            best = Some((dy, dx, i));
        }
    }
    best.map(|(_, _, i)| (i, pieces[i].galley.cursor_from_pos(pos - pieces[i].at).index.0))
}

/// El texto de `a` a `b`, con sus saltos entre párrafos y sus tabuladores entre celdas.
pub fn text_between(pieces: &[Piece], a: TPos, b: TPos) -> String {
    let mut out = String::new();
    for (i, pc) in pieces.iter().enumerate().take(b.0.saturating_add(1)).skip(a.0) {
        let s = if i == a.0 { a.1 } else { 0 };
        let e = if i == b.0 { b.1 } else { usize::MAX };
        if i > a.0 {
            if e == 0 {
                break;
            }
            out.push_str(pc.sep);
        }
        if s == 0 {
            out.push_str(&pc.lead);
        }
        out.push_str(&chars(pc.galley.text(), s, e));
    }
    out
}

/// Pinta lo elegido del trozo número `i`, que va a dibujarse en `at`.
pub fn paint_piece(p: &Painter, sel: Option<(TPos, TPos)>, i: usize, at: Pos2, galley: &Galley, col: Color32) {
    if let Some((a, b)) = sel.filter(|(a, b)| i >= a.0 && i <= b.0) {
        let s = if i == a.0 { a.1 } else { 0 };
        let e = if i == b.0 { b.1 } else { usize::MAX };
        paint(p, galley, at, s, e, i < b.0, col);
    }
}

/// Lo elegido con el ratón entre unos textos colocados.
#[derive(Default)]
pub struct TextSel {
    /// De dónde a dónde, en el orden en que se eligió.
    sel: Option<(TPos, TPos)>,
    dragging: bool,
    /// Elegir todo / copiar lo elegido en cuanto se dibuje (lo piden el
    /// menú y, donde el teclado es de otro, quien lo aparta).
    pub want_all: bool,
    pub want_copy: bool,
}

/// Lo que ha pasado con el ratón en un fotograma.
#[derive(Default)]
pub struct SelOut {
    /// Se ha pulsado en la vista (con cualquiera de los dos botones).
    pub started: bool,
    /// El texto elegido, si lo hay.
    pub chosen: Option<String>,
    /// Se ha pulsado con el botón derecho: dónde va el menú.
    pub menu: Option<Pos2>,
    /// Se arrastra fuera de la vista: cuánto hay que desplazarla.
    pub scroll: f32,
}

impl TextSel {
    /// Lo elegido, de menor a mayor; nada si está vacío.
    pub fn range(&self) -> Option<(TPos, TPos)> {
        self.sel.filter(|(a, b)| a != b).map(|(a, b)| (a.min(b), a.max(b)))
    }

    pub fn has(&self) -> bool {
        self.range().is_some()
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn clear(&mut self) {
        self.sel = None;
        self.dragging = false;
    }

    /// El ratón sobre los textos del fotograma: arrastrar elige, doble clic
    /// la palabra, triple el párrafo y Mayús+clic hasta ahí. `area` es donde
    /// cuenta pulsar y `hot`, que ahí no hay nada encima ni un menú abierto.
    pub fn interact(&mut self, ui: &Ui, area: Rect, hot: bool, pieces: &[Piece]) -> SelOut {
        let (pressed, down, shift, mouse, double, triple, secondary) = ui.input(|i| {
            let p = &i.pointer;
            (p.primary_pressed(), p.primary_down(), i.modifiers.shift, p.latest_pos(), p.button_double_clicked(PointerButton::Primary), p.button_triple_clicked(PointerButton::Primary), p.secondary_clicked())
        });
        let mut out = SelOut::default();
        if let Some(m) = mouse {
            let inside = hot && area.contains(m);
            if pressed && inside {
                out.started = true;
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(m);
                if let Some(at) = hit(pieces, start) {
                    self.sel = Some((self.sel.filter(|_| shift).map_or(at, |s| s.0), at));
                    self.dragging = true;
                }
            }
            if self.dragging && (down || ui.input(|i| i.pointer.primary_released())) {
                if let (Some(at), Some(sel)) = (hit(pieces, m), self.sel.as_mut()) {
                    sel.1 = at;
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                // Arrastrar fuera de la vista la desplaza.
                if m.y < area.top() {
                    out.scroll = -((area.top() - m.y) * 0.3).clamp(4.0, 40.0);
                } else if m.y > area.bottom() {
                    out.scroll = ((m.y - area.bottom()) * 0.3).clamp(4.0, 40.0);
                }
                ui.ctx().request_repaint();
            }
            if (double || triple) && inside {
                if let Some((i, c)) = hit(pieces, m) {
                    let text = pieces[i].galley.text();
                    let (a, b) = if triple { (0, text.chars().count()) } else { word_range(text, c) };
                    self.sel = Some(((i, a), (i, b)));
                }
            }
            if secondary && inside {
                out.started = true;
                out.menu = Some(m);
            }
        }
        if !down {
            self.dragging = false;
        }
        if std::mem::take(&mut self.want_all) {
            self.sel = pieces.len().checked_sub(1).map(|last| ((0, 0), (last, pieces[last].galley.text().chars().count())));
            ui.ctx().request_repaint();
        }
        out.chosen = self.range().map(|(a, b)| text_between(pieces, a, b)).filter(|s| !s.is_empty());
        if std::mem::take(&mut self.want_copy) {
            if let Some(text) = &out.chosen {
                ui.ctx().copy_text(text.clone());
            }
        }
        out
    }
}

impl App {
    /// El menú del botón derecho de un visor.
    pub fn view_menu(&mut self, m: ViewMenu, target: Target) {
        let mut items = Vec::new();
        if let Some(url) = m.link {
            items.push(MenuItem::new("Abrir el vínculo", "", if matches!(target, Target::Agent | Target::SideChat) { Action::OpenAgentLink(url.clone()) } else { Action::OpenLink(url.clone()) }));
            items.push(MenuItem::new("Copiar el vínculo", "", Action::CopyText(url)));
        }
        if let Some(path) = m.image {
            items.push(MenuItem::new("Copiar la imagen", "Ctrl+C", Action::CopyImage(path.clone())));
            items.push(MenuItem::new("Copiar la ruta", "", Action::CopyText(path.to_string_lossy().into_owned())));
        } else {
            let has = m.copy.is_some();
            let mut copy = MenuItem::new("Copiar", "Ctrl+C", Action::CopyText(m.copy.unwrap_or_default())).enabled(has);
            copy.sep = !items.is_empty();
            items.push(copy);
            items.push(MenuItem::new("Seleccionar todo", "Ctrl+A", Action::ViewSelectAll(target)));
            if m.pdf {
                use crate::pdftools::PdfCmd;
                use crate::pdfops::Tool;
                items.push(MenuItem::new("Resaltar", "", Action::Pdf(PdfCmd::Mark(Tool::Highlight))).enabled(has).sep());
                items.push(MenuItem::new("Subrayar", "", Action::Pdf(PdfCmd::Mark(Tool::Underline))).enabled(has));
                items.push(MenuItem::new("Tachar (una raya)", "", Action::Pdf(PdfCmd::Mark(Tool::Strike))).enabled(has));
                items.push(MenuItem::new("Comentar…", "", Action::Pdf(PdfCmd::Note)).enabled(has));
                items.push(MenuItem::new("Tachar de verdad (borrarlo del PDF)", "", Action::Pdf(PdfCmd::RedactSel)).enabled(has));
                items.push(MenuItem::new(if has { "Leer en voz alta lo elegido" } else { "Leer en voz alta desde aquí" }, "", Action::Pdf(PdfCmd::Speak)).sep());
            }
        }
        self.menu = Some(Menu::new(m.at, items));
    }

    /// «Seleccionar todo» del menú de un visor.
    pub fn view_select_all(&mut self, target: Target) {
        match target {
            Target::Side => {
                if let Some((_, pv)) = self.split.preview.as_mut() {
                    pv.sel.want_all = true;
                    self.split.keys = true;
                }
            }
            Target::Agent => {
                self.agent.sel.want_all = true;
                self.agent.keys = true;
                self.agent.side.keys = false;
            }
            Target::SideChat => {
                self.agent.side.sel.want_all = true;
                self.agent.side.keys = true;
                self.agent.keys = true;
            }
            Target::Doc => {
                if let Some(d) = self.doc_mut() {
                    if let Some(v) = d.diff.as_mut() {
                        v.want_all = true;
                    } else if let Some(v) = d.sheet.as_mut() {
                        v.want_all = true;
                    } else if let Some(v) = d.pdf.as_mut() {
                        v.want_all = true;
                    } else if let Some(v) = d.preview.as_mut() {
                        v.sel.want_all = true;
                    }
                }
            }
        }
    }

    /// Con la vista previa de al lado o la conversación con Claude en uso
    /// (se ha pulsado en ellas): aparta Ctrl+C y Ctrl+A de quien tenga el
    /// teclado y se los pasa. Cualquier otra tecla lo devuelve.
    pub fn view_keys(&mut self, ctx: &egui::Context) {
        let side = self.split.keys && self.split.view == Some(crate::split::Split::Preview);
        self.split.keys = side;
        let sel = if self.agent.keys && self.agent.side.keys && self.side_chat_shown() {
            &mut self.agent.side.sel
        } else if self.agent.keys && self.agent.open {
            self.agent.side.keys = false;
            &mut self.agent.sel
        } else if let Some((_, pv)) = self.split.preview.as_mut().filter(|_| side) {
            &mut pv.sel
        } else {
            self.agent.keys = false;
            self.split.keys = false;
            return;
        };
        // Sin nada elegido, Ctrl+C sigue siendo de quien tenga el teclado.
        let chosen = sel.has();
        let mut back = false;
        ctx.input_mut(|i| {
            i.events.retain(|ev| match ev {
                egui::Event::Copy if chosen => {
                    sel.want_copy = true;
                    false
                }
                egui::Event::Key { key: egui::Key::A, pressed: true, modifiers, .. } if modifiers.command && !modifiers.shift && !modifiers.alt => {
                    sel.want_all = true;
                    false
                }
                egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut | egui::Event::Copy => {
                    back = true;
                    true
                }
                _ => true,
            })
        });
        if back {
            self.agent.keys = false;
            self.split.keys = false;
        }
    }

    /// Copia una imagen (la del visor) al portapapeles.
    pub fn copy_image(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| image::load_from_memory(&b).map_err(|e| e.to_string())) {
            Ok(img) => {
                let img = img.to_rgba8();
                ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()));
                self.say("Imagen copiada", false);
            }
            Err(e) => self.say(format!("{}: {e}", crate::i18n::tr("No se pudo copiar la imagen")), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_slices() {
        assert_eq!(chars("añadir más", 1, 6), "ñadir");
        assert_eq!(chars("corto", 2, usize::MAX), "rto");
        assert_eq!(word_range("hola, mundo", 1), (0, 4));
        assert_eq!(word_range("hola, mundo", 4), (4, 5));
        assert_eq!(word_range("hola, mundo", 99), (6, 11));
        assert_eq!(word_range("", 0), (0, 0));
    }
}
