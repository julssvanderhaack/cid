//! Editar en el sitio con la IA (Ctrl+I): se elige código (o nada: la línea
//! del cursor), se escribe qué se quiere y el cambio se ve ahí mismo, con lo
//! que se quita y lo que se pone. Intro lo aplica, Esc lo deja, y se puede
//! pedir otra cosa sobre lo propuesto. No pasa por la conversación.
//!
//! Aquí están también las tarjetas que flotan sobre el editor, que usan
//! además la revisión (`aireview.rs`) y las marcas del agente (`aimarks.rs`).

use crate::ai::Job;
use crate::app::App;
use crate::i18n::tr;
use crate::theme::{alpha, Theme};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Rect, RichText, Ui};

/// Un fichero de hasta tantas líneas va entero; si no, lo de alrededor.
const WHOLE: usize = 400;
const AROUND: usize = 150;

/// Dónde han quedado en la pantalla las líneas que interesan.
#[derive(Default)]
pub struct Rows {
    pub doc: u64,
    /// El hueco del editor.
    pub ed: Option<Rect>,
    pub rows: Vec<(usize, Rect)>,
}

impl Rows {
    pub fn at(&self, line: usize) -> Option<Rect> {
        self.rows.iter().find(|r| r.0 == line).map(|r| r.1)
    }
}

/// Una tarjeta que flota sobre el editor: debajo de la fila `anchor` (o
/// encima, si abajo no cabe) o, sin fila, abajo y en el centro.
pub fn card<R>(ctx: &egui::Context, id: &str, anchor: Option<Rect>, ed: Rect, t: &Theme, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (Rect, R) {
    let id = egui::Id::unique(("ai-card", id.to_string()));
    let size = ctx.memory(|m| m.area_rect(id)).map(|r| r.size()).unwrap_or(vec2(width, 60.0));
    let pos = match anchor {
        Some(r) => {
            let below = r.bottom() + 4.0;
            let y = if below + size.y <= ed.bottom() - 4.0 { below } else { (r.top() - size.y - 4.0).max(ed.top() + 4.0) };
            pos2((r.left() + 24.0).min(ed.right() - size.x - 16.0).max(ed.left() + 8.0), y)
        }
        None => pos2((ed.center().x - size.x * 0.5).max(ed.left() + 8.0), ed.bottom() - size.y - 14.0),
    };
    let r = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos).constrain(true).show(ctx, |ui| {
        egui::Frame::new()
            .fill(t.surface)
            .stroke(egui::Stroke::new(1.0, alpha(t.accent, 0.55)))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .shadow(egui::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(60) })
            .show(ui, |ui| {
                ui.set_max_width(width.min(ed.width() - 40.0));
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                add(ui)
            })
            .inner
    });
    (r.response.rect, r.inner)
}

/// Un botón de esas tarjetas (`main`: el que se espera que se pulse).
pub fn cbtn(ui: &mut Ui, label: &str, t: &Theme, s: f32, main: bool, on: bool) -> bool {
    let (fill, fg) = if main { (t.accent, t.on_accent) } else { (t.raised, t.fg) };
    ui.add_enabled(on, egui::Button::new(RichText::new(tr(label)).font(FontId::new(s, FontFamily::Proportional)).color(fg)).fill(fill).corner_radius(5.0))
        .clicked()
}

/// Un botón que es solo un icono, del alto de los demás de la tarjeta.
pub fn ibtn(ui: &mut Ui, icon: crate::widgets::Icon, t: &Theme, s: f32) -> bool {
    let side = ui.spacing().interact_size.y.max(s * 1.5);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 5.0, t.raised);
    }
    crate::widgets::draw_icon(ui.painter(), egui::Rect::from_center_size(r.center(), egui::Vec2::splat(s * 1.1)), icon, t.fg, t.vnc);
    resp.clicked()
}

