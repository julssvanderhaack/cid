//! Fusionar a tres bandas: cada conflicto de git (`<<<<<<<`, `=======`,
//! `>>>>>>>`) se ve en tres columnas, lo mío, la base (lo que había antes
//! de que las dos ramas se separaran) y lo suyo; se elige qué queda en cada
//! uno y se aplica todo al fichero de una vez (se puede deshacer).

use crate::app::App;
use crate::i18n::tr;
use crate::theme::alpha;
use crate::widgets::{button, elide, mono, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Stroke, StrokeKind, Ui};

/// Qué se queda de un conflicto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Ours,
    Theirs,
    Both,
    TheirsFirst,
    Base,
    /// Lo que ha escrito la IA juntando los dos (en `MergeView::ai`).
    Ai,
}

#[derive(Clone, Debug)]
pub enum Seg {
    /// Líneas sin conflicto, cada una con su salto de línea.
    Text(Vec<String>),
    Conflict {
        /// Las líneas de las marcas, para dejarlas como estaban si no se elige.
        marks: [String; 3],
        ours: Vec<String>,
        base: Option<Vec<String>>,
        theirs: Vec<String>,
        pick: Option<Pick>,
        /// En qué línea del fichero empieza.
        line: usize,
    },
}

#[derive(Default)]
pub struct MergeView {
    pub doc: u64,
    pub name: String,
    pub segs: Vec<Seg>,
    pub scroll: f32,
    /// Los nombres de las dos ramas (lo que dicen las marcas).
    pub labels: (String, String),
    /// Lo que propone la IA para cada conflicto, y lo que se le está pidiendo.
    pub ai: std::collections::HashMap<usize, String>,
    pub jobs: std::collections::HashMap<usize, crate::ai::Job>,
}

/// Parte el texto en trozos sin conflicto y conflictos. `base`: el fichero
/// del antepasado común (`git show :1:fichero`), si no viene en las marcas.
pub fn parse(text: &str, base: Option<&str>) -> Vec<Seg> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut segs = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if l.starts_with("<<<<<<<") {
            // Hasta su «>>>>>>>»; si no lo hay, no es un conflicto.
            let mut mid = None;
            let mut bar = None;
            let mut end = None;
            for (j, x) in lines.iter().enumerate().skip(i + 1) {
                if x.starts_with("|||||||") && mid.is_none() && bar.is_none() {
                    bar = Some(j);
                } else if x.starts_with("=======") && mid.is_none() {
                    mid = Some(j);
                } else if x.starts_with(">>>>>>>") && mid.is_some() {
                    end = Some(j);
                    break;
                } else if x.starts_with("<<<<<<<") {
                    break;
                }
            }
            if let (Some(m), Some(e)) = (mid, end) {
                if !plain.is_empty() {
                    segs.push(Seg::Text(std::mem::take(&mut plain)));
                }
                let own = |a: usize, b: usize| lines[a..b].iter().map(|s| s.to_string()).collect::<Vec<_>>();
                let ours_end = bar.unwrap_or(m);
                segs.push(Seg::Conflict {
                    marks: [l.to_string(), lines[m].to_string(), lines[e].to_string()],
                    ours: own(i + 1, ours_end),
                    base: bar.map(|b| own(b + 1, m)),
                    theirs: own(m + 1, e),
                    pick: None,
                    line: i,
                });
                i = e + 1;
                continue;
            }
        }
        plain.push(l.to_string());
        i += 1;
    }
    if !plain.is_empty() {
        segs.push(Seg::Text(plain));
    }
    if let Some(base) = base {
        fill_base(&mut segs, base);
    }
    segs
}

