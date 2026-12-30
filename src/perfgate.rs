//! Las pruebas de rendimiento («puertas», como las de RSCode): escribir en un
//! fichero grande y desplazarse por él no pueden pasar de un tiempo por
//! fotograma. Van aparte porque miden tiempos: en modo optimizado,
//!
//!     cargo test --release perfgate -- --ignored --nocapture
//!
//! Cada una dice su mediana y su peor caso (p95), y falla si se pasan.

#![cfg(test)]

use crate::doc::Doc;
use crate::editor::{editor_ui, EdCx};
use crate::syntax::Syntaxes;
use egui::{pos2, vec2, Rect};
use std::time::{Duration, Instant};

/// Un fichero de Rust de `n` líneas, variado (funciones, comentarios, cadenas).
fn big_rust(n: usize) -> String {
    let mut s = String::with_capacity(n * 40);
    let mut i = 0;
    while s.lines().count() < n {
        s.push_str(&format!(
            "/// La función {i}: suma y resta.\npub fn f{i}(a: i32, b: &str) -> Option<i32> {{\n    let x = a.wrapping_mul({i}) + b.len() as i32; // «{i}»\n    if x > 0 {{ Some(x) }} else {{ None }}\n}}\n\n"
        ));
        i += 1;
    }
    s
}

pub(crate) fn stats(mut v: Vec<Duration>) -> (Duration, Duration) {
    v.sort();
    let med = v[v.len() / 2];
    let p95 = v[(v.len() * 95 / 100).min(v.len() - 1)];
    (med, p95)
}

pub(crate) struct Rig {
    ctx: egui::Context,
    pub(crate) syn: Syntaxes,
    theme: crate::theme::Theme,
    rect: Rect,
    t: f64,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        Self { ctx, syn: Syntaxes::new(), theme: crate::theme::builtin().remove(0), rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)), t: 0.0 }
    }

    /// Un fotograma del editor con `events`; devuelve cuánto ha tardado.
    pub(crate) fn frame(&mut self, doc: &mut Doc, events: Vec<egui::Event>) -> Duration {
        self.t += 1.0 / 60.0;
        let cx = EdCx {
            theme: &self.theme,
            syn: &self.syn,
            font_size: 14.0,
            focused: true,
            matches: &[],
            current: None,
            interactive: true,
            block: None,
            wrap: false,
            diags: &[],
            margin: 0,
            guides: true,
            minimap: true,
            sticky: true,
            colors: true,
            git: true,
            blame: None,
            spell: None,
            breakpoints: None,
            exec: None,
            rainbow: true,
            tests: &[],
            coverage: &[],
            bulb: None,
            hints: &[],
            values: &[],
            unicode: true,
            block_caret: false,
            ghost: None,
            anchors: &[],
            bands: &[],
        };
        let rect = self.rect;
        let start = Instant::now();
        let mut out = self.ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(self.t), events, ..Default::default() }, |ui| {
            editor_ui(ui, rect, doc, &cx);
        });
        let took = start.elapsed();
        out.textures_delta.clear();
        took
    }
}

#[test]
#[ignore]
fn perfgate_escribir_en_50000_lineas() {
    let mut rig = Rig::new();
    let text = big_rust(50_000);
    let syntax = rig.syn.detect("grande.rs", "");
    let mut doc = Doc::from_text(1, &text, None, "grande.rs".into(), &rig.syn);
    doc.syn.set_syntax(syntax);
    // En medio del fichero.
    doc.goto_line(25_000);
    // Hasta que el coloreado (que va por tandas de unos ms) llega al cursor.
    for _ in 0..2000 {
        if rig.frame(&mut doc, vec![]) < Duration::from_millis(4) {
            break;
        }
    }
    let mut times = Vec::new();
    for k in 0..300 {
        let s = if k % 20 == 19 { "\n".to_string() } else { ((b'a' + (k % 26) as u8) as char).to_string() };
        let start = Instant::now();
        if s == "\n" {
            doc.insert_text("\n");
        } else {
            doc.type_text(&s);
        }
        let edit = start.elapsed();
        times.push(edit + rig.frame(&mut doc, vec![]));
    }
    let (med, p95) = stats(times);
    println!("escribir en 50.000 líneas: mediana {med:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(8), "escribir: p95 {p95:?} ≥ 8 ms");
}

#[test]
#[ignore]
fn perfgate_desplazarse() {
    let mut rig = Rig::new();
    let text = big_rust(50_000);
    let syntax = rig.syn.detect("grande.rs", "");
    let mut doc = Doc::from_text(1, &text, None, "grande.rs".into(), &rig.syn);
    doc.syn.set_syntax(syntax);
    for _ in 0..10 {
        rig.frame(&mut doc, vec![]);
    }
    let mut times = Vec::new();
    // Una página por fotograma, como una rueda rápida (el coloreado va por delante).
    for _ in 0..400 {
        doc.top += 900.0;
        times.push(rig.frame(&mut doc, vec![]));
    }
    let (med, p95) = stats(times);
    println!("desplazarse por 50.000 líneas: mediana {med:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(8) * 2, "desplazarse: p95 {p95:?} ≥ 16 ms");
    // Y ya coloreado, un fotograma normal ha de caber de sobra en 8 ms.
    doc.top = 0.0;
    for _ in 0..5 {
        rig.frame(&mut doc, vec![]);
    }
    let mut times = Vec::new();
    for _ in 0..200 {
        doc.top += 22.0;
        times.push(rig.frame(&mut doc, vec![]));
    }
    let (med, p95) = stats(times);
    println!("desplazarse ya coloreado: mediana {med:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(8), "desplazarse coloreado: p95 {p95:?} ≥ 8 ms");
}