/// Lo que cambia, línea a línea: lo quitado en rojo y lo nuevo en verde.
pub fn diff_lines(ui: &mut Ui, old: &str, new: &str, t: &Theme, size: f32, max_h: f32) {
    use similar::ChangeTag;
    let font = FontId::new(size, FontFamily::Monospace);
    let diff = similar::TextDiff::from_lines(old, new);
    egui::ScrollArea::both().max_height(max_h).auto_shrink([true, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for c in diff.iter_all_changes().take(400) {
            let (sign, col) = match c.tag() {
                ChangeTag::Delete => ("-", t.red),
                ChangeTag::Insert => ("+", t.green),
                ChangeTag::Equal => (" ", t.muted),
            };
            let text = format!("{sign} {}", c.value().trim_end_matches('\n').replace('\t', "    "));
            let mut rt = RichText::new(text).font(font.clone()).color(col);
            if c.tag() != ChangeTag::Equal {
                rt = rt.background_color(alpha(col, 0.10));
            }
            ui.add(egui::Label::new(rt).wrap_mode(egui::TextWrapMode::Extend));
        }
    });
}

/// Lo que se está editando.
pub struct Inline {
    pub doc: u64,
    /// Las líneas (de la primera a la siguiente a la última) y lo que tenían.
    pub from: usize,
    pub to: usize,
    orig: String,
    input: String,
    /// Lo ya pedido, para seguir desde ahí.
    asked: Vec<String>,
    job: Option<Job>,
    result: Option<String>,
    err: Option<String>,
    focus: bool,
}

