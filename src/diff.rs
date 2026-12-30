//! El comparador de textos: dos textos
//! lado a lado (o unificados, como git), con lo borrado en rojo, lo añadido
//! en verde y, en las líneas cambiadas, las palabras que cambian resaltadas;
//! «solo cambios» esconde lo igual, las flechas saltan de cambio en cambio y
//! se puede guardar como parche (.patch). El cálculo lo hace `similar`.

use std::path::{Path, PathBuf};
use crate::i18n::tr;
use crate::app::{Action, App, Focus};
use crate::dialogs::Dialog;
use crate::theme::{alpha, mix};
use crate::widgets::{button, checkbox, draw_icon, mono, text_w, ui_bold, ui_font, Icon, Look};
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Color32, FontId, Galley, Key, Painter, Rect, Sense, Ui};
use similar::{ChangeTag, DiffOp, TextDiff};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Equal,
    Del,
    Add,
    Mod,
}

struct Row {
    kind: Kind,
    lno: u32, // números de línea desde 1; 0: no hay en ese lado
    rno: u32,
    l: String,
    r: String,
    ls: Vec<(u32, u32)>, // lo que cambia dentro de la línea, en caracteres
    rs: Vec<(u32, u32)>,
}

enum Disp {
    Row(usize),
    Sep(usize), // tantas líneas iguales escondidas
}

pub struct DiffView {
    pub left_name: String,
    pub right_name: String,
    rows: Vec<Row>,
    disp: Vec<Disp>,
    pub added: usize,
    pub deleted: usize,
    pub changed: usize,
    pub approximate: bool,
    only_changes: bool,
    unified: bool,
    scroll: f32,
    left: f32,
    max_w: f32,
    blocks: Vec<usize>, // la fila de `disp` donde empieza cada cambio
    current: usize,
    patch: String,
    jump: bool,
    /// Los colores de la sintaxis de cada línea de cada lado (como en el editor).
    lcol: Vec<Vec<crate::syntax::Span>>,
    rcol: Vec<Vec<crate::syntax::Span>>,
    /// Lo elegido con el ratón, en un lado (0: el de la izquierda, 1: el de
    /// la derecha): de dónde a dónde (fila de las que se ven, letra).
    sel: Option<(DPos, DPos)>,
    sel_side: usize,
    dragging: bool,
    /// Elegir todo en cuanto se dibuje (lo pide el menú).
    pub want_all: bool,
    /// Se ha pulsado con el botón derecho: el menú que toca.
    pub context: Option<crate::viewsel::ViewMenu>,
    /// Las líneas de los dos textos, tal cual (sin tabuladores cambiados), y
    /// lo que cambia en cada bloque: (líneas de la izquierda, de la derecha).
    /// Con eso se rehace el texto con solo los cambios aceptados.
    a_lines: Vec<String>,
    b_lines: Vec<String>,
    hunks: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    /// Revisando lo que propone Claude: qué se ha decidido de cada bloque
    /// (sí, no o aún nada). `None`: es una comparación sin más.
    pub review: Option<Vec<Option<bool>>>,
    /// Si se puede decidir bloque a bloque o solo todo a la vez.
    pub review_parts: bool,
    /// La barra de ficheros, en la pestaña de los cambios del agente.
    pub files: Option<Box<crate::agentdiff::FileList>>,
    /// Son los cambios de un fichero de git: cada bloque se puede preparar.
    pub stage: Option<crate::gitpart::Stage>,
}

/// Un sitio del texto que se ve: la fila (de `disp`) y la letra.
type DPos = (usize, usize);

/// Los colores de cada línea de un texto (ya con los tabuladores como espacios).
fn colors(syn: &crate::syntax::Syntaxes, syntax: usize, text: &str) -> Vec<Vec<crate::syntax::Span>> {
    let lines: Vec<String> = text.split_inclusive('\n').map(expand).collect();
    if lines.len() > 50_000 {
        return vec![];
    }
    let buf = crate::buffer::Buffer::new(&lines.join("\n"));
    let mut ds = crate::syntax::DocSyntax::new(syntax);
    let last = buf.len_lines().saturating_sub(1);
    ds.ensure(syn, &buf, last, Duration::from_millis(400));
    (0..lines.len()).map(|i| ds.spans(i).map(|s| s.to_vec()).unwrap_or_default()).collect()
}