/// La base de cada conflicto, buscando en el antepasado común lo que lo rodea.
fn fill_base(segs: &mut [Seg], base: &str) {
    let blines: Vec<String> = base.split_inclusive('\n').map(|s| s.to_string()).collect();
    let mut cursor = 0usize;
    let n = segs.len();
    for k in 0..n {
        let before: Vec<String> = match k.checked_sub(1).map(|p| &segs[p]) {
            Some(Seg::Text(t)) => t.iter().rev().take(2).rev().cloned().collect(),
            _ => vec![],
        };
        let after: Vec<String> = match segs.get(k + 1) {
            Some(Seg::Text(t)) => t.iter().take(2).cloned().collect(),
            _ => vec![],
        };
        let Seg::Conflict { base: b, .. } = &mut segs[k] else { continue };
        if b.is_some() {
            continue;
        }
        let find = |from: usize, pat: &[String]| -> Option<usize> {
            if pat.is_empty() {
                return Some(from);
            }
            (from..=blines.len().saturating_sub(pat.len())).find(|&s| blines[s..s + pat.len()] == *pat)
        };
        let start = if before.is_empty() { Some(cursor) } else { find(cursor, &before).map(|s| s + before.len()) };
        let Some(start) = start else { continue };
        let stop = if after.is_empty() { Some(blines.len()) } else { find(start, &after) };
        let Some(stop) = stop else { continue };
        *b = Some(blines[start..stop].to_vec());
        cursor = stop;
    }
}

/// Lo que se le pide a la IA para juntar los dos lados de un conflicto.
fn ai_prompt(mv: &MergeView, si: usize, room: usize) -> String {
    let Some(Seg::Conflict { ours, base, theirs, .. }) = mv.segs.get(si) else { return String::new() };
    let near = |k: Option<usize>, last: bool| match k.and_then(|k| mv.segs.get(k)) {
        Some(Seg::Text(t)) if last => t[t.len().saturating_sub(25)..].concat(),
        Some(Seg::Text(t)) => t[..t.len().min(25)].concat(),
        _ => String::new(),
    };
    let base = base.as_ref().map(|b| format!("<BASE>\n{}</BASE>\n", b.concat())).unwrap_or_default();
    let text = format!(
        "<ANTES>\n{}</ANTES>\n{base}<MIO rama=\"{}\">\n{}</MIO>\n<SUYO rama=\"{}\">\n{}</SUYO>\n<DESPUES>\n{}</DESPUES>\n",
        near(si.checked_sub(1), true),
        mv.labels.0,
        ours.concat(),
        mv.labels.1,
        theirs.concat(),
        near(Some(si + 1), false)
    );
    format!(
        "Resuelve este conflicto de git en {}. BASE es lo que había antes; MIO y SUYO, lo que ha hecho cada rama. Junta lo que quería cada una, sin perder nada de ninguna; \
         si de verdad se contradicen, quédate con lo que encaje con lo de alrededor. Contesta SOLO con las líneas que van en el sitio del conflicto (sin lo de antes ni lo de después, sin marcas), en un bloque ```.\n\n{}",
        mv.name,
        crate::ai::cut_to(&text, room.saturating_sub(1_000))
    )
}

impl MergeView {
    pub fn conflicts(&self) -> (usize, usize) {
        let all = self.segs.iter().filter(|s| matches!(s, Seg::Conflict { .. })).count();
        let done = self.segs.iter().filter(|s| matches!(s, Seg::Conflict { pick: Some(_), .. })).count();
        (done, all)
    }

    /// El texto que queda: lo elegido, y los conflictos sin elegir como estaban.
    pub fn result(&self) -> String {
        let mut out = String::new();
        for (si, s) in self.segs.iter().enumerate() {
            match s {
                Seg::Text(t) => t.iter().for_each(|l| out.push_str(l)),
                Seg::Conflict { marks, ours, base, theirs, pick, .. } => {
                    let join = |v: &[String]| v.concat();
                    match pick {
                        Some(Pick::Ours) => out.push_str(&join(ours)),
                        Some(Pick::Theirs) => out.push_str(&join(theirs)),
                        Some(Pick::Both) => {
                            out.push_str(&join(ours));
                            out.push_str(&join(theirs));
                        }
                        Some(Pick::TheirsFirst) => {
                            out.push_str(&join(theirs));
                            out.push_str(&join(ours));
                        }
                        Some(Pick::Base) => out.push_str(&join(base.as_deref().unwrap_or(&[]))),
                        Some(Pick::Ai) => out.push_str(self.ai.get(&si).map(String::as_str).unwrap_or("")),
                        None => {
                            out.push_str(&marks[0]);
                            out.push_str(&join(ours));
                            out.push_str(&marks[1]);
                            out.push_str(&join(theirs));
                            out.push_str(&marks[2]);
                        }
                    }
                }
            }
        }
        out
    }
}