/// El texto con la sangría de lo que sustituye: a veces la IA contesta sin
/// ella, pegado a la izquierda.
fn reindent(orig: &str, new: &str) -> String {
    let lead = |l: &str| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>();
    let first = |s: &str| s.lines().find(|l| !l.trim().is_empty()).map(lead).unwrap_or_default();
    let (o, n) = (first(orig), first(new));
    let least = new.lines().filter(|l| !l.trim().is_empty()).map(|l| lead(l).len()).min().unwrap_or(0);
    if o.is_empty() || !n.is_empty() || least > 0 {
        return new.to_string();
    }
    new.split('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{o}{l}") }).collect::<Vec<_>>().join("\n")
}

impl App {
    /// Las líneas `a..b` del documento, con sus saltos.
    fn lines_of(d: &crate::doc::Doc, a: usize, b: usize) -> (usize, usize) {
        let n = d.buf.len_lines();
        (if a < n { d.buf.line_start(a) } else { d.buf.len_chars() }, if b < n { d.buf.line_start(b) } else { d.buf.len_chars() })
    }

    /// Ctrl+I: abre la tarjeta para lo elegido.
    pub fn inline_open(&mut self) {
        if self.inline.is_some() {
            self.inline = None;
            return;
        }
        if !self.settings.agent_panel {
            return;
        }
        let Some(d) = self.doc().filter(|d| !d.is_media() && !d.temp && !d.office && d.note.is_none()) else { return };
        if d.big() {
            return self.say(tr("El fichero es demasiado grande para la IA"), true);
        }
        let (a, b) = d.selection().unwrap_or((d.caret, d.caret));
        let from = d.buf.line_of(a);
        // Una selección que acaba al principio de una línea no la incluye.
        let to = d.buf.line_of(if b > a { b - 1 } else { b }) + 1;
        let (x, y) = Self::lines_of(d, from, to);
        self.inline =
            Some(Inline { doc: d.id, from, to, orig: d.buf.slice(x, y), input: String::new(), asked: vec![], job: None, result: None, err: None, focus: true });
        self.ai.dismiss();
        self.popup = None;
    }

    fn inline_prompt(&self, ed: &Inline, room: usize) -> Option<String> {
        let d = self.docs.iter().find(|d| d.id == ed.doc)?;
        let n = d.buf.len_lines();
        let around = if n <= WHOLE { n } else { AROUND };
        let (a, b) = (ed.from.saturating_sub(around), (ed.to + around).min(n));
        let (x0, x1) = Self::lines_of(d, a, ed.from);
        let (y0, y1) = Self::lines_of(d, ed.to, b);
        let (mut before, mut after) = (d.buf.slice(x0, x1), d.buf.slice(y0, y1));
        // Lo que no cabe se quita de lo de más lejos.
        let side = (room.saturating_sub(ed.orig.len() * 2 + 4_000) / 2).max(500);
        if before.len() > side {
            let mut cut = before.len() - side;
            while !before.is_char_boundary(cut) {
                cut += 1;
            }
            before = before[cut..].to_string();
        }
        after = crate::ai::cut_to(&after, side).to_string();
        let name = d.path.as_ref().map(|p| p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let lang = self.syn.name(d.syn.syntax);
        let mut p = format!(
            "Eres el editor de código de un programador. Fichero: {name} ({lang}). Cambia SOLO lo que hay entre <ELEGIDO> y </ELEGIDO> según lo que pide el usuario.\n\
             Contesta únicamente con el texto que sustituye a lo elegido, entero y con su sangría, dentro de un bloque ```; sin explicaciones y sin repetir lo de antes ni lo de después. \
             Si lo elegido está vacío, escribe lo que va ahí. Sigue el estilo del fichero.\n\n<ANTES>\n{before}</ANTES>\n<ELEGIDO>\n{}</ELEGIDO>\n<DESPUES>\n{after}</DESPUES>\n\n",
            ed.orig
        );
        if let (Some(r), [prev @ .., now]) = (&ed.result, ed.asked.as_slice()) {
            p.push_str(&format!(
                "Antes te pidió: {}\nY propusiste esto para lo elegido:\n```\n{r}\n```\nAhora pide, sobre lo que propusiste: {now}\n",
                prev.join("; ")
            ));
        } else if let Some(now) = ed.asked.last() {
            p.push_str(&format!("Lo que pide el usuario: {now}\n"));
        }
        Some(p)
    }

    fn inline_apply(&mut self, ed: &Inline, new: &str) -> bool {
        let Some(i) = self.docs.iter().position(|d| d.id == ed.doc) else { return true };
        let d = &mut self.docs[i];
        let (a, b) = Self::lines_of(d, ed.from, ed.to);
        if d.buf.slice(a, b) != ed.orig {
            self.say(tr("El texto ha cambiado mientras tanto: no se ha tocado nada"), true);
            return false;
        }
        // Con su salto de línea al final, si lo tenía.
        let mut text = new.to_string();
        if ed.orig.ends_with('\n') && !text.is_empty() {
            text.push('\n');
        }
        d.buf.break_group();
        d.replace_range(a, b, &text);
        d.buf.break_group();
        let end = a + text.trim_end_matches('\n').chars().count();
        d.set_caret(end, false);
        self.active = i;
        true
    }

    /// Dibuja la tarjeta y hace lo que se pida en ella.
    pub fn inline_ui(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.inline.take() else { return };
        // La pestaña se ha cerrado: se acabó. En otra pestaña, espera.
        if !self.docs.iter().any(|d| d.id == ed.doc) {
            return;
        }
        if let Some(r) = ed.job.as_ref().and_then(|j| j.poll()) {
            ed.job = None;
            match r {
                Ok(t) => {
                    ed.result = Some(reindent(&ed.orig, &crate::ai::code_block(&t)));
                    ed.focus = true;
                }
                Err(e) => ed.err = Some(e),
            }
        }
        let here = self.doc().is_some_and(|d| d.id == ed.doc) && self.ai_rows.doc == ed.doc;
        let (Some(area), true) = (self.ai_rows.ed, here && self.menu.is_none() && self.dialog.is_none()) else {
            self.inline = Some(ed);
            return;
        };
        let anchor = self.ai_rows.at(ed.to - 1).or_else(|| self.ai_rows.at(ed.from));
        let lk = self.look();
        let t = lk.t.clone();
        let s = lk.size;
        let fid = egui::Id::unique("ai-inline-input");
        #[derive(PartialEq)]
        enum Do {
            Nothing,
            Send,
            Apply,
            Close,
        }
        let mut act = Do::Nothing;
        let code_size = self.settings.font_size * 0.95;
        card(ctx, "inline", anchor, area, &t, 680.0, |ui| {
            let w = (area.width() - 60.0).clamp(260.0, 640.0);
            ui.set_min_width(w);
            if let Some(new) = &ed.result {
                let new = if ed.orig.ends_with('\n') && !new.is_empty() { format!("{new}\n") } else { new.clone() };
                if new == ed.orig {
                    ui.label(RichText::new(tr("La IA lo deja como está.")).color(t.muted));
                } else {
                    diff_lines(ui, &ed.orig, &new, &t, code_size, (area.height() * 0.45).max(80.0));
                }
            }
            if let Some(e) = &ed.err {
                ui.label(RichText::new(e).color(t.red));
            }
            let (r, _) = ui.allocate_exact_size(vec2(w, (s * 2.2).round()), egui::Sense::hover());
            let hint = if ed.result.is_some() { "Pide otra cosa, o Intro para aplicarlo" } else { "¿Qué cambio aquí?" };
            let resp = crate::widgets::field(ui, r, fid, &mut ed.input, hint, &lk, false);
            if std::mem::take(&mut ed.focus) {
                resp.request_focus();
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ed.job.is_some() {
                    ui.add(egui::Spinner::new().size(s).color(t.accent));
                    ui.label(RichText::new(tr("Pensando…")).color(t.muted));
                } else if ed.result.is_some() {
                    if cbtn(ui, "Aplicar", &t, s, true, true) {
                        act = Do::Apply;
                    }
                    if !ed.input.trim().is_empty() && cbtn(ui, "Pedir", &t, s, false, true) {
                        act = Do::Send;
                    }
                } else if cbtn(ui, "Pedir", &t, s, true, !ed.input.trim().is_empty()) {
                    act = Do::Send;
                }
                if cbtn(ui, if ed.job.is_some() { "Cancelar" } else { "Descartar" }, &t, s, false, true) {
                    act = Do::Close;
                }
                let n = ed.to - ed.from;
                ui.label(
                    RichText::new(if n == 1 { format!("{} {}", tr("línea"), ed.from + 1) } else { format!("{} {}-{}", tr("líneas"), ed.from + 1, ed.to) })
                        .font(FontId::proportional(s * 0.9))
                        .color(t.muted),
                );
            });
            if enter && ed.job.is_none() {
                act = if !ed.input.trim().is_empty() {
                    Do::Send
                } else if ed.result.is_some() {
                    Do::Apply
                } else {
                    Do::Nothing
                };
                ed.focus = act != Do::Apply;
            }
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            act = Do::Close;
        }
        match act {
            Do::Nothing => {}
            Do::Send => {
                if let Some(ai) = self.quick_ai_or_say() {
                    ed.asked.push(std::mem::take(&mut ed.input).trim().to_string());
                    ed.err = None;
                    if let Some(p) = self.inline_prompt(&ed, ai.room()) {
                        ed.job = Some(ai.ask(p, ctx));
                    }
                }
            }
            Do::Apply => {
                let new = ed.result.clone().unwrap_or_default();
                if self.inline_apply(&ed, &new) {
                    self.focus = crate::app::Focus::Editor;
                    return;
                }
            }
            Do::Close => {
                self.focus = crate::app::Focus::Editor;
                return;
            }
        }
        self.inline = Some(ed);
    }

    /// Los errores del analizador en el fichero, para la próxima edición.
    pub fn next_diags(&self) -> String {
        let Some(d) = self.doc() else { return String::new() };
        let list = self.diags_of(d).iter().filter(|g| g.severity <= 1).take(6);
        list.map(|g| format!("- línea {}: {}", g.line + 1, g.message.lines().next().unwrap_or(""))).collect::<Vec<_>>().join("\n")
    }

    /// Tab con un cambio propuesto: si se ve, lo aplica; si no, va hasta él.
    pub fn next_tab(&mut self) -> bool {
        let Some(d) = self.docs.get_mut(self.active) else { return false };
        let Some(line) = self.ai.next_shown(d).map(|n| n.from) else { return false };
        if self.ai_rows.doc == d.id && self.ai_rows.at(line).is_none() {
            let at = d.buf.line_start(line);
            d.set_caret(at, false);
            d.reveal = true;
            return true;
        }
        self.ai.next_accept(d)
    }

    /// La tarjeta de la próxima edición, junto a sus líneas.
    pub fn next_ui(&mut self, ctx: &egui::Context) {
        if self.inline.is_some() || self.menu.is_some() || self.dialog.is_some() || !self.ai_on() {
            return;
        }
        let Some(d) = self.doc().filter(|d| d.id == self.ai_rows.doc) else { return };
        let Some(n) = self.ai.next_shown(d).cloned() else { return };
        let Some(ed) = self.ai_rows.ed else { return };
        let anchor = self.ai_rows.at(n.to.max(n.from + 1) - 1).or_else(|| self.ai_rows.at(n.from));
        let t = self.theme.clone();
        let (s, code) = (self.settings.ui_font_size * 0.92, self.settings.font_size * 0.92);
        let (mut yes, mut no) = (false, false);
        card(ctx, "next", anchor, ed, &t, 640.0, |ui| {
            if anchor.is_some() {
                diff_lines(ui, &n.old, &n.new, &t, code, ed.height() * 0.3);
            } else {
                ui.label(RichText::new(format!("{} {}", tr("Cambio propuesto en la línea"), n.from + 1)).font(FontId::proportional(s)).color(t.fg));
            }
            ui.horizontal(|ui| {
                yes = cbtn(ui, if anchor.is_some() { "Aplicar (Tab)" } else { "Ir (Tab)" }, &t, s, true, true);
                no = cbtn(ui, "Dejarlo (Esc)", &t, s, false, true);
            });
        });
        if yes {
            self.next_tab();
        }
        if no {
            self.ai.next = None;
        }
    }

    /// Las líneas que hay que saber dónde caen y las franjas de color, para
    /// las tarjetas de encima del editor.
    pub fn ai_bands(&self) -> (Vec<usize>, Vec<(usize, usize, Color32)>) {
        let (mut rows, mut bands) = (Vec::new(), Vec::new());
        let Some(d) = self.doc() else { return (rows, bands) };
        let t = &self.theme;
        for b in self.marks.blocks_of(d) {
            bands.push((b.start, b.len, if b.old.is_empty() { t.green } else { t.blue }));
            rows.push(b.start);
        }
        if let Some(n) = self.review_note(d) {
            rows.push(n);
            bands.push((n, 1, t.warn));
        }
        if let Some(e) = self.inline.as_ref().filter(|e| e.doc == d.id) {
            rows.extend([e.from, e.to - 1]);
            bands.push((e.from, e.to - e.from, t.accent));
        }
        if let Some(n) = self.ai.next_shown(d) {
            rows.push(n.from);
            rows.push(n.to.max(n.from + 1) - 1);
            bands.push((n.from, n.to - n.from, t.accent));
        }
        rows.extend(self.debug.edit.as_ref().and_then(|e| e.line_in(d.id)));
        (rows, bands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn con_su_sangria() {
        assert_eq!(reindent("    a();\n    b();\n", "if x {\n    a();\n}"), "    if x {\n        a();\n    }");
        assert_eq!(reindent("    a();\n", "    b();"), "    b();");
        assert_eq!(reindent("a();\n", "b();"), "b();");
        assert_eq!(reindent("\ta\n", "b\n\nc"), "\tb\n\n\tc");
    }

    fn app(text: &str) -> App {
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, std::env::temp_dir(), 1);
        app.settings.agent_panel = true;
        let d = crate::doc::Doc::scratch(77, "a.rs", text, &app.syn);
        app.docs.push(d);
        app.active = app.docs.len() - 1;
        app.docs[app.active].temp = false;
        app
    }

    #[test]
    fn aplica_solo_si_sigue_igual() {
        let mut a = app("uno\ndos\ntres\n");
        let i = a.active;
        a.docs[i].anchor = 4;
        a.docs[i].caret = 8; // «dos» y su salto: no coge «tres»
        a.inline_open();
        let ed = a.inline.take().unwrap();
        assert_eq!((ed.from, ed.to, ed.orig.as_str()), (1, 2, "dos\n"));
        assert!(a.inline_prompt(&ed, 100_000).unwrap().contains("<ELEGIDO>\ndos\n</ELEGIDO>"));
        assert!(a.inline_apply(&ed, "DOS\ny medio"));
        assert_eq!(a.docs[i].buf.text(), "uno\nDOS\ny medio\ntres\n");
        // El texto ya es otro.
        assert!(!a.inline_apply(&ed, "x"));
        a.docs[i].undo();
        assert_eq!(a.docs[i].buf.text(), "uno\ndos\ntres\n");
        // Quitarlo todo, y en la última línea sin salto.
        assert!(a.inline_apply(&ed, ""));
        assert_eq!(a.docs[i].buf.text(), "uno\ntres\n");
    }
}