fn expand(s: &str) -> String {
    let s = s.trim_end_matches(['\n', '\r']);
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut col = 0;
    for c in s.chars() {
        if c == '\t' {
            let n = 4 - col % 4;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// Lo que cambia entre dos líneas parecidas, por palabras. Vacío si son
/// demasiado distintas para que sirva marcarlo.
fn inline(l: &str, r: &str) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    if l.len() > 2000 || r.len() > 2000 {
        return (vec![], vec![]);
    }
    let d = TextDiff::from_words(l, r);
    if d.ratio() < 0.35 {
        return (vec![], vec![]);
    }
    let (mut ls, mut rs): (Vec<(u32, u32)>, Vec<(u32, u32)>) = (vec![], vec![]);
    let (mut lc, mut rc) = (0u32, 0u32);
    let push = |v: &mut Vec<(u32, u32)>, a: u32, b: u32| match v.last_mut() {
        Some(last) if last.1 == a => last.1 = b,
        _ => v.push((a, b)),
    };
    for ch in d.iter_all_changes() {
        let n = ch.value().chars().count() as u32;
        match ch.tag() {
            ChangeTag::Equal => {
                lc += n;
                rc += n;
            }
            ChangeTag::Delete => {
                push(&mut ls, lc, lc + n);
                lc += n;
            }
            ChangeTag::Insert => {
                push(&mut rs, rc, rc + n);
                rc += n;
            }
        }
    }
    (ls, rs)
}

impl DiffView {
    pub fn new(left_name: &str, left: &str, right_name: &str, right: &str) -> Self {
        // Mismos finales de línea a los dos lados y sin BOM: `similar` también
        // corta las líneas en un «\r» suelto, y aquí se cuentan por «\n».
        let norm = |s: &str| -> String {
            let s = s.strip_prefix('\u{feff}').unwrap_or(s);
            if s.contains('\r') { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_string() }
        };
        let (left, right) = (&norm(left)[..], &norm(right)[..]);
        let deadline = std::time::Instant::now() + Duration::from_millis(2500);
        let diff = TextDiff::configure().deadline(deadline).diff_lines(left, right);
        let a: Vec<&str> = left.split_inclusive('\n').collect();
        let b: Vec<&str> = right.split_inclusive('\n').collect();
        let mut rows = Vec::new();
        let (mut added, mut deleted, mut changed) = (0, 0, 0);
        for op in diff.ops() {
            match *op {
                DiffOp::Equal { old_index, new_index, len } => {
                    for k in 0..len {
                        let t = expand(a[old_index + k]);
                        rows.push(Row { kind: Kind::Equal, lno: (old_index + k + 1) as u32, rno: (new_index + k + 1) as u32, r: t.clone(), l: t, ls: vec![], rs: vec![] });
                    }
                }
                DiffOp::Delete { old_index, old_len, .. } => {
                    for k in 0..old_len {
                        rows.push(Row { kind: Kind::Del, lno: (old_index + k + 1) as u32, rno: 0, l: expand(a[old_index + k]), r: String::new(), ls: vec![], rs: vec![] });
                    }
                    deleted += old_len;
                }
                DiffOp::Insert { new_index, new_len, .. } => {
                    for k in 0..new_len {
                        rows.push(Row { kind: Kind::Add, lno: 0, rno: (new_index + k + 1) as u32, l: String::new(), r: expand(b[new_index + k]), ls: vec![], rs: vec![] });
                    }
                    added += new_len;
                }
                DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                    let pairs = old_len.min(new_len);
                    for k in 0..pairs {
                        let (l, r) = (expand(a[old_index + k]), expand(b[new_index + k]));
                        let (ls, rs) = inline(&l, &r);
                        rows.push(Row { kind: Kind::Mod, lno: (old_index + k + 1) as u32, rno: (new_index + k + 1) as u32, l, r, ls, rs });
                    }
                    changed += pairs;
                    for k in pairs..old_len {
                        rows.push(Row { kind: Kind::Del, lno: (old_index + k + 1) as u32, rno: 0, l: expand(a[old_index + k]), r: String::new(), ls: vec![], rs: vec![] });
                    }
                    deleted += old_len - pairs;
                    for k in pairs..new_len {
                        rows.push(Row { kind: Kind::Add, lno: 0, rno: (new_index + k + 1) as u32, l: String::new(), r: expand(b[new_index + k]), ls: vec![], rs: vec![] });
                    }
                    added += new_len - pairs;
                }
            }
        }
        let patch = diff.unified_diff().context_radius(3).header(left_name, right_name).to_string();
        // Los bloques de cambios: las operaciones distintas de «igual» seguidas.
        // Las posiciones se cuentan aquí, por las longitudes: `similar` a veces
        // da mal el índice del otro lado (un «insertar» con la línea de antes
        // de un «igual»), y aceptar los cambios perdía o duplicaba líneas.
        let mut hunks: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
        let mut open = false;
        let (mut oi, mut ni) = (0usize, 0usize);
        for op in diff.ops() {
            let (ol, nl) = (op.old_range().len(), op.new_range().len());
            let (o, n) = (oi..oi + ol, ni..ni + nl);
            oi += ol;
            ni += nl;
            if matches!(op, DiffOp::Equal { .. }) {
                open = false;
                continue;
            }
            match hunks.last_mut() {
                Some(h) if open => {
                    h.0.end = o.end;
                    h.1.end = n.end;
                }
                _ => hunks.push((o, n)),
            }
            open = true;
        }
        let a_lines: Vec<String> = a.iter().map(|l| l.to_string()).collect();
        let b_lines: Vec<String> = b.iter().map(|l| l.to_string()).collect();
        let mut v = Self {
            left_name: left_name.to_string(),
            right_name: right_name.to_string(),
            rows,
            disp: vec![],
            added,
            deleted,
            changed,
            approximate: std::time::Instant::now() >= deadline,
            only_changes: false,
            unified: true,
            scroll: 0.0,
            left: 0.0,
            max_w: 0.0,
            blocks: vec![],
            current: 0,
            patch,
            jump: false,
            lcol: vec![],
            rcol: vec![],
            sel: None,
            sel_side: 1,
            dragging: false,
            want_all: false,
            context: None,
            a_lines,
            b_lines,
            hunks,
            review: None,
            review_parts: true,
            files: None,
            stage: None,
        };
        v.layout();
        v
    }

    /// Colorea los dos lados con la sintaxis dada.
    pub fn colorize(&mut self, syn: &crate::syntax::Syntaxes, syntax: usize, left: &str, right: &str) {
        let norm = |s: &str| -> String {
            let s = s.strip_prefix('\u{feff}').unwrap_or(s);
            if s.contains('\r') { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_string() }
        };
        self.lcol = colors(syn, syntax, &norm(left));
        self.rcol = colors(syn, syntax, &norm(right));
    }

    /// Se ve como `old` (lado a lado o no, solo cambios); si es el mismo
    /// fichero, también por donde iba. Sin otro de antes, unificado.
    pub fn like(&mut self, old: Option<&DiffView>, same_file: bool) {
        self.only_changes = old.is_none_or(|o| o.only_changes);
        self.unified = old.is_none_or(|o| o.unified);
        self.layout();
        match old.filter(|_| same_file) {
            Some(o) => {
                self.scroll = o.scroll;
                self.left = o.left;
                self.current = o.current.min(self.blocks.len().saturating_sub(1));
            }
            None => self.jump = true,
        }
    }

    /// Empieza a revisar: cada bloque se acepta o se rechaza (o, sin
    /// `parts`, todo a la vez). Se ve unificado (como git).
    pub fn start_review(&mut self, parts: bool) {
        self.review = Some(vec![None; self.hunks.len()]);
        self.review_parts = parts;
        self.only_changes = true;
        self.unified = true;
        self.layout();
        self.jump = true;
    }

    /// Las líneas de un bloque, a cada lado.
    pub fn block(&self, k: usize) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        self.hunks.get(k).cloned()
    }

    #[cfg(test)]
    pub fn blocks_len(&self) -> usize {
        self.hunks.len()
    }

    /// Los dos textos que se comparan.
    pub fn texts(&self) -> (String, String) {
        (self.a_lines.concat(), self.b_lines.concat())
    }

    /// Ya se ha decidido cada bloque.
    pub fn review_done(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.iter().all(|d| d.is_some()))
    }

    /// (aceptados, bloques)
    pub fn review_count(&self) -> (usize, usize) {
        self.review.as_ref().map_or((0, 0), |r| (r.iter().filter(|d| **d == Some(true)).count(), r.len()))
    }

    /// El texto de la izquierda con los bloques aceptados (finales de línea «\n»).
    pub fn merged(&self) -> String {
        let dec = self.review.clone().unwrap_or_default();
        let mut out = String::new();
        let mut at = 0;
        for (k, (o, n)) in self.hunks.iter().enumerate() {
            for l in &self.a_lines[at..o.start] {
                out.push_str(l);
            }
            let lines = if dec.get(k).copied().flatten() == Some(true) { &self.b_lines[n.clone()] } else { &self.a_lines[o.clone()] };
            for l in lines {
                out.push_str(l);
            }
            at = o.end;
        }
        for l in &self.a_lines[at..] {
            out.push_str(l);
        }
        out
    }

    /// Para las pruebas: aceptar (o rechazar) todos los bloques.
    #[cfg(test)]
    pub fn decide_all(&mut self, yes: bool) {
        self.decide(None, yes);
    }

    /// Decide un bloque (o todos, con `None`) y pasa al siguiente sin decidir.
    fn decide(&mut self, block: Option<usize>, yes: bool) {
        let parts = self.review_parts;
        let Some(r) = self.review.as_mut() else { return };
        match block {
            Some(k) if parts => {
                if let Some(d) = r.get_mut(k) {
                    *d = Some(yes);
                }
            }
            _ => r.iter_mut().for_each(|d| *d = Some(yes)),
        }
        if let Some(next) = (0..r.len()).map(|i| (self.current + 1 + i) % r.len()).find(|&i| r[i].is_none()) {
            self.current = next;
            self.jump = true;
        }
    }

    pub fn same(&self) -> bool {
        self.added + self.deleted + self.changed == 0
    }

    /// Las filas que se ven, según «solo cambios» y «unificado».
    fn layout(&mut self) {
        const CONTEXT: usize = 3;
        self.disp.clear();
        self.blocks.clear();
        // Lo elegido era de otras filas.
        self.sel = None;
        self.sel_side = if self.unified { 0 } else { 1 };
        let n = self.rows.len();
        let mut i = 0;
        while i < n {
            if self.rows[i].kind == Kind::Equal {
                let mut j = i;
                while j < n && self.rows[j].kind == Kind::Equal {
                    j += 1;
                }
                let len = j - i;
                let (head, tail) = (if i == 0 { 0 } else { CONTEXT }, if j == n { 0 } else { CONTEXT });
                if self.only_changes && len > head + tail + 1 {
                    self.disp.extend((i..i + head).map(Disp::Row));
                    self.disp.push(Disp::Sep(len - head - tail));
                    self.disp.extend((j - tail..j).map(Disp::Row));
                } else {
                    self.disp.extend((i..j).map(Disp::Row));
                }
                i = j;
            } else {
                self.blocks.push(self.disp.len());
                let mut j = i;
                while j < n && self.rows[j].kind != Kind::Equal {
                    j += 1;
                }
                if self.unified {
                    // Como git: primero lo viejo y luego lo nuevo.
                    for k in i..j {
                        if self.rows[k].kind != Kind::Add {
                            self.disp.push(Disp::Row(k));
                        }
                    }
                    for k in i..j {
                        if matches!(self.rows[k].kind, Kind::Add | Kind::Mod) {
                            self.disp.push(Disp::Row(k | NEW_SIDE));
                        }
                    }
                } else {
                    self.disp.extend((i..j).map(Disp::Row));
                }
                i = j;
            }
        }
        self.current = self.current.min(self.blocks.len().saturating_sub(1));
    }

    /// De qué clase es la fila `k` de las que se ven (nada si es un separador).
    fn disp_kind(&self, k: usize) -> Option<Kind> {
        match self.disp.get(k)? {
            Disp::Row(idx) => Some(self.rows[idx & !NEW_SIDE].kind),
            Disp::Sep(_) => None,
        }
    }

    /// El texto de la fila `k` (de las que se ven) en ese lado; nada si ahí no hay línea.
    fn line(&self, k: usize, side: usize) -> Option<&str> {
        let Disp::Row(idx) = self.disp.get(k)? else { return None };
        let row = &self.rows[idx & !NEW_SIDE];
        if self.unified {
            Some(match (row.kind, idx & NEW_SIDE != 0) {
                (Kind::Add, _) | (Kind::Mod, true) => &row.r,
                _ => &row.l,
            })
        } else if side == 0 {
            (row.kind != Kind::Add).then_some(&row.l[..])
        } else {
            (row.kind != Kind::Del).then_some(&row.r[..])
        }
    }

    /// La letra de la fila `k` que cae en `x` (medido desde donde empieza su texto).
    fn col_at(&self, k: usize, side: usize, x: f32, p: &Painter, font: &FontId) -> usize {
        match self.line(k, side) {
            Some(text) => p.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).cursor_from_pos(vec2(x, 0.0)).index.0,
            None => 0,
        }
    }

    /// Lo elegido, de menor a mayor; nada si está vacío.
    fn selection(&self) -> Option<(DPos, DPos)> {
        self.sel.filter(|(a, b)| a != b).map(|(a, b)| (a.min(b), a.max(b)))
    }

    /// El texto de lo elegido: las líneas de ese lado, sin las que no tiene.
    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        let mut lines = Vec::new();
        for k in a.0..=b.0 {
            let Some(text) = self.line(k, self.sel_side) else { continue };
            let s = if k == a.0 { a.1 } else { 0 };
            let e = if k == b.0 { b.1 } else { usize::MAX };
            lines.push(crate::viewsel::chars(text, s, e));
        }
        let out = lines.join("\n");
        (!out.is_empty()).then_some(out)
    }

    fn step(&mut self, delta: isize) {
        if self.blocks.is_empty() {
            return;
        }
        let n = self.blocks.len() as isize;
        self.current = (self.current as isize + delta).rem_euclid(n) as usize;
        self.jump = true;
    }

    /// Dibuja la comparación. Devuelve si se ha pulsado y lo que pide hacer.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, font_size: f32, interactive: bool, keys: bool) -> (bool, Option<Action>) {
        let t = lk.t.clone();
        let s = lk.size;
        let mut action = None;
        let mut rect = rect;
        if let Some(files) = self.files.as_mut() {
            (rect, action) = files.ui(ui, rect, lk);
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        let resp = ui.interact(rect, ui.scope_id().with("diff"), Sense::click_and_drag());

        // ---- la barra ----
        let bar_h = (s * 2.9).round();
        let bar = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + bar_h));
        p.rect_filled(bar, 0.0, t.bg);
        p.hline(bar.x_range(), bar.bottom(), egui::Stroke::new(1.0, t.border));
        let h = (bar_h - 12.0).round();
        let y = bar.top() + 6.0;
        let mut x = bar.left() + 10.0;
        let id = ui.scope_id().with("diff-bar");
        for (label, uni) in [("Lado a lado", false), ("Unificado", true)] {
            let w = text_w(&p, label, ui_font(s)) + 24.0;
            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, h)), id.with(label), label, lk, true, self.unified == uni).clicked() && self.unified != uni {
                self.unified = uni;
                self.layout();
                self.jump = true;
            }
            x += w + 4.0;
        }
        x += 10.0;
        let mut only = self.only_changes;
        let (hit, end) = checkbox(ui, pos2(x, y), h, id.with("only"), "Solo cambios", &mut only, lk);
        if hit {
            self.only_changes = only;
            self.layout();
            self.jump = true;
        }
        x = end + 16.0;
        for (icon, d, key) in [(Icon::Up, -1, "prev"), (Icon::Down, 1, "next")] {
            let r = Rect::from_min_size(pos2(x, y), vec2(h * 1.15, h));
            let rr = ui.interact(r, id.with(key), Sense::click());
            p.rect_filled(r, lk.radius.min(h * 0.5), if rr.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
            draw_icon(&p, Rect::from_center_size(r.center(), vec2(s * 0.9, s * 0.9)), icon, t.fg, t.fg);
            if rr.clicked() {
                self.step(d);
            }
            x += h * 1.15 + 4.0;
        }
        x += 8.0;
        // Revisando: «Aceptar todo» y «Rechazar todo» a la derecha; lo demás, si cabe.
        let mut limit = bar.right() - 10.0;
        if self.review.is_some() {
            for (label, yes, accent) in [("Rechazar todo", false, false), ("Aceptar todo", true, true)] {
                let w = text_w(&p, &tr(label), ui_font(s)) + 24.0;
                limit -= w;
                if button(ui, Rect::from_min_size(pos2(limit, y), vec2(w, h)), id.with(label), label, lk, true, accent).clicked() {
                    self.decide(None, yes);
                    action = Some(Action::ReviewDecided);
                }
                limit -= 6.0;
            }
        }
        let pos = if self.blocks.is_empty() { tr("Son iguales").into_owned() } else { tr(&format!("Cambio {} de {}", self.current + 1, self.blocks.len())).into_owned() };
        if x + text_w(&p, &pos, ui_font(s)) < limit - 10.0 {
            p.text(pos2(x, bar.center().y), Align2::LEFT_CENTER, &pos, ui_font(s), t.muted);
            x += text_w(&p, &pos, ui_font(s)) + 18.0;
            for (text, color) in [(format!("+{}", self.added), t.green), (format!("−{}", self.deleted), t.red), (format!("~{}", self.changed), t.warn)] {
                if x + text_w(&p, &text, ui_bold(s)) > limit - 10.0 {
                    break;
                }
                p.text(pos2(x, bar.center().y), Align2::LEFT_CENTER, &text, ui_bold(s), color);
                x += text_w(&p, &text, ui_bold(s)) + 10.0;
            }
        }
        if self.approximate {
            p.text(pos2(x + 4.0, bar.center().y), Align2::LEFT_CENTER, tr("(aproximada)"), ui_font(s), t.muted);
        }
        if self.review.is_none() {
            let w = text_w(&p, &crate::i18n::tr("Guardar .patch"), ui_font(s)) + 24.0;
            let r = Rect::from_min_size(pos2(bar.right() - 10.0 - w, y), vec2(w, h));
            if r.left() > x + 20.0 && button(ui, r, id.with("patch"), "Guardar .patch", lk, !self.same(), false).clicked() {
                action = Some(Action::SavePatch(self.patch.clone()));
            }
        }

        // ---- las cabeceras ----
        let font = mono(font_size);
        let (cw, lh) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let lh = (lh * 1.18).round();
        let head_h = (s * 2.0).round();
        let head = Rect::from_min_max(pos2(rect.left(), bar.bottom()), pos2(rect.right(), bar.bottom() + head_h));
        let body = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
        let sb = 10.0;
        let digits = self.rows.len().to_string().len().max(3);
        let num_w = (digits as f32 + 1.5) * cw;
        let cols: Vec<Rect> = if self.unified {
            vec![Rect::from_min_max(body.min, pos2(body.right() - sb, body.bottom()))]
        } else {
            let mid = (body.left() + (body.width() - sb) * 0.5).round();
            vec![Rect::from_min_max(body.min, pos2(mid, body.bottom())), Rect::from_min_max(pos2(mid, body.top()), pos2(body.right() - sb, body.bottom()))]
        };
        p.rect_filled(head, 0.0, mix(t.bg, t.surface, 0.5));
        if self.unified {
            let title = format!("{}  >  {}", self.left_name, self.right_name);
            p.text(pos2(head.left() + 12.0, head.center().y), Align2::LEFT_CENTER, title, ui_bold(s), t.fg);
        } else {
            for (c, name, color) in [(cols[0], &self.left_name, t.red), (cols[1], &self.right_name, t.green)] {
                p.circle_filled(pos2(c.left() + 14.0, head.center().y), 4.0, color);
                let name = crate::widgets::elide(&p, name, ui_bold(s), c.width() - 40.0);
                p.text(pos2(c.left() + 26.0, head.center().y), Align2::LEFT_CENTER, name, ui_bold(s), t.fg);
            }
            p.vline(cols[1].left(), Rect::from_min_max(head.min, body.max).y_range(), egui::Stroke::new(1.0, t.border));
        }

        // ---- el desplazamiento ----
        let n = self.disp.len();
        let total = n as f32 * lh;
        let view_h = body.height();
        let max_scroll = (total - view_h + lh * 2.0).max(0.0);
        if interactive && ui.rect_contains_pointer(body) {
            let d = ui.input(|i| i.smooth_scroll_delta());
            self.scroll -= d.y;
            self.left -= d.x;
        }
        let mut want_copy = false;
        if keys {
            ui.input(|i| {
                for ev in &i.events {
                    // Ctrl+C y Ctrl+A: copiar lo elegido y elegirlo todo.
                    if matches!(ev, egui::Event::Copy | egui::Event::Cut) {
                        want_copy = true;
                    }
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                        if *key == Key::A && modifiers.command && !modifiers.shift && !modifiers.alt {
                            self.want_all = true;
                        }
                        if modifiers.ctrl || modifiers.alt {
                            continue;
                        }
                        match key {
                            Key::ArrowDown => self.scroll += lh * 3.0,
                            Key::ArrowUp => self.scroll -= lh * 3.0,
                            Key::ArrowRight => self.left += cw * 8.0,
                            Key::ArrowLeft => self.left -= cw * 8.0,
                            Key::PageDown | Key::Space => self.scroll += view_h * 0.9,
                            Key::PageUp => self.scroll -= view_h * 0.9,
                            Key::Home => self.scroll = 0.0,
                            Key::End => self.scroll = f32::MAX,
                            Key::N | Key::F8 => self.step(1),
                            Key::P | Key::F7 => self.step(-1),
                            Key::Enter if self.stage.is_some() && self.review.is_none() && !self.blocks.is_empty() => action = Some(Action::Git(crate::git::GitOp::Block(self.current))),
                            Key::Enter | Key::Delete if self.review.is_some() => {
                                let cur = self.current;
                                self.decide(Some(cur), *key == Key::Enter);
                                action = Some(Action::ReviewDecided);
                            }
                            _ => {}
                        }
                    }
                }
            });
        }
        if std::mem::take(&mut self.jump) {
            if let Some(row) = self.blocks.get(self.current) {
                self.scroll = *row as f32 * lh - view_h * 0.3;
            }
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll).round();
        let text_w_col = cols[0].width() - num_w * if self.unified { 2.0 } else { 1.0 } - cw * 2.0;
        self.left = self.left.clamp(0.0, (self.max_w + cw * 4.0 - text_w_col).max(0.0)).round();

        // ---- elegir texto con el ratón ----
        // Arrastrar, doble clic (la palabra), triple (la línea) y Mayús+clic
        // (hasta ahí); en la vista lado a lado, cada lado por separado.
        let unified = self.unified;
        let side_x = cols.get(1).map(|c| c.left());
        let side_of = |x: f32| usize::from(side_x.is_some_and(|sx| x >= sx));
        let text_x = |side: usize| if unified { cols[0].left() + num_w * 2.0 + cw * 1.5 } else { cols[side].left() + num_w + cw };
        let (scroll, left) = (self.scroll, self.left);
        let row_of = |y: f32| (((y.clamp(body.top(), body.bottom() - 1.0) - body.top() + scroll) / lh).floor().max(0.0) as usize).min(n.saturating_sub(1));
        let (pressed, down, shift, mouse) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift, i.pointer.latest_pos()));
        let mut started = false;
        if let Some(m) = mouse.filter(|_| interactive && n > 0) {
            let in_text = body.contains(m) && m.x < body.right() - sb;
            if pressed && resp.contains_pointer() && in_text {
                started = true;
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(m);
                let side = side_of(origin.x);
                let k = row_of(origin.y);
                let at = (k, self.col_at(k, side, origin.x - text_x(side) + left, &p, &font));
                self.sel = Some((self.sel.filter(|_| shift && side == self.sel_side).map_or(at, |s| s.0), at));
                self.sel_side = side;
                self.dragging = true;
            }
            if self.dragging && (down || ui.input(|i| i.pointer.primary_released())) {
                let side = self.sel_side;
                let k = row_of(m.y);
                let at = (k, self.col_at(k, side, m.x - text_x(side) + left, &p, &font));
                if let Some(sel) = self.sel.as_mut() {
                    sel.1 = at;
                }
                // Arrastrar fuera de la vista la desplaza.
                if m.y < body.top() {
                    self.scroll = (self.scroll - lh).max(0.0);
                } else if m.y > body.bottom() {
                    self.scroll = (self.scroll + lh).min(max_scroll);
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                ui.ctx().request_repaint();
            } else if !down && in_text && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if (resp.double_clicked() || resp.triple_clicked()) && in_text {
                let side = side_of(m.x);
                let k = row_of(m.y);
                if let Some(text) = self.line(k, side) {
                    let c = self.col_at(k, side, m.x - text_x(side) + left, &p, &font);
                    let (a, b) = if resp.triple_clicked() { (0, text.chars().count()) } else { crate::viewsel::word_range(text, c) };
                    self.sel = Some(((k, a), (k, b)));
                    self.sel_side = side;
                }
            }
            if resp.secondary_clicked() && in_text {
                started = true;
                // Sin nada elegido, «Seleccionar todo» es del lado en que se pulsa.
                if self.selection().is_none() {
                    self.sel_side = side_of(m.x);
                }
                self.context = Some(crate::viewsel::ViewMenu { at: m, copy: self.selected_text(), ..Default::default() });
            }
        }
        if !down {
            self.dragging = false;
        }
        if std::mem::take(&mut self.want_all) && n > 0 {
            let last = self.line(n - 1, self.sel_side).map_or(0, |l| l.chars().count());
            self.sel = Some(((0, 0), (n - 1, last)));
        }
        if want_copy {
            if let Some(text) = self.selected_text() {
                ui.ctx().copy_text(text);
            }
        }
        let (sel, sel_side) = (self.selection(), self.sel_side);
        // Lo elegido de la fila `k` de ese lado: de qué letra a cuál, y si sigue en la de abajo.
        let sel_of = |k: usize, side: usize| -> Option<(usize, usize, bool)> {
            let (a, b) = sel.filter(|(a, b)| side == sel_side && k >= a.0 && k <= b.0)?;
            Some((if k == a.0 { a.1 } else { 0 }, if k == b.0 { b.1 } else { usize::MAX }, k < b.0))
        };
        let sel_col = alpha(t.accent, 0.3);
        let paint_sel = |cp: &Painter, g: &Galley, x0: f32, y: f32, (s, e, tail): (usize, usize, bool)| {
            let end = g.end().index.0;
            let xa = g.pos_from_cursor(CCursor::new(s.min(end))).left();
            let xz = g.pos_from_cursor(CCursor::new(e.min(end))).left() + if tail { cw * 0.6 } else { 0.0 };
            if xz > xa {
                cp.rect_filled(Rect::from_min_max(pos2(x0 + xa, y), pos2(x0 + xz, y + lh)), 0.0, sel_col);
            }
        };

        // ---- las filas ----
        let del_bg = alpha(t.red, if t.light { 0.16 } else { 0.20 });
        let add_bg = alpha(t.green, if t.light { 0.18 } else { 0.20 });
        let del_hi = alpha(t.red, if t.light { 0.38 } else { 0.50 });
        let add_hi = alpha(t.green, if t.light { 0.40 } else { 0.50 });
        let none_bg = mix(t.surface, t.bg, 0.8);
        let first = (self.scroll / lh) as usize;
        let cur_block = self.blocks.get(self.current).copied();
        let job = |text: &str, spans: &[(u32, u32)], hi: Color32, fg: Color32, syn: Option<&[crate::syntax::Span]>| -> LayoutJob {
            let mut job = LayoutJob::default();
            let plain = TextFormat::simple(font.clone(), fg);
            if let Some(syn) = syn.filter(|s| !s.is_empty()) {
                // Con los colores del editor: cada letra con su color y, si cambia, su fondo.
                let mut run = String::new();
                let mut cur: Option<(Color32, bool)> = None;
                for (ci, (b, ch)) in text.char_indices().enumerate() {
                    let col = syn.iter().find(|s| (s.start as usize) <= b && b < s.end as usize).map(|s| s.cls.color(&t)).unwrap_or(fg);
                    let marked = spans.iter().any(|&(a, e)| (a as usize) <= ci && ci < e as usize);
                    if cur.is_some_and(|c| c != (col, marked)) {
                        let (c, m) = cur.unwrap();
                        let mut f = TextFormat::simple(font.clone(), c);
                        if m {
                            f.background = hi;
                        }
                        job.append(&std::mem::take(&mut run), 0.0, f);
                    }
                    cur = Some((col, marked));
                    run.push(ch);
                }
                if let Some((c, m)) = cur {
                    let mut f = TextFormat::simple(font.clone(), c);
                    if m {
                        f.background = hi;
                    }
                    job.append(&run, 0.0, f);
                }
                return job;
            }
            if spans.is_empty() {
                job.append(text, 0.0, plain);
                return job;
            }
            let mut marked = plain.clone();
            marked.background = hi;
            let chars: Vec<char> = text.chars().collect();
            let mut at = 0usize;
            for (a, b) in spans {
                let (a, b) = ((*a as usize).min(chars.len()), (*b as usize).min(chars.len()));
                if a > at {
                    job.append(&chars[at..a].iter().collect::<String>(), 0.0, plain.clone());
                }
                if b > a {
                    job.append(&chars[a..b].iter().collect::<String>(), 0.0, marked.clone());
                }
                at = b.max(at);
            }
            if at < chars.len() {
                job.append(&chars[at..].iter().collect::<String>(), 0.0, plain);
            }
            job
        };
        let mut max_w = self.max_w;
        for k in first..n.min(first + (view_h / lh) as usize + 2) {
            let y = body.top() + k as f32 * lh - self.scroll;
            match &self.disp[k] {
                Disp::Sep(hidden) => {
                    let r = Rect::from_min_max(pos2(body.left(), y), pos2(body.right() - sb, y + lh));
                    p.with_clip_rect(body).rect_filled(r, 0.0, mix(t.surface, t.raised, 0.7));
                    let label = if *hidden == 1 { tr("···  1 línea igual  ···").into_owned() } else { tr(&format!("···  {hidden} líneas iguales  ···")).into_owned() };
                    p.with_clip_rect(body).text(r.center(), Align2::CENTER_CENTER, label, ui_font(s * 0.92), t.muted);
                }
                Disp::Row(idx) => {
                    let new_side = idx & NEW_SIDE != 0;
                    let row = &self.rows[idx & !NEW_SIDE];
                    if cur_block == Some(k) {
                        p.with_clip_rect(body).rect_filled(Rect::from_min_size(pos2(body.left(), y), vec2(3.0, lh)), 0.0, t.accent);
                    }
                    if self.unified {
                        let c = cols[0];
                        let (text, spans, bg, hi, sign, lno, rno) = match (row.kind, new_side) {
                            (Kind::Equal, _) => (&row.l, &[][..], Color32::TRANSPARENT, Color32::TRANSPARENT, " ", row.lno, row.rno),
                            (Kind::Add, _) | (Kind::Mod, true) => (&row.r, &row.rs[..], add_bg, add_hi, "+", 0, row.rno),
                            _ => (&row.l, &row.ls[..], del_bg, del_hi, "−", row.lno, 0),
                        };
                        let cp = p.with_clip_rect(c.intersect(body));
                        cp.rect_filled(Rect::from_min_size(pos2(c.left(), y), vec2(c.width(), lh)), 0.0, bg);
                        for (i, no) in [lno, rno].into_iter().enumerate() {
                            if no > 0 {
                                cp.text(pos2(c.left() + num_w * (i as f32 + 1.0) - cw * 0.5, y + lh * 0.5), Align2::RIGHT_CENTER, no, font.clone(), t.muted);
                            }
                        }
                        let tx = c.left() + num_w * 2.0;
                        cp.text(pos2(tx + cw * 0.5, y + lh * 0.5), Align2::CENTER_CENTER, sign, font.clone(), t.muted);
                        let synl = if lno > 0 { self.lcol.get(lno as usize - 1) } else { self.rcol.get(rno as usize - 1) };
                        let g = cp.layout_job(job(text, spans, hi, t.fg, synl.map(|v| &v[..])));
                        max_w = max_w.max(g.size().x);
                        let tc = Rect::from_min_max(pos2(tx + cw * 1.5, c.top()), c.max).intersect(body);
                        if let Some(part) = sel_of(k, 0) {
                            paint_sel(&p.with_clip_rect(tc), &g, tx + cw * 1.5 - self.left, y, part);
                        }
                        p.with_clip_rect(tc).galley(pos2(tx + cw * 1.5 - self.left, y + (lh - g.size().y) * 0.5), g, t.fg);
                    } else {
                        let sides = [
                            (cols[0], &row.l, &row.ls, row.lno, matches!(row.kind, Kind::Del | Kind::Mod), del_bg, del_hi, row.kind == Kind::Add),
                            (cols[1], &row.r, &row.rs, row.rno, matches!(row.kind, Kind::Add | Kind::Mod), add_bg, add_hi, row.kind == Kind::Del),
                        ];
                        for (side, (c, text, spans, no, tinted, bg, hi, absent)) in sides.into_iter().enumerate() {
                            let cp = p.with_clip_rect(c.intersect(body));
                            let r = Rect::from_min_size(pos2(c.left(), y), vec2(c.width(), lh));
                            if absent {
                                cp.rect_filled(r, 0.0, none_bg);
                                continue;
                            }
                            if tinted {
                                cp.rect_filled(r, 0.0, bg);
                            }
                            cp.text(pos2(c.left() + num_w - cw * 0.5, y + lh * 0.5), Align2::RIGHT_CENTER, no, font.clone(), t.muted);
                            let cols_syn = if side == 0 { &self.lcol } else { &self.rcol };
                            let synl = (no > 0).then(|| cols_syn.get(no as usize - 1)).flatten();
                            let g = cp.layout_job(job(text, spans, hi, t.fg, synl.map(|v| &v[..])));
                            max_w = max_w.max(g.size().x);
                            let tx = c.left() + num_w + cw;
                            let tc = Rect::from_min_max(pos2(tx, c.top()), c.max).intersect(body);
                            if let Some(part) = sel_of(k, side) {
                                paint_sel(&p.with_clip_rect(tc), &g, tx - self.left, y, part);
                            }
                            p.with_clip_rect(tc).galley(pos2(tx - self.left, y + (lh - g.size().y) * 0.5), g, t.fg);
                        }
                    }
                }
            }
        }
        self.max_w = max_w;
        // Revisando: en la primera fila de cada bloque, aceptarlo o rechazarlo
        // (o lo ya decidido, que se puede cambiar pulsándolo).
        if let Some(dec) = self.review.clone() {
            let c = *cols.last().unwrap();
            let bh = (lh * 1.05).round().max(s * 1.5);
            let mut hit = None;
            for (k, &row) in self.blocks.iter().enumerate() {
                let y = body.top() + row as f32 * lh - self.scroll;
                if y + bh < body.top() || y > body.bottom() {
                    continue;
                }
                // Lo rechazado se ve apagado.
                if dec.get(k).copied().flatten() == Some(false) {
                    let mut j = row;
                    while j < n && !matches!(self.disp[j], Disp::Sep(_)) && self.blocks.get(k + 1) != Some(&j) && self.disp_kind(j) != Some(Kind::Equal) {
                        j += 1;
                    }
                    let r = Rect::from_min_max(pos2(body.left(), y), pos2(body.right() - sb, body.top() + j as f32 * lh - self.scroll));
                    p.with_clip_rect(body).rect_filled(r, 0.0, alpha(t.surface, 0.6));
                }
                // ✓ y ✗ pequeños a la derecha (lo decidido, uno solo, que se
                // puede pulsar para volver a decidirlo).
                let cur = dec.get(k).copied().flatten();
                let btns: Vec<(Icon, Option<bool>, &str)> = match cur {
                    None if self.review_parts => vec![(Icon::Close, Some(false), "Rechazar este cambio (Supr)"), (Icon::Check, Some(true), "Aceptar este cambio (Intro)")],
                    None => vec![],
                    Some(true) => vec![(Icon::Check, None, "Aceptado: pulsa para volver a decidirlo")],
                    Some(false) => vec![(Icon::Close, None, "Rechazado: pulsa para volver a decidirlo")],
                };
                let mut bx = c.right() - 6.0;
                for (icon, yes, tip) in btns {
                    let r = Rect::from_min_size(pos2(bx - bh * 1.2, y + 1.0), vec2(bh * 1.2, bh - 2.0));
                    bx -= bh * 1.2 + 3.0;
                    if r.top() < body.top() || r.bottom() > body.bottom() {
                        continue;
                    }
                    let rr = ui.interact(r, id.with(("rev", k, tip)), Sense::click());
                    let good = yes.unwrap_or(cur == Some(true));
                    let (fill, fg) = match (yes, good) {
                        (Some(true), _) => (if rr.hovered() { mix(t.green, t.fg, 0.15) } else { t.green }, t.bg),
                        (Some(false), _) => (if rr.hovered() { mix(t.red, t.fg, 0.15) } else { t.red }, t.bg),
                        (None, true) => (mix(t.surface, t.green, 0.35), t.green),
                        (None, false) => (mix(t.surface, t.red, 0.35), t.red),
                    };
                    p.rect_filled(r, 4.0, fill);
                    draw_icon(&p, Rect::from_center_size(r.center(), vec2(bh * 0.5, bh * 0.5)), icon, fg, fg);
                    if rr.clicked() {
                        hit = Some((k, yes));
                    }
                    rr.on_hover_text(tr(tip));
                }
            }
            if let Some((k, yes)) = hit {
                match yes {
                    Some(y) => self.decide(Some(k), y),
                    // Volver a decidirlo.
                    None if self.review_parts => {
                        if let Some(r) = self.review.as_mut() {
                            r[k] = None;
                        }
                        self.current = k;
                    }
                    None => {}
                }
                if yes.is_some() {
                    action = Some(Action::ReviewDecided);
                }
            }
        }
        // De un fichero de git: un botón en cada bloque para prepararlo o quitarlo.
        if let Some(st) = self.stage.as_ref().filter(|_| self.review.is_none()) {
            let right = cols.last().map_or(body.right(), |c| c.right()) - 6.0;
            let bh = (lh * 1.05).round().max(s * 1.5);
            let (icon, color, tip) = if st.staged { (Icon::Undo, t.red, "Quitar este cambio del commit (Intro)") } else { (Icon::Plus, t.green, "Preparar este cambio para el commit (Intro)") };
            for (k, &row) in self.blocks.iter().enumerate() {
                let y = body.top() + row as f32 * lh - self.scroll;
                let r = Rect::from_min_size(pos2(right - bh * 1.2, y + 1.0), vec2(bh * 1.2, bh - 2.0));
                if r.top() < body.top() || r.bottom() > body.bottom() {
                    continue;
                }
                let rr = ui.interact(r, id.with(("stage", k)), Sense::click());
                p.rect_filled(r, 4.0, if rr.hovered() { mix(color, t.fg, 0.15) } else { color });
                draw_icon(&p, Rect::from_center_size(r.center(), vec2(bh * 0.5, bh * 0.5)), icon, t.bg, t.bg);
                if rr.clicked() {
                    action = Some(Action::Git(crate::git::GitOp::Block(k)));
                }
                rr.on_hover_text(tr(tip));
            }
        }
        if self.same() && n == 0 {
            p.text(body.center(), Align2::CENTER_CENTER, tr("Los dos textos están vacíos"), ui_font(s), t.muted);
        }

        // ---- la barra de desplazamiento, con los cambios marcados ----
        let track = Rect::from_min_max(pos2(body.right() - sb, body.top()), body.max);
        let sp = ui.painter_at(track);
        sp.rect_filled(track, 0.0, t.surface);
        if n > 0 {
            for (k, d) in self.disp.iter().enumerate() {
                if let Disp::Row(idx) = d {
                    let color = match (self.rows[idx & !NEW_SIDE].kind, idx & NEW_SIDE != 0) {
                        (Kind::Equal, _) => continue,
                        (Kind::Add, _) | (Kind::Mod, true) => t.green,
                        (Kind::Del, _) => t.red,
                        (Kind::Mod, false) => t.warn,
                    };
                    let yy = track.top() + view_h * k as f32 / n as f32;
                    sp.rect_filled(Rect::from_min_size(pos2(track.right() - 4.0, yy), vec2(4.0, (view_h / n as f32).max(2.0))), 0.0, color);
                }
            }
        }
        if max_scroll > 0.0 {
            let th = (view_h * view_h / (total + lh * 2.0)).max(28.0).min(view_h);
            let span = (view_h - th).max(1.0);
            let r = ui.interact(track, ui.scope_id().with("diff-sb"), Sense::click_and_drag());
            if r.dragged() {
                self.scroll = (self.scroll + r.drag_delta().y * max_scroll / span).clamp(0.0, max_scroll);
            } else if r.clicked() {
                if let Some(pp) = r.interact_pointer_pos() {
                    self.scroll = ((pp.y - track.top() - th * 0.5) / span * max_scroll).clamp(0.0, max_scroll);
                }
            }
            let thumb = Rect::from_min_size(pos2(track.left() + 1.0, track.top() + span * self.scroll / max_scroll), vec2(sb - 6.0, th));
            sp.rect_filled(thumb, 3.0, if r.hovered() || r.dragged() { t.muted } else { t.border });
        }
        (resp.clicked() || started, action)
    }
}

