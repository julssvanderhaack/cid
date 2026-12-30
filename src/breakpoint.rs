//! Los puntos de parada con condición: parar solo si se cumple algo, a partir
//! de tal vez, o no parar y apuntar un mensaje en la consola. Aquí, lo que
//! lleva cada uno y la tarjeta en la que se escribe.

use crate::aiedit::{card, cbtn};
use crate::app::App;
use crate::debug::DapKind;
use crate::i18n::tr;
use egui::{vec2, RichText};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Los de un fichero: su línea (desde 0) y lo que lleva cada uno.
pub type Lines = BTreeMap<usize, Rule>;

/// Cuándo para. Sin nada, siempre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub cond: String,
    /// A partir de qué vez (0 y 1: desde la primera).
    pub hits: u32,
    /// En vez de parar, apunta esto; lo que va entre llaves se evalúa.
    pub log: String,
}

impl Rule {
    pub fn plain(&self) -> bool {
        self.cond.is_empty() && self.hits < 2 && self.log.is_empty()
    }

    /// Como lo pide el protocolo del depurador, con la línea desde 1.
    pub fn json(&self, line: usize, kind: &DapKind) -> Value {
        let mut v = json!({ "line": line + 1 });
        if !self.cond.is_empty() {
            v["condition"] = self.cond.clone().into();
        }
        if self.hits > 1 {
            // Cada uno entiende el número a su manera: gdb, cuántas se salta;
            // lldb, desde cuál; debugpy y js-debug, justo esa si va solo.
            v["hitCondition"] = match kind {
                DapKind::Gdb => (self.hits - 1).to_string(),
                DapKind::Custom(c) if c.contains("gdb") => (self.hits - 1).to_string(),
                DapKind::Python | DapKind::Node => format!(">={}", self.hits),
                _ => self.hits.to_string(),
            }
            .into();
        }
        if !self.log.is_empty() {
            v["logMessage"] = self.log.clone().into();
        }
        v
    }
}

/// La tarjeta abierta.
pub struct Edit {
    path: PathBuf,
    doc: u64,
    line: usize,
    cond: String,
    hits: String,
    log: String,
    focus: bool,
}

impl Edit {
    /// Su línea, si es de ese documento: el editor dice dónde cae.
    pub fn line_in(&self, doc: u64) -> Option<usize> {
        (self.doc == doc).then_some(self.line)
    }
}

impl App {
    /// Abre la tarjeta del punto de parada de esa línea (o de la del cursor).
    pub fn breakpoint_edit(&mut self, line: Option<usize>) {
        let Some(d) = self.doc().filter(|d| !d.is_media() && d.remote.is_none()) else { return };
        let Some(path) = d.path.clone() else { return };
        let (doc, line) = (d.id, line.unwrap_or_else(|| d.buf.line_of(d.caret)));
        let r = self.debug.breakpoints.get(&path).and_then(|l| l.get(&line)).cloned().unwrap_or_default();
        let hits = if r.hits > 1 { r.hits.to_string() } else { String::new() };
        self.debug.edit = Some(Edit { path, doc, line, cond: r.cond, hits, log: r.log, focus: true });
    }

    /// Pone (o quita, con `None`) un punto de parada, también con el programa en marcha.
    pub fn breakpoint_set(&mut self, path: PathBuf, line: usize, rule: Option<Rule>) {
        crate::debug::gdb_soon();
        let set = self.debug.breakpoints.entry(path.clone()).or_default();
        match rule {
            Some(r) => set.insert(line, r),
            None => set.remove(&line),
        };
        let set = set.clone();
        if set.is_empty() {
            self.debug.breakpoints.remove(&path);
        }
        self.debug.send_breakpoints(&path, &set);
    }