impl App {
    /// Abre la fusión del fichero activo.
    pub fn open_merge(&mut self) {
        let Some(doc) = self.doc() else { return };
        let text = doc.buf.text();
        if !text.contains("<<<<<<<") {
            self.say("Este fichero no tiene conflictos", false);
            return;
        }
        let (id, name) = (doc.id, doc.name.clone());
        let base = match (self.git.repo.clone(), self.git_rel()) {
            (Some(repo), Some(rel)) => crate::git::git(&repo, &["show", &format!(":1:{rel}")]).ok(),
            _ => None,
        };
        let segs = parse(&text, base.as_deref());
        let mut labels = (tr("Lo mío").into_owned(), tr("Lo suyo").into_owned());
        if let Some(Seg::Conflict { marks, .. }) = segs.iter().find(|s| matches!(s, Seg::Conflict { .. })) {
            let tail = |m: &str| m.trim_end().get(8..).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            if let Some(a) = tail(&marks[0]) {
                labels.0 = format!("{} ({a})", labels.0);
            }
            if let Some(b) = tail(&marks[2]) {
                labels.1 = format!("{} ({b})", labels.1);
            }
        }
        self.dialog = Some(crate::dialogs::Dialog::Merge(Box::new(MergeView { doc: id, name, segs, scroll: 0.0, labels, ..Default::default() })));
    }