/// En la vista unificada, una línea cambiada sale dos veces: esta marca la nueva.
const NEW_SIDE: usize = 1 << (usize::BITS - 1);

impl App {
    /// Abre una pestaña que compara dos textos.
    pub fn open_diff(&mut self, left_name: &str, left: &str, right_name: &str, right: &str) {
        let mut view = DiffView::new(left_name, left, right_name, right);
        // Los colores del editor: la sintaxis del fichero que se ve, o la del nombre.
        let file = left_name.split(" (").next().unwrap_or(left_name);
        let plain = self.syn.detect("", "");
        let mut syntax = self.syn.detect(file, left.lines().next().unwrap_or(""));
        if syntax == plain {
            if let Some(d) = self.doc().filter(|d| !d.is_media() && d.diff.is_none()) {
                syntax = d.syn.syntax;
            }
        }
        view.colorize(&self.syn, syntax, left, right);
        self.new_doc();
        if let Some(d) = self.docs.last_mut() {
            d.name = format!("{left_name} vs {right_name}");
            d.diff = Some(Box::new(view));
            d.temp = true;
        }
        self.untitled -= 1;
        self.focus = Focus::Editor;
    }

    /// Con qué comparar el fichero que se ve.
    pub fn compare_menu(&mut self) {
        let Some(doc) = self.doc().filter(|d| !d.is_media()) else {
            self.say("Abre primero el texto que quieres comparar", true);
            return;
        };
        let mut items: Vec<(String, Action)> = Vec::new();
        if doc.path.is_some() && doc.buf.dirty() {
            items.push(("Con lo guardado en el disco".into(), Action::CompareWith(Compare::Saved)));
        }
        for d in self.docs.iter().filter(|d| d.id != doc.id && !d.is_media()) {
            items.push((format!("Con la pestaña «{}»", d.name), Action::CompareWith(Compare::Tab(d.id))));
        }
        items.push(("Con un fichero…".into(), Action::CompareWith(Compare::File)));
        items.push(("Con el portapapeles".into(), Action::CompareWith(Compare::Clipboard)));
        self.dialog = Some(Dialog::picker(&format!("Comparar «{}»", doc.name), items));
    }

