//! El icono de Cid en píxeles: el logo de logo.rs (la Tizona y la pluma sobre
//! un folio) con las mismas medidas, dibujado aquí a mano y sin nada más que
//! `std`, porque también lo usa build.rs para meterlo en el `.exe` de Windows.
//! En marcha, es el icono de las ventanas.

type P = (f32, f32);

enum Shape {
    Poly(Vec<P>),
    Circle(P, f32),
}

struct Item {
    shape: Shape,
    color: [u8; 3],
    /// La caja que lo contiene: x0, y0, x1, y1.
    bbox: [f32; 4],
}

#[derive(Default)]
struct Canvas {
    items: Vec<Item>,
}

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

impl Canvas {
    fn poly(&mut self, pts: Vec<P>, color: u32) {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &(x, y) in &pts {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        self.items.push(Item { shape: Shape::Poly(pts), color: rgb(color), bbox: b });
    }

    fn circle(&mut self, c: P, r: f32, color: u32) {
        self.items.push(Item { shape: Shape::Circle(c, r), color: rgb(color), bbox: [c.0 - r, c.1 - r, c.0 + r, c.1 + r] });
    }

    /// Una raya gruesa, con los extremos rectos.
    fn line(&mut self, a: P, b: P, w: f32, color: u32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (nx, ny) = (-dy / len * w * 0.5, dx / len * w * 0.5);
        self.poly(vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], color);
    }

    /// El color de lo último que se pintó en ese punto, si hay algo.
    fn at(&self, x: f32, y: f32) -> Option<[u8; 3]> {
        self.items.iter().rev().find(|it| x >= it.bbox[0] && x <= it.bbox[2] && y >= it.bbox[1] && y <= it.bbox[3] && it.shape.contains(x, y)).map(|it| it.color)
    }
}