    /// Lo aplica al documento (un solo paso de deshacer).
    fn apply_merge(&mut self, mv: &MergeView) {
        let text = mv.result();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == mv.doc) else { return };
        let n = d.buf.len_chars();
        let caret = d.caret;
        d.replace_range(0, n, &text);
        d.set_caret(caret.min(d.buf.len_chars()), false);
        let (done, all) = mv.conflicts();
        if done == all {
            self.say(tr("Conflictos resueltos; Ctrl+Z lo deshace"), false);
        } else {
            self.say(format!("{} {} {all} · {}", done, tr("de"), tr("quedan los demás como estaban")), false);
        }
    }

    /// El diálogo; devuelve si hay que cerrarlo.
    pub fn merge_ui(&mut self, ui: &mut Ui, full: Rect, mv: &mut MergeView, lk: &Look, id: Id, bh: f32) -> bool {
        let t = lk.t.clone();
        let s = lk.size;
        let size = vec2(full.width() - 60.0, full.height() - 60.0);
        let rect = crate::dialogs::dialog_frame(ui, full, size, lk, id, "");
        let p = ui.painter().clone();
        let (done, all) = mv.conflicts();
        p.text(rect.min + vec2(26.0, 22.0), Align2::LEFT_TOP, format!("{} {}", tr("Fusionar"), mv.name), ui_bold(s * 1.15), t.fg);
        p.text(
            pos2(rect.right() - 26.0, rect.top() + 24.0),
            Align2::RIGHT_TOP,
            format!("{done} {} {all} {}", tr("de"), tr("conflictos resueltos")),
            ui_font(s),
            if done == all { t.green } else { t.muted },
        );
        // Las cabeceras de las tres columnas.
        let left = rect.left() + 20.0;
        let right = rect.right() - 20.0;
        let gap = 10.0;
        let col_w = (right - left - gap * 2.0) / 3.0;
        let head_y = rect.top() + 62.0;
        let heads = [mv.labels.0.as_str(), "Base", mv.labels.1.as_str()];
        let tints = [t.green, t.muted, t.blue];
        for (k, h) in heads.iter().enumerate() {
            let x = left + k as f32 * (col_w + gap);
            p.circle_filled(pos2(x + 6.0, head_y + 9.0), 4.0, tints[k]);
            p.text(pos2(x + 16.0, head_y + 9.0), Align2::LEFT_CENTER, elide(&p, &tr(h), ui_bold(s), col_w - 20.0), ui_bold(s), t.fg);
        }
        let list = Rect::from_min_max(pos2(left, head_y + 26.0), pos2(right, rect.bottom() - bh - 30.0));
        let lh = (s * 1.45).round();
        let font = mono(s * 0.92);
        let max_rows = 12usize;
        // La altura de cada conflicto.
        // Con la IA elegida, en la columna del medio va lo suyo.
        let ai_lines: std::collections::HashMap<usize, usize> = mv.ai.iter().map(|(k, t)| (*k, t.lines().count())).collect();
        let card_h = |si: usize, seg: &Seg| -> f32 {
            match seg {
                Seg::Conflict { ours, base, theirs, .. } => {
                    let mid = ai_lines.get(&si).copied().unwrap_or(0).max(base.as_ref().map(|b| b.len()).unwrap_or(1));
                    let rows = ours.len().max(theirs.len()).max(mid).clamp(1, max_rows);
                    30.0 + rows as f32 * lh + 12.0 + bh + 16.0
                }
                Seg::Text(_) => 0.0,
            }
        };
        let total: f32 = mv.segs.iter().enumerate().map(|(i, s)| card_h(i, s)).sum::<f32>() + 10.0;
        if ui.rect_contains_pointer(list) {
            mv.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        mv.scroll = mv.scroll.clamp(0.0, (total - list.height()).max(0.0));
        let lp = p.with_clip_rect(list);
        let mut y = list.top() - mv.scroll;
        let mut picked: Option<(usize, Pick)> = None;
        let mut ask_ai: Option<usize> = None;
        let mut n = 0;
        for (si, seg) in mv.segs.iter().enumerate() {
            let h = card_h(si, seg);
            let Seg::Conflict { ours, base, theirs, pick, line, .. } = seg else { continue };
            n += 1;
            let card = Rect::from_min_size(pos2(left, y), vec2(right - left, h - 10.0));
            y += h;
            if !card.intersects(list) {
                continue;
            }
            lp.rect_filled(card, lk.radius, t.bg);
            lp.rect_stroke(card, lk.radius, Stroke::new(1.0, if pick.is_some() { alpha(t.green, 0.6) } else { t.border }), StrokeKind::Inside);
            let state = match pick {
                None => tr("sin resolver").into_owned(),
                Some(Pick::Ours) => tr("queda lo mío").into_owned(),
                Some(Pick::Theirs) => tr("queda lo suyo").into_owned(),
                Some(Pick::Both) => tr("quedan los dos").into_owned(),
                Some(Pick::TheirsFirst) => tr("quedan los dos, lo suyo primero").into_owned(),
                Some(Pick::Base) => tr("queda la base").into_owned(),
                Some(Pick::Ai) => tr("queda lo que propone la IA").into_owned(),
            };
            lp.text(
                pos2(card.left() + 12.0, card.top() + 15.0),
                Align2::LEFT_CENTER,
                format!("{} {n} · {} {} · {state}", tr("Conflicto"), tr("línea"), line + 1),
                ui_font(s * 0.9),
                if pick.is_some() { t.green } else { t.muted },
            );
            let on = |k: usize| match pick {
                Some(Pick::Ours) => k == 0,
                Some(Pick::Theirs) => k == 2,
                Some(Pick::Both | Pick::TheirsFirst) => k != 1,
                Some(Pick::Base | Pick::Ai) => k == 1,
                None => false,
            };
            let own = mv.ai.get(&si).filter(|_| *pick == Some(Pick::Ai)).map(|t| t.lines().map(str::to_string).collect::<Vec<_>>());
            let mid = ai_lines.get(&si).copied().unwrap_or(0).max(base.as_ref().map(|b| b.len()).unwrap_or(1));
            let rows = ours.len().max(theirs.len()).max(mid).clamp(1, max_rows);
            let none = vec![tr("(no se sabe)").into_owned()];
            let cols: [&[String]; 3] = [ours, own.as_deref().or(base.as_deref()).unwrap_or(&none), theirs];
            for (k, lines) in cols.iter().enumerate() {
                let x = left + k as f32 * (col_w + gap);
                let box_r = Rect::from_min_size(pos2(x + 6.0, card.top() + 28.0), vec2(col_w - 12.0, rows as f32 * lh + 8.0));
                let fill = if on(k) { alpha(tints[k], 0.16) } else { alpha(t.raised, 0.6) };
                lp.rect_filled(box_r, 4.0, fill);
                if on(k) {
                    lp.rect_stroke(box_r, 4.0, Stroke::new(1.5, tints[k]), StrokeKind::Inside);
                }
                let bp = lp.with_clip_rect(box_r.intersect(list));
                for (r, l) in lines.iter().take(rows).enumerate() {
                    let more = r + 1 == rows && lines.len() > rows;
                    let txt = if more {
                        format!("… {} {}", lines.len() - rows + 1, tr("líneas más"))
                    } else {
                        l.trim_end_matches(['\n', '\r']).replace('\t', "    ")
                    };
                    let txt = elide(&bp, &txt, font.clone(), box_r.width() - 14.0);
                    let color = if k == 1 && base.is_none() && own.is_none() { t.muted } else { t.fg };
                    bp.text(pos2(box_r.left() + 7.0, box_r.top() + 4.0 + r as f32 * lh + lh * 0.5), Align2::LEFT_CENTER, txt, font.clone(), color);
                }
            }
            // Los botones.
            let by = card.bottom() - bh - 10.0;
            let mut bx = card.left() + 12.0;
            let opts: Vec<(&str, Pick, bool)> = vec![
                ("Lo mío", Pick::Ours, true),
                ("Lo suyo", Pick::Theirs, true),
                ("Los dos", Pick::Both, true),
                ("Los dos, lo suyo primero", Pick::TheirsFirst, true),
                ("La base", Pick::Base, base.is_some()),
            ];
            for (label, pk, enabled) in opts {
                let w = crate::widgets::text_w(&lp, &tr(label), ui_font(s)) + 26.0;
                let br = Rect::from_min_size(pos2(bx, by), vec2(w, bh));
                if br.intersects(list) && button(ui, br.intersect(list), id.with(("merge-pick", si, label)), label, lk, enabled, *pick == Some(pk)).clicked() {
                    picked = Some((si, pk));
                }
                bx += w + 8.0;
            }
            if self.settings.agent_panel {
                let busy = mv.jobs.contains_key(&si);
                let label = if busy { "La IA lo está pensando…" } else { "Juntarlos con IA" };
                let w = crate::widgets::text_w(&lp, &tr(label), ui_font(s)) + 26.0;
                let br = Rect::from_min_size(pos2(bx, by), vec2(w, bh));
                if br.intersects(list) && button(ui, br.intersect(list), id.with(("merge-ai", si)), label, lk, !busy, *pick == Some(Pick::Ai)).clicked() {
                    if mv.ai.contains_key(&si) {
                        picked = Some((si, Pick::Ai));
                    } else {
                        ask_ai = Some(si);
                    }
                }
            }
        }
        if let Some(si) = ask_ai {
            if let Some(ai) = self.quick_ai_or_say() {
                let ctx = ui.ctx().clone();
                mv.jobs.insert(si, ai.ask(ai_prompt(mv, si, ai.room()), &ctx));
            }
        }
        for si in mv.jobs.keys().copied().collect::<Vec<_>>() {
            let Some(r) = mv.jobs[&si].poll() else { continue };
            mv.jobs.remove(&si);
            match r {
                Ok(t) => {
                    let mut t = crate::ai::code_block(&t);
                    if !t.is_empty() {
                        t.push('\n');
                    }
                    // Con los finales de línea del fichero.
                    if let Some(Seg::Conflict { marks, pick, .. }) = mv.segs.get_mut(si) {
                        if marks[1].ends_with("\r\n") {
                            t = t.replace('\n', "\r\n");
                        }
                        *pick = Some(Pick::Ai);
                    }
                    mv.ai.insert(si, t);
                }
                Err(e) => self.say(e, true),
            }
        }
        if let Some((si, pk)) = picked {
            if let Some(Seg::Conflict { pick, .. }) = mv.segs.get_mut(si) {
                *pick = if *pick == Some(pk) { None } else { Some(pk) };
            }
        }
        // Abajo: todo de una vez, cancelar y aplicar.
        let by = rect.bottom() - bh - 18.0;
        let mut bx = left;
        for (label, pk) in [("Todo lo mío", Pick::Ours), ("Todo lo suyo", Pick::Theirs)] {
            let w = crate::widgets::text_w(&p, &tr(label), ui_font(s)) + 28.0;
            if button(ui, Rect::from_min_size(pos2(bx, by), vec2(w, bh)), id.with(("merge-all", label)), label, lk, true, false).clicked() {
                for seg in mv.segs.iter_mut() {
                    if let Seg::Conflict { pick, .. } = seg {
                        *pick = Some(pk);
                    }
                }
            }
            bx += w + 8.0;
        }
        let apply_r = Rect::from_min_size(pos2(right - 170.0, by), vec2(170.0, bh));
        let cancel_r = Rect::from_min_size(pos2(apply_r.left() - 128.0, by), vec2(120.0, bh));
        if button(ui, cancel_r, id.with("merge-cancel"), "Cancelar", lk, true, false).clicked() {
            return true;
        }
        if button(ui, apply_r, id.with("merge-apply"), "Aplicar al fichero", lk, done > 0, true).clicked() {
            self.apply_merge(mv);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "uno\ndos\n<<<<<<< HEAD\nmío\n=======\nsuyo\n>>>>>>> rama\ntres\n";

    #[test]
    fn parte_y_rehace() {
        let segs = parse(TEXT, Some("uno\ndos\nbase\ntres\n"));
        assert_eq!(segs.len(), 3);
        match &segs[1] {
            Seg::Conflict { ours, base, theirs, line, .. } => {
                assert_eq!(ours, &vec!["mío\n".to_string()]);
                assert_eq!(theirs, &vec!["suyo\n".to_string()]);
                assert_eq!(base.as_deref(), Some(&["base\n".to_string()][..]));
                assert_eq!(*line, 2);
            }
            _ => panic!(),
        }
        let mut mv = MergeView { doc: 1, name: "x".into(), segs, scroll: 0.0, ..Default::default() };
        // Sin elegir, todo queda como estaba.
        assert_eq!(mv.result(), TEXT);
        if let Seg::Conflict { pick, .. } = &mut mv.segs[1] {
            *pick = Some(Pick::TheirsFirst);
        }
        assert_eq!(mv.result(), "uno\ndos\nsuyo\nmío\ntres\n");
        assert_eq!(mv.conflicts(), (1, 1));
    }

    #[test]
    fn base_en_las_marcas() {
        let t = "<<<<<<< HEAD\na\n||||||| base\nb\n=======\nc\n>>>>>>> otra\n";
        let segs = parse(t, None);
        match &segs[0] {
            Seg::Conflict { ours, base, theirs, .. } => {
                assert_eq!(ours.concat(), "a\n");
                assert_eq!(base.as_ref().unwrap().concat(), "b\n");
                assert_eq!(theirs.concat(), "c\n");
            }
            _ => panic!(),
        }
    }
}