    pub fn compare_with(&mut self, with: Compare) {
        let Some(doc) = self.doc().filter(|d| !d.is_media()) else { return };
        let (name, text) = (doc.name.clone(), doc.buf.text());
        match with {
            Compare::Saved => {
                let Some(path) = doc.path.clone() else { return };
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        // Como al abrirlo: lo que no es UTF-8 se lee como Latin-1.
                        let disk = String::from_utf8(bytes).unwrap_or_else(|e| e.as_bytes().iter().map(|&b| b as char).collect());
                        self.open_diff(&format!("{name} ({})", tr("en disco")), &disk, &name, &text)
                    }
                    Err(e) => self.say(format!("No se pudo leer {}: {e}", path.display()), true),
                }
            }
            Compare::Tab(id) => {
                if let Some(other) = self.docs.iter().find(|d| d.id == id) {
                    let (on, ot) = (other.name.clone(), other.buf.text());
                    self.open_diff(&name, &text, &on, &ot);
                }
            }
            Compare::File => {
                self.compare_pending = Some((name, text));
                self.open_file_dialog(crate::dialogs::FileMode::OpenFile);
            }
            Compare::Clipboard => {
                let clip = crate::sys::clip_text();
                match clip {
                    Some(c) if !c.is_empty() => self.open_diff(&name, &text, &tr("portapapeles"), &c),
                    _ => self.say("El portapapeles está vacío", true),
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Compare {
    Saved,
    Tab(u64),
    File,
    Clipboard,
}

/// Un lado de una comparación elegida a mano (como en DiffCompare: se elige
/// uno, y luego «Comparar con…» el otro): una pestaña o un fichero.
#[derive(Clone, Debug, PartialEq)]
pub enum Side {
    Tab(u64),
    File(std::path::PathBuf),
}

impl App {
    fn side_text(&self, s: &Side) -> Option<(String, String)> {
        match s {
            Side::Tab(id) => self.docs.iter().find(|d| d.id == *id).filter(|d| !d.is_media()).map(|d| (d.name.clone(), d.buf.text())),
            Side::File(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                std::fs::read(p).ok().map(|b| (name, String::from_utf8_lossy(&b).into_owned()))
            }
        }
    }

    /// Dos carpetas: qué ficheros cambian y cuáles están solo en una. Elegir
    /// uno que cambia lo abre en el comparador; uno que está solo a un lado, lo abre.
    pub fn compare_dirs(&mut self, a: &Path, b: &Path) {
        use crate::i18n::tr;
        let (la, lb) = (dir_files(a), dir_files(b));
        let (an, bn) = (a.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let r = dir_diff(a, &la, b, &lb);
        if r.changed.is_empty() && r.left.is_empty() && r.right.is_empty() {
            self.say(format!("{} ({} {})", tr("Las carpetas son iguales"), r.same, tr("ficheros")), false);
            return;
        }
        let mut items = Vec::new();
        for rel in &r.changed {
            items.push((format!("{}\t{}", rel.display(), tr("cambia")), Action::CompareSides(Side::File(a.join(rel)), Side::File(b.join(rel)))));
        }
        for rel in &r.left {
            items.push((format!("{}\t{} {an}", rel.display(), tr("solo en")), Action::OpenPath(a.join(rel))));
        }
        for rel in &r.right {
            items.push((format!("{}\t{} {bn}", rel.display(), tr("solo en")), Action::OpenPath(b.join(rel))));
        }
        self.say(
            format!("{} {} · {} {} {an} · {} {} {bn} · {} {}", r.changed.len(), tr("cambian"), r.left.len(), tr("solo en"), r.right.len(), tr("solo en"), r.same, tr("iguales")),
            false,
        );
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&format!("{an} · {bn}"), items));
    }

    pub fn side_name(&self, s: &Side) -> String {
        match s {
            Side::Tab(id) => self.docs.iter().find(|d| d.id == *id).map(|d| d.name.clone()).unwrap_or_default(),
            Side::File(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    /// Los dos puntos del menú: «Elegir para comparar» y, si hay uno elegido, «Comparar con «X»».
    pub fn compare_items(&self, me: Side) -> Vec<crate::dialogs::MenuItem> {
        use crate::dialogs::MenuItem;
        let mut v = vec![];
        let is_dir = |s: &Side| matches!(s, Side::File(p) if p.is_dir());
        if let Some(first) = self.compare_pick.as_ref().filter(|f| **f != me && is_dir(f) == is_dir(&me)) {
            let label = crate::i18n::tr("Comparar con «{}»").replace("{}", &self.side_name(first));
            v.push(MenuItem::new(&label, "", Action::CompareSides(first.clone(), me.clone())));
        }
        v.push(MenuItem::new("Elegir para comparar", "", Action::PickCompare(me)));
        v
    }

    pub fn compare_sides(&mut self, a: Side, b: Side) {
        let dir = |s: &Side| matches!(s, Side::File(p) if p.is_dir());
        if dir(&a) || dir(&b) {
            match (a, b) {
                (Side::File(x), Side::File(y)) if x.is_dir() && y.is_dir() => {
                    self.compare_pick = None;
                    self.compare_dirs(&x, &y);
                }
                _ => self.say(crate::i18n::tr("Una carpeta solo se compara con otra carpeta").into_owned(), true),
            }
            return;
        }
        match (self.side_text(&a), self.side_text(&b)) {
            (Some((an, at)), Some((bn, bt))) => {
                self.compare_pick = None;
                self.open_diff(&an, &at, &bn, &bt);
            }
            _ => self.say("No se pudo leer uno de los dos para comparar", true),
        }
    }
}

/// Las carpetas que no se miran al comparar.
const SKIP_DIRS: &[&str] = &[".git", ".hg", ".svn", "target", "node_modules", "__pycache__", ".venv", ".cache"];

/// Los ficheros de una carpeta (rutas relativas, ordenadas), sin las de arriba.
fn dir_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref()) {
                    stack.push(p);
                }
            } else if ft.is_file() {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_path_buf());
                }
            }
            if out.len() > 50_000 {
                break;
            }
        }
    }
    out.sort();
    out
}