    pub fn breakpoint_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.debug.edit.take() else { return };
        let here = self.doc().is_some_and(|d| d.id == e.doc) && self.ai_rows.doc == e.doc;
        // En otra pestaña, espera; si se ha cerrado, se acabó.
        let (Some(area), true) = (self.ai_rows.ed, here && self.menu.is_none() && self.dialog.is_none()) else {
            if self.docs.iter().any(|d| d.id == e.doc) {
                self.debug.edit = Some(e);
            }
            return;
        };
        let lk = self.look();
        let (t, s) = (lk.t.clone(), lk.size);
        let there = self.debug.breakpoints.get(&e.path).is_some_and(|l| l.contains_key(&e.line));
        let bad = !e.hits.trim().is_empty() && e.hits.trim().parse::<u32>().is_err();
        // None: nada; Some(None): cerrar; Some(Some(true)): ponerlo; false: quitarlo.
        let mut act: Option<Option<bool>> = None;
        let anchor = self.ai_rows.at(e.line);
        card(ctx, "breakpoint", anchor, area, &t, 560.0, |ui| {
            let w = (area.width() - 60.0).clamp(240.0, 520.0);
            ui.set_min_width(w);
            ui.label(RichText::new(format!("{} {}", tr("Punto de parada en la línea"), e.line + 1)).color(t.fg).strong());
            let mut enter = false;
            let mut row = |ui: &mut egui::Ui, k: u8, label: &str, hint: &str, text: &mut String, mono: bool| {
                ui.label(RichText::new(tr(label)).color(t.muted));
                let (r, _) = ui.allocate_exact_size(vec2(w, (s * 2.2).round()), egui::Sense::hover());
                let resp = crate::widgets::field(ui, r, egui::Id::unique(("bp-field", k)), text, hint, &lk, mono);
                if k == 0 && std::mem::take(&mut e.focus) {
                    resp.request_focus();
                }
                enter |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            };
            row(ui, 0, "Parar solo si se cumple", "n > 3", &mut e.cond, true);
            row(ui, 1, "Parar a partir de la vez número", "1", &mut e.hits, true);
            row(ui, 2, "No parar: apuntar esto en la consola", "n = {n}", &mut e.log, true);
            if bad {
                ui.label(RichText::new(tr("Tiene que ser un número")).color(t.red));
            }
            ui.horizontal(|ui| {
                if (cbtn(ui, "Aceptar", &t, s, true, !bad) || enter) && !bad {
                    act = Some(Some(true));
                }
                if there && cbtn(ui, "Quitar", &t, s, false, true) {
                    act = Some(Some(false));
                }
                if cbtn(ui, "Cancelar", &t, s, false, true) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    act = Some(None);
                }
            });
        });
        match act {
            None => self.debug.edit = Some(e),
            Some(None) => {}
            Some(Some(on)) => {
                let rule = Rule { cond: e.cond.trim().into(), hits: e.hits.trim().parse().unwrap_or(0), log: e.log.trim().into() };
                self.breakpoint_set(e.path, e.line, on.then_some(rule));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puntos_de_parada_con_condicion() {
        let r = |cond: &str, hits, log: &str| Rule { cond: cond.into(), hits, log: log.into() };
        assert_eq!(r("", 1, "").json(4, &DapKind::Gdb), json!({"line": 5}));
        assert_eq!(r("n > 3", 2, "").json(4, &DapKind::Gdb), json!({"line": 5, "condition": "n > 3", "hitCondition": "1"}));
        assert_eq!(r("", 2, "n={n}").json(0, &DapKind::Python), json!({"line": 1, "hitCondition": ">=2", "logMessage": "n={n}"}));

        let dir = std::env::temp_dir().join(format!("cid-bp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let src = dir.join("a.c");
        std::fs::write(&src, "#include <stdio.h>\nint main(void) {\n    int total = 0;\n    for (int n = 1; n <= 6; n++) {\n        total += n;\n    }\n    printf(\"%d\\n\", total);\n    return 0;\n}\n").unwrap();
        let ctx = egui::Context::default();

        // Con la sesión de la carpeta: se guardan y vuelven.
        let set: Lines = [(4, r("n > 3", 0, "")), (6, Rule::default())].into();
        let kept = crate::session::points_out(&[(src.clone(), set.clone())].into());
        assert_eq!(crate::session::points_in(kept), [(src.clone(), set)].into());

        // Y con gdb de verdad.
        let cc = ["cc", "gcc", "clang"].into_iter().find(|c| crate::lsp::in_path(c));
        let (Some(cc), true) = (cc, cfg!(target_os = "linux") && crate::debug::gdb().is_some()) else { return };
        let bin = dir.join("a");
        assert!(crate::sys::command(cc).args(["-g", "-O0", "-o"]).arg(&bin).arg(&src).status().unwrap().success());
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        let mut run = |rule: Rule| {
            app.debug.breakpoints = [(src.clone(), [(4, rule)].into())].into();
            let cfg = crate::debug::DebugCfg {
                name: "a".into(),
                kind: DapKind::Gdb,
                program: bin.clone(),
                args: vec![],
                cwd: dir.clone(),
                env: vec![],
                stop_on_entry: false,
            };
            app.start_debug_cfg(cfg, &ctx);
            let began = std::time::Instant::now();
            loop {
                assert!(began.elapsed().as_secs() < 40, "el depurador no contesta");
                app.debug_tick();
                let s = app.debug.session.as_ref().unwrap();
                let n = s.vars.iter().find(|v| v.name == "n").map(|v| v.value.clone());
                if s.state == crate::debug::State::Ended || n.is_some() {
                    let said: Vec<String> = s.output.iter().map(|l| l.text.trim().to_string()).filter(|l| l.starts_with("va ")).collect();
                    app.stop_debug();
                    return (n, said);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        assert_eq!(run(Rule::default()).0.as_deref(), Some("1"));
        assert_eq!(run(r("n > 3", 0, "")).0.as_deref(), Some("4"));
        assert_eq!(run(r("", 3, "")).0.as_deref(), Some("3"));
        let (stopped, said) = run(r("n > 4", 0, "va {n}"));
        assert_eq!((stopped, said), (None, vec!["va 5".to_string(), "va 6".to_string()]));
        assert_eq!(run(r("n > 2", 3, "va {n}")).1, ["va 5", "va 6"]);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
