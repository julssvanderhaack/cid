//! El panel Pruebas de la barra lateral: las pruebas unitarias de todo el
//! proyecto, por fichero, con cómo salieron la última vez (sin probar, en
//! marcha, bien o mal). Se ejecutan todas, las de un fichero, una sola o las
//! que fallaron; al pulsar una se va a ella. Las busca testrun.rs.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::theme::mix;
use crate::widgets::{button, draw_icon, elide, field, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, Ui};
use std::path::PathBuf;

/// Cómo salió una prueba: sin probar (`None`), en marcha (`Some(None)`), bien o mal.
type Status = Option<Option<bool>>;

/// La marca de cómo salió: un círculo vacío, uno que gira, ✓ en verde o ✗ en rojo.
fn mark(p: &Painter, c: Pos2, r: f32, st: Status, t: &crate::theme::Theme, time: f64) {
    match st {
        None => {
            p.circle_stroke(c, r, Stroke::new(1.3, t.muted));
        }
        Some(None) => {
            p.circle_stroke(c, r, Stroke::new(1.3, mix(t.bg, t.accent, 0.35)));
            let a = (time * 5.0) as f32;
            let pts: Vec<Pos2> = (0..=10).map(|k| a + k as f32 * 0.16).map(|x| pos2(c.x + r * x.cos(), c.y + r * x.sin())).collect();
            p.line(pts, Stroke::new(2.0, t.accent));
        }
        Some(Some(true)) => {
            p.circle_filled(c, r, t.green);
            let at = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
            p.line(vec![at(-0.5, 0.0), at(-0.12, 0.4), at(0.5, -0.38)], Stroke::new(1.6, Color32::WHITE));
        }
        Some(Some(false)) => {
            p.circle_filled(c, r, t.red);
            let at = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
            p.line_segment([at(-0.4, -0.4), at(0.4, 0.4)], Stroke::new(1.6, Color32::WHITE));
            p.line_segment([at(-0.4, 0.4), at(0.4, -0.4)], Stroke::new(1.6, Color32::WHITE));
        }
    }
}

/// Lo de todo un fichero: en marcha si alguna lo está, mal si alguna falló,
/// bien si todas salieron bien.
fn sum(sts: &[Status]) -> Status {
    if sts.iter().any(|s| *s == Some(None)) {
        Some(None)
    } else if sts.iter().any(|s| *s == Some(Some(false))) {
        Some(Some(false))
    } else if !sts.is_empty() && sts.iter().all(|s| *s == Some(Some(true))) {
        Some(Some(true))
    } else {
        None
    }
}

enum Row {
    File(usize),
    Test(usize, usize),
}

impl App {
    /// Al día: la búsqueda del proyecto y, del fichero activo, lo que tiene ahora.
    fn tests_refresh(&mut self, ctx: &egui::Context) {
        if self.tests.scanned.as_ref() != Some(&self.root) {
            self.rescan_tests(ctx);
        }
        if let Some(rx) = &self.tests.scan_rx {
            if let Ok(v) = rx.try_recv() {
                self.tests.project = v;
                self.tests.scan_rx = None;
            }
        }
        let Some(path) = self.doc().and_then(|d| d.path.clone()).filter(|p| p.starts_with(&self.root)) else { return };
        let items = self.doc_tests();
        let all = self.tests_cache_all();
        let at = self.tests.project.iter().position(|f| f.path == path);
        match (at, items.is_empty()) {
            (Some(i), true) => {
                self.tests.project.remove(i);
            }
            (Some(i), false) => {
                self.tests.project[i].items = items;
                self.tests.project[i].all = all;
            }
            (None, false) => {
                let i = self.tests.project.partition_point(|f| f.path < path);
                self.tests.project.insert(i, crate::testrun::FileTests { path, items, all });
            }
            (None, true) => {}
        }
    }