#[derive(Debug, Default, PartialEq)]
struct DirDiff {
    changed: Vec<PathBuf>,
    left: Vec<PathBuf>,
    right: Vec<PathBuf>,
    same: usize,
}

fn same_file(x: &Path, y: &Path) -> bool {
    let (Ok(mx), Ok(my)) = (std::fs::metadata(x), std::fs::metadata(y)) else { return false };
    mx.len() == my.len() && std::fs::read(x).ok() == std::fs::read(y).ok()
}

fn dir_diff(a: &Path, la: &[PathBuf], b: &Path, lb: &[PathBuf]) -> DirDiff {
    let mut r = DirDiff::default();
    let (mut i, mut j) = (0, 0);
    while i < la.len() || j < lb.len() {
        match (la.get(i), lb.get(j)) {
            (Some(x), Some(y)) if x == y => {
                if same_file(&a.join(x), &b.join(y)) {
                    r.same += 1;
                } else {
                    r.changed.push(x.clone());
                }
                i += 1;
                j += 1;
            }
            (Some(x), Some(y)) if x < y => {
                r.left.push(x.clone());
                i += 1;
            }
            (Some(x), None) => {
                r.left.push(x.clone());
                i += 1;
            }
            (_, Some(y)) => {
                r.right.push(y.clone());
                j += 1;
            }
            (None, None) => break,
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_folders() {
        let base = std::env::temp_dir().join(format!("cid-dirdiff-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        for (d, files) in [(&a, [("x.txt", "1"), ("sub/y.txt", "2"), ("solo-a.txt", "a")]), (&b, [("x.txt", "1"), ("sub/y.txt", "3"), ("solo-b.txt", "b")])] {
            for (f, t) in files {
                std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
                std::fs::write(d.join(f), t).unwrap();
            }
        }
        std::fs::create_dir_all(a.join(".git")).unwrap();
        std::fs::write(a.join(".git/HEAD"), "x").unwrap();
        let r = dir_diff(&a, &dir_files(&a), &b, &dir_files(&b));
        assert_eq!(r, DirDiff { changed: vec![PathBuf::from("sub/y.txt")], left: vec![PathBuf::from("solo-a.txt")], right: vec![PathBuf::from("solo-b.txt")], same: 1 });
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn carriage_returns_and_bom() {
        // Un «\r» suelto (ficheros de Mac antiguos, barras de progreso) no rompe las filas.
        let v = DiffView::new("a", "a\rb\n", "b", "a\nb\nc\n");
        assert_eq!((v.added, v.deleted, v.changed), (1, 0, 0));
        // CRLF y BOM a un lado, LF al otro: solo cuenta la línea que cambia.
        let v = DiffView::new("a", "\u{feff}uno\r\ndos\r\ntres\r\n", "b", "uno\ndos!\ntres\n");
        assert_eq!((v.added, v.deleted, v.changed), (0, 0, 1));
    }

    #[test]
    fn selection_per_side() {
        let mut v = DiffView::new("a", "uno\ndos\ntres\n", "b", "uno\ndos cambiado\ntres\ncuatro\n");
        v.unified = false;
        v.layout();
        // Lado a lado: cada lado da sus líneas; la que solo está en el otro, no.
        assert_eq!((v.line(1, 0), v.line(1, 1)), (Some("dos"), Some("dos cambiado")));
        assert_eq!((v.line(3, 0), v.line(3, 1)), (None, Some("cuatro")));
        v.sel_side = 1;
        v.sel = Some(((3, 3), (1, 4)));
        assert_eq!(v.selected_text().as_deref(), Some("cambiado\ntres\ncua"));
        v.sel_side = 0;
        v.sel = Some(((0, 0), (3, 0)));
        assert_eq!(v.selected_text().as_deref(), Some("uno\ndos\ntres"));
        // Unificado: lo viejo y lo nuevo, uno tras otro; y lo elegido se suelta al cambiar de vista.
        v.unified = true;
        v.layout();
        assert!(v.sel.is_none() && v.sel_side == 0);
        assert_eq!((v.line(1, 0), v.line(2, 0)), (Some("dos"), Some("dos cambiado")));
    }

    #[test]
    fn unificado_si_no_se_ha_elegido_otra_vista() {
        let mut v = DiffView::new("a", "antes\n", "b", "ahora\n");
        assert!(v.unified);
        v.like(None, false);
        assert!(v.unified);

        let mut old = DiffView::new("a", "antes\n", "b", "ahora\n");
        let mut v = DiffView::new("a", "antes\n", "b", "ahora\n");
        old.unified = false;
        v.like(Some(&old), false);
        assert!(!v.unified);
    }

    #[test]
    fn select_with_the_mouse() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = DiffView::new("a", "uno
dos
tres
", "b", "uno
dos cambiado
tres
cuatro
");
        // Aquí se prueban los dos lados.
        v.unified = false;
        v.layout();
        let mut t = 0.0;
        // Un fotograma sin ventana: devuelve lo que se haya mandado al portapapeles.
        let mut run = |v: &mut DiffView, events: Vec<Event>| {
            t += 0.2;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, 13.0, true, true);
            });
            out.textures_delta.clear();
            out.platform_output.commands.into_iter().find_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s),
                _ => None,
            })
        };
        let button = |pos: egui::Pos2, button: PointerButton, pressed: bool| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let ctrl_a = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers { ctrl: true, command: true, ..Default::default() } };
        assert_eq!(run(&mut v, vec![Event::Copy]), None);
        // Ctrl+A y Ctrl+C: el lado nuevo entero.
        run(&mut v, vec![ctrl_a]);
        assert_eq!(run(&mut v, vec![Event::Copy]).as_deref(), Some("uno
dos cambiado
tres
cuatro"));
        // Arrastrar por el lado izquierdo, de la primera fila al final: solo sus líneas.
        let (from, to) = (pos2(5.0, 75.0), pos2(200.0, 590.0));
        run(&mut v, vec![Event::PointerMoved(from)]);
        run(&mut v, vec![button(from, PointerButton::Primary, true)]);
        run(&mut v, vec![Event::PointerMoved(to)]);
        run(&mut v, vec![button(to, PointerButton::Primary, false)]);
        assert_eq!(run(&mut v, vec![Event::Copy]).as_deref(), Some("uno
dos
tres"));
        // El botón derecho: el menú, con lo elegido para copiar.
        run(&mut v, vec![button(to, PointerButton::Secondary, true)]);
        run(&mut v, vec![button(to, PointerButton::Secondary, false)]);
        assert_eq!(v.context.take().and_then(|m| m.copy).as_deref(), Some("uno
dos
tres"));
    }

    #[test]
    fn rows_and_stats() {
        let v = DiffView::new("a", "uno\ndos\ntres\ncuatro\n", "b", "uno\ndos cambiado\ncuatro\ncinco\n");
        assert_eq!((v.added, v.deleted, v.changed), (1, 1, 1), "{:?}", v.rows.iter().map(|r| r.kind).collect::<Vec<_>>());
        let m = v.rows.iter().find(|r| r.kind == Kind::Mod).unwrap();
        assert_eq!((m.l.as_str(), m.r.as_str()), ("dos", "dos cambiado"));
        assert!(!m.rs.is_empty());
        assert!(v.patch.contains("+cinco"));
        assert!(DiffView::new("a", "x\n", "b", "x\n").same());
    }
}
