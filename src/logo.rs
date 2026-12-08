//! El logo de Cid: la Tizona cruzada con una pluma sobre un folio escrito,
//! en estilo plano: formas sencillas, colores lisos sin contornos ni
//! degradados, y la luz marcada solo con una mitad de cada pieza en otro tono.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke};

const PAPER: Color32 = Color32::from_rgb(0xF4, 0xEC, 0xDC);
const PAPER_FOLD: Color32 = Color32::from_rgb(0xD8, 0xC7, 0xA4);
const PAPER_LINE: Color32 = Color32::from_rgb(0xD6, 0xC6, 0xA6);
const STEEL: Color32 = Color32::from_rgb(0xE6, 0xEB, 0xF1);
const STEEL_SHADE: Color32 = Color32::from_rgb(0xA9, 0xB6, 0xC6);
const GOLD: Color32 = Color32::from_rgb(0xF0, 0xB4, 0x3C);
const GOLD_SHADE: Color32 = Color32::from_rgb(0xD0, 0x8E, 0x22);
const GRIP: Color32 = Color32::from_rgb(0x5B, 0x3B, 0x2A);
const FEATHER: Color32 = Color32::from_rgb(0x4F, 0xB7, 0xE8);
const FEATHER_SHADE: Color32 = Color32::from_rgb(0x2E, 0x8C, 0xC9);
const SHAFT: Color32 = Color32::from_rgb(0x1F, 0x5F, 0x95);
const NIB: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x36);

/// Un rectángulo con las esquinas redondeadas salvo la de arriba a la
/// derecha, que va cortada en diagonal (la esquina doblada del folio).
fn folio(p: &Painter, min: Pos2, max: Pos2, rad: f32, fold: f32, color: Color32) {
    let arc = |c: Pos2, a0: f32, pts: &mut Vec<Pos2>| {
        for i in 0..=6 {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / 6.0;
            pts.push(c + vec2(a.cos(), a.sin()) * rad);
        }
    };
    let mut pts = Vec::new();
    // Arriba a la izquierda, (doblez), abajo a la derecha, abajo a la izquierda; en el sentido de las agujas.
    arc(pos2(min.x + rad, min.y + rad), std::f32::consts::PI, &mut pts);
    pts.push(pos2(max.x - fold, min.y));
    pts.push(pos2(max.x, min.y + fold));
    arc(pos2(max.x - rad, max.y - rad), 0.0, &mut pts);
    arc(pos2(min.x + rad, max.y - rad), std::f32::consts::FRAC_PI_2, &mut pts);
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

pub fn draw(p: &Painter, rect: Rect) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let at = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
    let mid = r > 14.0;

    // ---- el folio ----
    let (w, h, f) = (0.68, 0.88, 0.26);
    folio(p, at(-w, -h), at(w, h), r * 0.12, f * r, PAPER);
    p.add(Shape::convex_polygon(vec![at(w - f, -h), at(w, -h + f), at(w - f + 0.06, -h + f)], PAPER_FOLD, Stroke::NONE));
    if mid {
        for i in 0..5 {
            let y = -0.46 + i as f32 * 0.24;
            let x1 = if i == 4 { 0.02 } else { 0.44 };
            let th = r * 0.07;
            p.rect_filled(Rect::from_min_max(at(-0.44, y) - vec2(0.0, th * 0.5), at(x1, y) + vec2(0.0, th * 0.5)), CornerRadius::same((th * 0.5) as u8), PAPER_LINE);
        }
    }

    // Las dos piezas en X, de esquina a esquina.
    let reach = 0.80;
    let len = 2.0 * reach * std::f32::consts::SQRT_2;
    let s2 = std::f32::consts::FRAC_1_SQRT_2;

    // ---- la pluma: el plumín abajo a la derecha ----
    let (dx, dy) = (-s2, -s2);
    let (px, py) = (-dy, dx);
    let q = |u: f32, v: f32| at(reach + dx * u + px * v, reach + dy * u + py * v);
    // El penacho: una hoja lisa, en dos mitades de distinto tono.
    let start = 0.32 * len;
    let k = 14;
    let width = |t: f32| (std::f32::consts::PI * t.powf(0.75)).sin().max(0.0).powf(0.65) * 0.19;
    let us: Vec<f32> = (0..=k).map(|i| start + (len - start) * i as f32 / k as f32).collect();
    for (side, color) in [(-1.0f32, FEATHER), (1.0, FEATHER_SHADE)] {
        // Una sola pieza por mitad (con trozos se verían las juntas).
        let pts: Vec<Pos2> = us.iter().map(|&u| q(u, side * width((u - start) / (len - start)))).collect();
        p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
    // El cañón y el plumín.
    p.line_segment([q(0.12 * len, 0.0), q(0.90 * len, 0.0)], Stroke::new((r * 0.045).max(1.0), SHAFT));
    p.add(Shape::convex_polygon(vec![q(0.0, 0.0), q(0.06 * len, -0.06), q(0.14 * len, -0.05), q(0.14 * len, 0.05), q(0.06 * len, 0.06)], NIB, Stroke::NONE));

    // ---- la Tizona: el pomo abajo a la izquierda, la punta arriba a la derecha ----
    let (dx, dy) = (s2, -s2);
    let (px, py) = (-dy, dx);
    let sw = |u: f32, v: f32| at(-reach + dx * u + px * v, reach + dy * u + py * v);
    // La hoja, en dos mitades: la de la luz y la de la sombra.
    let b0 = 0.46;
    let bw = 0.12;
    let tip = len - 0.30;
    p.add(Shape::convex_polygon(vec![sw(b0, 0.0), sw(b0, -bw), sw(tip, -bw * 0.85), sw(len, 0.0)], STEEL, Stroke::NONE));
    p.add(Shape::convex_polygon(vec![sw(b0, 0.0), sw(len, 0.0), sw(tip, bw * 0.85), sw(b0, bw)], STEEL_SHADE, Stroke::NONE));
    // El puño, la cruz (recta, con las puntas redondas) y el pomo.
    let grip = (r * 0.13).max(2.0);
    p.line_segment([sw(0.12, 0.0), sw(0.44, 0.0)], Stroke::new(grip, GRIP));
    let gw = (r * 0.11).max(1.8);
    let (g0, g1) = (sw(0.45, -0.34), sw(0.45, 0.34));
    p.line_segment([g0, g1], Stroke::new(gw, GOLD));
    p.circle_filled(g0, gw * 0.5, GOLD);
    p.circle_filled(g1, gw * 0.5, GOLD_SHADE);
    p.line_segment([sw(0.45, 0.0), g1], Stroke::new(gw, GOLD_SHADE));
    let pr = (r * 0.12).max(1.8);
    p.circle_filled(sw(0.06, 0.0), pr, GOLD);
    if mid {
        // La mitad en sombra del pomo.
        let pc = sw(0.06, 0.0);
        let n = vec2(px, py);
        let pts: Vec<Pos2> = (0..=10).map(|i| {
            let a = n.angle() - std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 10.0;
            pc + vec2(a.cos(), a.sin()) * pr
        }).collect();
        p.add(Shape::convex_polygon(pts, GOLD_SHADE, Stroke::NONE));
    }
}