    pub fn tests_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        self.tests_refresh(ui.ctx());
        let results = |app: &App, f: usize| -> Vec<Status> {
            let ft = &app.tests.project[f];
            ft.items.iter().map(|it| app.tests.results.get(&(ft.path.clone(), it.name.clone())).copied()).collect()
        };
        let all: Vec<Status> = (0..self.tests.project.len()).flat_map(|f| results(self, f)).collect();
        let (ok, bad, running) = (all.iter().filter(|s| **s == Some(Some(true))).count(), all.iter().filter(|s| **s == Some(Some(false))).count(), all.iter().filter(|s| **s == Some(None)).count());
        let what = format!("{} {}", all.len(), tr(if all.len() == 1 { "prueba" } else { "pruebas" }));
        let mut y = self.panel_header(ui, rect, lk, "Pruebas", &what);
        // Los botones: dos filas.
        let bh = (s * 2.1).round();
        let rows: [[(&str, Action, bool); 2]; 2] = [
            [("Ejecutar todas", Action::RunAllTests, !self.tests.project.is_empty()), ("Las que fallaron", Action::RunFailedTests, bad > 0)],
            [("Crear pruebas", Action::NewTests, self.doc().is_some_and(|d| d.path.is_some())), ("Buscar de nuevo", Action::RescanTests, true)],
        ];
        let tips = ["Todas las pruebas del proyecto", "Otra vez las que fallaron la última vez", "Crear las pruebas del fichero activo", "Volver a buscar las pruebas del proyecto"];
        let mut k = 0;
        for row in rows {
            let mut x = rect.left() + 14.0;
            for (label, act, enabled) in row {
                let w = text_w(ui.painter(), &tr(label), ui_bold(s)) + 24.0;
                let r = button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), Id::unique(("tests-btn", label)), label, lk, enabled, false);
                if r.clicked() && enabled {
                    self.actions.push(act);
                }
                r.on_hover_text(tr(tips[k]));
                k += 1;
                x += w + 8.0;
            }
            y += bh + 6.0;
        }
        // Cómo van: bien, mal, sin probar.
        {
            let p = ui.painter();
            let cy = y + s * 0.7;
            let mut x = rect.left() + 16.0;
            let time = ui.input(|i| i.time);
            let untested = all.len() - ok - bad - running;
            for (st, n) in [(Some(Some(true)), ok), (Some(Some(false)), bad), (None, untested), (Some(None), running)] {
                if n == 0 && st == Some(None) {
                    continue;
                }
                mark(p, pos2(x + s * 0.45, cy), s * 0.45, st, &t, time);
                let txt = n.to_string();
                p.text(pos2(x + s * 1.2, cy), Align2::LEFT_CENTER, &txt, ui_font(s), t.fg);
                x += s * 1.2 + text_w(p, &txt, ui_font(s)) + 14.0;
            }
            if running > 0 || self.tests.scan_rx.is_some() {
                ui.ctx().request_repaint();
            }
            y += s * 1.4 + 6.0;
        }
        let fh = (s * 2.4).round();
        field(ui, Rect::from_min_size(pos2(rect.left() + 14.0, y), vec2(rect.width() - 28.0, fh)), Id::unique("tests-filter"), &mut self.tests.filter, "Filtrar…", lk, false);
        y += fh + 8.0;
        // Las filas: cada fichero y, si no está plegado, sus pruebas.
        let filter = self.tests.filter.to_lowercase();
        let mut list_rows = Vec::new();
        for (f, ft) in self.tests.project.iter().enumerate() {
            let tests: Vec<usize> = (0..ft.items.len()).filter(|i| filter.is_empty() || ft.items[*i].name.to_lowercase().contains(&filter)).collect();
            if tests.is_empty() {
                continue;
            }
            list_rows.push(Row::File(f));
            if !self.tests.collapsed.contains(&ft.path) || !filter.is_empty() {
                list_rows.extend(tests.into_iter().map(|i| Row::Test(f, i)));
            }
        }
        let list = Rect::from_min_max(pos2(rect.left(), y), rect.max);
        let row_h = (s * 1.9).round();
        let scroll = self.list_scroll(ui, 4, list, list_rows.len() as f32 * row_h + row_h);
        let p = ui.painter_at(list);
        let time = ui.input(|i| i.time);
        let modal = self.menu.is_some() || self.dialog.is_some();
        let mut act: Option<Action> = None;
        let first = (scroll / row_h) as usize;
        for (k, row) in list_rows.iter().enumerate().skip(first).take((list.height() / row_h) as usize + 2) {
            let r = Rect::from_min_size(pos2(list.left() + 6.0, list.top() + k as f32 * row_h - scroll), vec2(list.width() - 12.0, row_h));
            let id = match row {
                Row::File(f) => Id::unique(("tests-file", *f)),
                Row::Test(f, i) => Id::unique(("tests-row", *f, *i)),
            };
            let resp = ui.interact(r.intersect(list), id, Sense::click());
            let hot = resp.hovered() && !modal;
            if hot {
                p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.6));
            }
            // ▶ a la derecha, con el ratón encima.
            let play = Rect::from_center_size(pos2(r.right() - s * 0.9, r.center().y), vec2(s * 1.3, s * 1.3));
            let over_play = hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| play.contains(m));
            match row {
                Row::File(f) => {
                    let ft = &self.tests.project[*f];
                    let open = !self.tests.collapsed.contains(&ft.path) || !filter.is_empty();
                    draw_icon(&p, Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), vec2(s * 0.7, s * 0.7)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.muted, t.muted);
                    mark(&p, pos2(r.left() + 10.0 + s * 1.2, r.center().y), s * 0.42, sum(&results(self, *f)), &t, time);
                    let rel = ft.path.strip_prefix(&self.root).unwrap_or(&ft.path).to_string_lossy().replace('\\', "/");
                    let x = r.left() + 10.0 + s * 2.0;
                    let label = elide(&p, &rel, ui_bold(s), (play.left() - x - 6.0).max(10.0));
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s), t.fg);
                    if hot {
                        draw_icon(&p, play, Icon::Play, if over_play { t.accent } else { t.muted }, t.muted);
                    } else {
                        p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, ft.items.len().to_string(), ui_font(s * 0.9), t.muted);
                    }
                    if resp.clicked() {
                        act = Some(if over_play { Action::RunTestIn(ft.path.clone(), None) } else { Action::ToggleTestFile(ft.path.clone()) });
                    }
                    if hot {
                        resp.on_hover_text(if over_play { tr("Ejecutar las pruebas de este fichero").into_owned() } else { ft.path.display().to_string() });
                    }
                }
                Row::Test(f, i) => {
                    let ft = &self.tests.project[*f];
                    let it = &ft.items[*i];
                    let st = self.tests.results.get(&(ft.path.clone(), it.name.clone())).copied();
                    let x = r.left() + 10.0 + s * 1.2;
                    mark(&p, pos2(x, r.center().y), s * 0.42, st, &t, time);
                    // En Rust, «modulo::tests::nombre»: basta el nombre.
                    let short = it.name.rsplit("::").next().unwrap_or(&it.name);
                    let num = (it.line + 1).to_string();
                    let nw = text_w(&p, &num, ui_font(s * 0.9));
                    let right = if hot { play.left() - 6.0 } else { r.right() - nw - 14.0 };
                    let color = if st == Some(Some(false)) { t.red } else { t.fg };
                    let label = elide(&p, short, ui_font(s), (right - x - s * 0.9).max(10.0));
                    p.text(pos2(x + s * 0.9, r.center().y), Align2::LEFT_CENTER, label, ui_font(s), color);
                    if hot {
                        draw_icon(&p, play, Icon::Play, if over_play { t.accent } else { t.muted }, t.muted);
                    } else {
                        p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, num, ui_font(s * 0.9), t.muted);
                    }
                    if resp.clicked() {
                        act = Some(if over_play { Action::RunTestIn(ft.path.clone(), Some(it.name.clone())) } else { Action::OpenAt(ft.path.clone(), it.line, 0) });
                    }
                    if hot {
                        resp.on_hover_text(if over_play { tr("Ejecutar esta prueba").into_owned() } else { it.name.clone() });
                    }
                }
            }
        }
        if let Some(a) = act {
            self.actions.push(a);
        }
        if list_rows.is_empty() {
            let msg = if self.tests.scan_rx.is_some() {
                "Buscando las pruebas…"
            } else if self.tests.project.is_empty() {
                "No hay pruebas en el proyecto. «Crear pruebas» hace las del fichero activo (Rust, Python, Go, JavaScript, TypeScript)."
            } else {
                "Nada coincide"
            };
            let galley = p.layout(tr(msg).into_owned(), ui_font(s), t.muted, list.width() - 32.0);
            p.galley(pos2(list.left() + 16.0, list.top() + 6.0), galley, t.muted);
        }
    }

    /// Plegar o desplegar las pruebas de un fichero.
    pub fn toggle_test_file(&mut self, p: PathBuf) {
        if !self.tests.collapsed.remove(&p) {
            self.tests.collapsed.insert(p);
        }
    }
}
