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
    if sts.contains(&Some(None)) {
        Some(None)
    } else if sts.contains(&Some(Some(false))) {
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
    /// La cobertura: el total y cada fichero.
    CovHead,
    CovFile(usize),
}

/// El color de un tanto por ciento de cobertura.
fn pct_color(pct: f32, t: &crate::theme::Theme) -> Color32 {
    if pct >= 80.0 {
        t.green
    } else if pct >= 50.0 {
        t.warn
    } else {
        t.red
    }
}

impl App {
    /// Recoge lo encontrado en el proyecto, si ya está (también sin el panel a
    /// la vista: lo pide el agente).
    pub(crate) fn poll_test_scan(&mut self) {
        if let Some((_, Ok((v, gprs)))) = crate::job::take(&mut self.tests.scan) {
            self.tests.project = v;
            self.tests.gprs = gprs;
            self.coverage.backends = self.find_backends();
        }
    }

    /// Al día: la búsqueda del proyecto y, del fichero activo, lo que tiene ahora.
    fn tests_refresh(&mut self, ctx: &egui::Context) {
        if self.tests.scanned.as_ref() != Some(&self.root) {
            self.rescan_tests(ctx);
        }
        self.poll_test_scan();
        self.coverage_autoload();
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
        // Los botones, en las filas que hagan falta.
        let bh = (s * 2.1).round();
        let buttons: [(&str, Action, bool); 4] = [
            ("Ejecutar todas", Action::RunAllTests, !self.tests.project.is_empty()),
            ("Las que fallaron", Action::RunFailedTests, bad > 0),
            ("Crear pruebas", Action::NewTests, self.doc().is_some_and(|d| d.path.is_some())),
            ("Buscar de nuevo", Action::RescanTests, true),
        ];
        let tips = ["Todas las pruebas del proyecto", "Otra vez las que fallaron la última vez", "Crear las pruebas del fichero activo", "Volver a buscar las pruebas del proyecto"];
        let mut x = rect.left() + 14.0;
        for ((label, act, enabled), tip) in buttons.into_iter().zip(tips) {
            let w = text_w(ui.painter(), &tr(label), ui_bold(s)) + 24.0;
            if x > rect.left() + 14.0 && x + w > rect.right() - 8.0 {
                x = rect.left() + 14.0;
                y += bh + 6.0;
            }
            let r = button(ui, Rect::from_min_size(pos2(x, y), vec2(w, bh)), Id::unique(("tests-btn", label)), label, lk, enabled, false);
            if r.clicked() && enabled {
                self.actions.push(act);
            }
            r.on_hover_text(tr(tip));
            x += w + 8.0;
        }
        y += bh + 6.0;
        // La cobertura: con la herramienta de cada lenguaje (gnatcov en Ada).
        if !self.coverage.backends.is_empty() || !self.coverage.files.is_empty() {
            let x = rect.left() + 14.0;
            let busy = self.coverage.running.is_some();
            let label = "Cobertura";
            let w = text_w(ui.painter(), &tr(label), ui_bold(s)) + 24.0;
            let br = Rect::from_min_size(pos2(x, y), vec2(w, bh));
            let enabled = !busy && !self.coverage.backends.is_empty();
            let r = button(ui, br, Id::unique("tests-cov"), label, lk, enabled, false);
            if r.clicked() && enabled {
                let ctx = ui.ctx().clone();
                self.run_coverage(None, Some(br.left_bottom() + vec2(0.0, 2.0)), &ctx);
            }
            let tools: Vec<String> = self.coverage.backends.iter().map(|b| b.label()).collect();
            r.on_hover_text(format!("{}\n{}", tr("Pasar las pruebas midiendo qué líneas recorren, con:"), tools.join("\n")));
        }
        if self.coverage.backends.iter().any(|b| matches!(b.kind, crate::coverage::Kind::Gnatcov(_))) {
            let x = rect.left() + 14.0 + text_w(ui.painter(), &tr("Cobertura"), ui_bold(s)) + 32.0;
            let level = if self.settings.coverage_level.is_empty() { "stmt+decision".to_string() } else { self.settings.coverage_level.clone() };
            let lw = text_w(ui.painter(), &level, ui_font(s)) + 30.0;
            let lr = Rect::from_min_size(pos2(x, y), vec2(lw, bh));
            let resp = ui.interact(lr, Id::unique("tests-cov-level"), Sense::click());
            let p = ui.painter();
            p.rect_filled(lr, lk.radius.min(6.0), if resp.hovered() { t.raised } else { mix(t.bg, t.raised, 0.5) });
            p.text(pos2(lr.left() + 10.0, lr.center().y), Align2::LEFT_CENTER, &level, ui_font(s), t.fg);
            draw_icon(p, Rect::from_center_size(pos2(lr.right() - 12.0, lr.center().y), vec2(8.0, 8.0)), Icon::ChevronDown, t.muted, t.muted);
            if resp.clicked() {
                self.coverage_level_menu(lr.left_bottom() + vec2(0.0, 2.0));
            }
            resp.on_hover_text(tr("Qué mide gnatcov: instrucciones (stmt), también decisiones, o también condiciones (MC/DC)"));
        }
        if !self.coverage.backends.is_empty() || !self.coverage.files.is_empty() {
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
            if running > 0 || self.tests.scan.is_some() {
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
        if !self.coverage.files.is_empty() {
            list_rows.push(Row::CovHead);
            if !self.coverage.folded {
                for (i, f) in self.coverage.files.iter().enumerate() {
                    if filter.is_empty() || f.path.to_string_lossy().to_lowercase().contains(&filter) {
                        list_rows.push(Row::CovFile(i));
                    }
                }
            }
        }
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
                Row::CovHead => Id::unique("tests-cov-head"),
                Row::CovFile(i) => Id::unique(("tests-cov-file", *i)),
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
                Row::CovHead => {
                    let open = !self.coverage.folded || !filter.is_empty();
                    draw_icon(&p, Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), vec2(s * 0.7, s * 0.7)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.muted, t.muted);
                    let (a, b) = self.coverage.totals();
                    let pct = if b == 0 { 100.0 } else { a as f32 * 100.0 / b as f32 };
                    let x = r.left() + 10.0 + s;
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, tr("Cobertura"), ui_bold(s), t.fg);
                    // El ojo: colorear o no el editor.
                    let eye = if self.coverage.show { t.accent } else { t.muted };
                    draw_icon(&p, play, Icon::Eye, if over_play { t.fg } else { eye }, t.muted);
                    let txt = format!("{pct:.0} %");
                    p.text(pos2(play.left() - 6.0, r.center().y), Align2::RIGHT_CENTER, &txt, ui_bold(s), pct_color(pct, &t));
                    // «HTML»: el informe en el navegador.
                    let tw = crate::widgets::text_w(&p, &txt, ui_bold(s));
                    let hw = crate::widgets::text_w(&p, "HTML", ui_font(s * 0.78)) + 12.0;
                    let html = Rect::from_center_size(pos2(play.left() - 6.0 - tw - 10.0 - hw * 0.5, r.center().y), vec2(hw, s * 1.25));
                    let over_html = hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| html.contains(m));
                    p.rect_stroke(html, 4.0, egui::Stroke::new(1.0, if over_html { t.accent } else { t.border }), egui::StrokeKind::Inside);
                    p.text(html.center(), Align2::CENTER_CENTER, "HTML", ui_font(s * 0.78), if over_html { t.fg } else { t.muted });
                    if resp.clicked() {
                        if over_html {
                            act = Some(Action::OpenCoverageHtml);
                        } else if over_play {
                            act = Some(Action::ToggleCoverage);
                        } else {
                            self.coverage.folded = !self.coverage.folded;
                        }
                    }
                    if hot {
                        let tip = if over_html {
                            format!("{} ({})", tr("Abrir el informe en HTML"), self.coverage_html_path().display())
                        } else if over_play {
                            tr(if self.coverage.show { "Dejar de colorear el editor" } else { "Colorear en el editor lo que cubren las pruebas" }).into_owned()
                        } else {
                            format!("{a} / {b} {}{}", tr("líneas cubiertas"), self.coverage.from.as_ref().map(|f| format!(" · {f}")).unwrap_or_default())
                        };
                        resp.on_hover_text(tip);
                    }
                }
                Row::CovFile(i) => {
                    let f = &self.coverage.files[*i];
                    let pct = f.percent();
                    let rel = f.path.strip_prefix(&self.root).unwrap_or(&f.path).to_string_lossy().replace('\\', "/");
                    let x = r.left() + 10.0 + s;
                    let txt = format!("{pct:.0} %");
                    let tw = text_w(&p, &txt, ui_font(s * 0.9));
                    let label = elide(&p, &rel, ui_font(s), (r.right() - tw - 16.0 - x).max(10.0));
                    p.text(pos2(x, r.center().y - 2.0), Align2::LEFT_CENTER, label, ui_font(s), t.fg);
                    p.text(pos2(r.right() - 8.0, r.center().y - 2.0), Align2::RIGHT_CENTER, &txt, ui_font(s * 0.9), pct_color(pct, &t));
                    // Una barra fina debajo, con lo cubierto.
                    let bar = Rect::from_min_max(pos2(x, r.bottom() - 4.0), pos2(r.right() - 8.0, r.bottom() - 2.0));
                    p.rect_filled(bar, 1.0, mix(t.bg, t.raised, 0.8));
                    p.rect_filled(Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * pct / 100.0, bar.bottom())), 1.0, pct_color(pct, &t));
                    if resp.clicked() {
                        act = Some(Action::OpenAt(f.path.clone(), f.first_gap(), 0));
                    }
                    if hot {
                        resp.on_hover_text(format!("{} / {} {}", f.covered, f.total, tr("líneas cubiertas")));
                    }
                }
                Row::File(f) => {
                    let ft = &self.tests.project[*f];
                    let open = !self.tests.collapsed.contains(&ft.path) || !filter.is_empty();
                    draw_icon(&p, Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), vec2(s * 0.7, s * 0.7)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.muted, t.muted);
                    mark(&p, pos2(r.left() + 10.0 + s * 1.2, r.center().y), s * 0.42, sum(&results(self, *f)), &t, time);
                    let rel = ft.path.strip_prefix(&self.root).unwrap_or(&ft.path).to_string_lossy().replace('\\', "/");
                    let x = r.left() + 10.0 + s * 2.0;
                    let label = elide(&p, &rel, ui_bold(s), (play.left() - s * 1.5 - x - 6.0).max(10.0));
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s), t.fg);
                    // Las que se repiten al guardar, con sus dos flechas.
                    let again = play.translate(vec2(-s * 1.5, 0.0));
                    let on = ft.items.iter().any(|it| self.retest.chosen.contains(&(ft.path.clone(), it.name.clone())));
                    let over_again = hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| again.contains(m));
                    if hot {
                        draw_icon(&p, play, Icon::Play, if over_play { t.accent } else { t.muted }, t.muted);
                    } else {
                        p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, ft.items.len().to_string(), ui_font(s * 0.9), t.muted);
                    }
                    if hot || on {
                        draw_icon(&p, again.shrink(s * 0.15), Icon::Refresh, if on || over_again { t.accent } else { t.muted }, t.muted);
                    }
                    if resp.clicked() {
                        act = Some(if over_again {
                            Action::Retest(ft.path.clone(), None)
                        } else if over_play { Action::RunTestIn(ft.path.clone(), None) } else { Action::ToggleTestFile(ft.path.clone()) });
                    }
                    if hot {
                        resp.on_hover_text(if over_again { tr("Repetirlas o no al guardar").into_owned() } else if over_play { tr("Ejecutar las pruebas de este fichero").into_owned() } else { ft.path.display().to_string() });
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
                    // Si falla, la chispa la lleva al agente.
                    let again = play.translate(vec2(-s * 1.5, 0.0));
                    let on = self.retest.chosen.contains(&(ft.path.clone(), it.name.clone()));
                    let over_again = hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| again.contains(m));
                    if hot || on {
                        draw_icon(&p, again.shrink(s * 0.15), Icon::Refresh, if on || over_again { t.accent } else { t.muted }, t.muted);
                    }
                    let spark = play.translate(vec2(-s * 3.0, 0.0));
                    let can_fix = st == Some(Some(false)) && self.settings.agent_panel;
                    let over_fix = can_fix && hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| spark.contains(m));
                    let right = if hot && can_fix { spark.left() - 6.0 } else if hot || on { again.left() - 6.0 } else { r.right() - nw - 14.0 };
                    let color = if st == Some(Some(false)) { t.red } else { t.fg };
                    let label = elide(&p, short, ui_font(s), (right - x - s * 0.9).max(10.0));
                    p.text(pos2(x + s * 0.9, r.center().y), Align2::LEFT_CENTER, label, ui_font(s), color);
                    if hot {
                        draw_icon(&p, play, Icon::Play, if over_play { t.accent } else { t.muted }, t.muted);
                        if can_fix {
                            draw_icon(&p, spark, Icon::Spark, if over_fix { t.accent } else { t.muted }, t.muted);
                        }
                    } else {
                        p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, num, ui_font(s * 0.9), t.muted);
                    }
                    if resp.clicked() {
                        act = Some(if over_fix { Action::AiFixTest(ft.path.clone(), it.name.clone()) } else if over_again { Action::Retest(ft.path.clone(), Some(it.name.clone())) } else if over_play { Action::RunTestIn(ft.path.clone(), Some(it.name.clone())) } else { Action::OpenAt(ft.path.clone(), it.line, 0) });
                    }
                    if hot {
                        resp.on_hover_text(if over_fix { tr("Arreglarla con el agente de IA").into_owned() } else if over_again { tr("Repetirla o no al guardar").into_owned() } else if over_play { tr("Ejecutar esta prueba").into_owned() } else { it.name.clone() });
                    }
                }
            }
        }
        if let Some(a) = act {
            self.actions.push(a);
        }
        if list_rows.is_empty() {
            let msg = if self.tests.scan.is_some() {
                "Buscando las pruebas…"
            } else if self.tests.project.is_empty() {
                "No hay pruebas en el proyecto. «Crear pruebas» hace las del fichero activo (Rust, Python, Go, JavaScript, TypeScript). En Ada se buscan las de AUnit."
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