impl Shape {
    fn contains(&self, x: f32, y: f32) -> bool {
        match self {
            Shape::Circle(c, r) => (x - c.0) * (x - c.0) + (y - c.1) * (y - c.1) <= r * r,
            Shape::Poly(pts) => {
                // Cuántos lados cruza una raya hacia la derecha: impar, dentro.
                let mut inside = false;
                let mut j = pts.len() - 1;
                for i in 0..pts.len() {
                    let (a, b) = (pts[i], pts[j]);
                    if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
        }
    }
}

const PAPER: u32 = 0xF4ECDC;
const PAPER_FOLD: u32 = 0xD8C7A4;
const PAPER_LINE: u32 = 0xD6C6A6;
const STEEL: u32 = 0xE6EBF1;
const STEEL_SHADE: u32 = 0xA9B6C6;
const GOLD: u32 = 0xF0B43C;
const GOLD_SHADE: u32 = 0xD08E22;
const GRIP: u32 = 0x5B3B2A;
const FEATHER: u32 = 0x4FB7E8;
const FEATHER_SHADE: u32 = 0x2E8CC9;
const SHAFT: u32 = 0x1F5F95;
const NIB: u32 = 0x2A2D36;

/// El logo, con las formas de logo.rs, en un cuadrado de `size` píxeles.
fn logo(size: f32) -> Canvas {
    use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, SQRT_2};
    let mut cv = Canvas::default();
    let c = size * 0.5;
    let r = size * 124.0 / 256.0;
    let at = |x: f32, y: f32| (c + x * r, c + y * r);
    let mid = r > 14.0;

    // ---- el folio ----
    let (w, h, f) = (0.68, 0.88, 0.26);
    let rad = r * 0.12;
    let ((x0, y0), (x1, y1)) = (at(-w, -h), at(w, h));
    let fold = f * r;
    let mut pts = Vec::new();
    let arc = |cx: f32, cy: f32, a0: f32, pts: &mut Vec<P>| {
        for i in 0..=6 {
            let a = a0 + FRAC_PI_2 * i as f32 / 6.0;
            pts.push((cx + a.cos() * rad, cy + a.sin() * rad));
        }
    };
    arc(x0 + rad, y0 + rad, PI, &mut pts);
    pts.push((x1 - fold, y0));
    pts.push((x1, y0 + fold));
    arc(x1 - rad, y1 - rad, 0.0, &mut pts);
    arc(x0 + rad, y1 - rad, FRAC_PI_2, &mut pts);
    cv.poly(pts, PAPER);
    cv.poly(vec![at(w - f, -h), at(w, -h + f), at(w - f + 0.06, -h + f)], PAPER_FOLD);
    if mid {
        let th = r * 0.07;
        for i in 0..5 {
            let y = -0.46 + i as f32 * 0.24;
            let xe = if i == 4 { 0.02 } else { 0.44 };
            let (a, b) = (at(-0.44, y), at(xe, y));
            cv.line((a.0 + th * 0.5, a.1), (b.0 - th * 0.5, b.1), th, PAPER_LINE);
            cv.circle((a.0 + th * 0.5, a.1), th * 0.5, PAPER_LINE);
            cv.circle((b.0 - th * 0.5, b.1), th * 0.5, PAPER_LINE);
        }
    }

    // Las dos piezas en X, de esquina a esquina.
    let reach = 0.80;
    let len = 2.0 * reach * SQRT_2;
    let s2 = FRAC_1_SQRT_2;

    // ---- la pluma: el plumín abajo a la derecha ----
    let (dx, dy) = (-s2, -s2);
    let (px, py) = (-dy, dx);
    let q = |u: f32, v: f32| at(reach + dx * u + px * v, reach + dy * u + py * v);
    let start = 0.32 * len;
    let width = |t: f32| (PI * t.powf(0.75)).sin().max(0.0).powf(0.65) * 0.19;
    let us: Vec<f32> = (0..=14).map(|i| start + (len - start) * i as f32 / 14.0).collect();
    for (side, color) in [(-1.0f32, FEATHER), (1.0, FEATHER_SHADE)] {
        cv.poly(us.iter().map(|&u| q(u, side * width((u - start) / (len - start)))).collect(), color);
    }
    cv.line(q(0.12 * len, 0.0), q(0.90 * len, 0.0), (r * 0.045).max(1.0), SHAFT);
    cv.poly(vec![q(0.0, 0.0), q(0.06 * len, -0.06), q(0.14 * len, -0.05), q(0.14 * len, 0.05), q(0.06 * len, 0.06)], NIB);

    // ---- la Tizona: el pomo abajo a la izquierda, la punta arriba a la derecha ----
    let (dx, dy) = (s2, -s2);
    let (px, py) = (-dy, dx);
    let sw = |u: f32, v: f32| at(-reach + dx * u + px * v, reach + dy * u + py * v);
    let (b0, bw, tip) = (0.46, 0.12, len - 0.30);
    cv.poly(vec![sw(b0, 0.0), sw(b0, -bw), sw(tip, -bw * 0.85), sw(len, 0.0)], STEEL);
    cv.poly(vec![sw(b0, 0.0), sw(len, 0.0), sw(tip, bw * 0.85), sw(b0, bw)], STEEL_SHADE);
    cv.line(sw(0.12, 0.0), sw(0.44, 0.0), (r * 0.13).max(2.0), GRIP);
    let gw = (r * 0.11).max(1.8);
    let (g0, g1) = (sw(0.45, -0.34), sw(0.45, 0.34));
    cv.line(g0, g1, gw, GOLD);
    cv.circle(g0, gw * 0.5, GOLD);
    cv.circle(g1, gw * 0.5, GOLD_SHADE);
    cv.line(sw(0.45, 0.0), g1, gw, GOLD_SHADE);
    let pr = (r * 0.12).max(1.8);
    let pc = sw(0.06, 0.0);
    cv.circle(pc, pr, GOLD);
    if mid {
        // La mitad en sombra del pomo.
        let n = py.atan2(px);
        cv.poly((0..=10).map(|i| {
            let a = n - FRAC_PI_2 + PI * i as f32 / 10.0;
            (pc.0 + a.cos() * pr, pc.1 + a.sin() * pr)
        }).collect(), GOLD_SHADE);
    }
    cv
}

/// El icono en `size`×`size` píxeles: RGBA sin premultiplicar, de arriba abajo.
pub fn rgba(size: u32) -> Vec<u8> {
    const N: u32 = 4; // muestras por lado en cada píxel
    let cv = logo(size as f32);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut sum, mut hits) = ([0u32; 3], 0u32);
            for sy in 0..N {
                for sx in 0..N {
                    let fx = x as f32 + (sx as f32 + 0.5) / N as f32;
                    let fy = y as f32 + (sy as f32 + 0.5) / N as f32;
                    if let Some(c) = cv.at(fx, fy) {
                        for k in 0..3 {
                            sum[k] += c[k] as u32;
                        }
                        hits += 1;
                    }
                }
            }
            if hits == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.extend_from_slice(&[(sum[0] / hits) as u8, (sum[1] / hits) as u8, (sum[2] / hits) as u8, (hits * 255 / (N * N)) as u8]);
            }
        }
    }
    out
}
