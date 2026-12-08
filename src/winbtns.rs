//! Los botones de minimizar, maximizar y cerrar, con el aspecto de varios
//! escritorios (se elige en Ajustes → Apariencia). Todos dibujados aquí, a
//! mano: formas y colores parecidos a los de cada sistema, sin sus imágenes.

use crate::theme::{alpha, mix, Theme};
use egui::{pos2, vec2, Color32, Mesh, Painter, Rect, Shape, Stroke, StrokeKind};

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Min,
    Max,
    Restore,
    Close,
}

/// Los estilos: (clave en los ajustes, nombre).
pub const STYLES: [(&str, &str); 6] =
    [("cid", "Cid"), ("gnome", "GNOME"), ("kde", "KDE"), ("win11", "Windows 11"), ("winxp", "Windows XP"), ("omarchy", "Omarchy")];

/// Dónde va cada botón, de derecha a izquierda (cerrar, maximizar, minimizar).
/// `bar` es la barra entera; `y` y `h`, la franja de los botones normales.
pub fn layout(style: &str, bar: Rect, y: f32, h: f32) -> [Rect; 3] {
    let mut out = [Rect::NOTHING; 3];
    match style {
        // Pegados al borde y de toda la altura de la barra.
        "win11" => {
            let w = (h * 1.6).round().max(40.0);
            for (i, r) in out.iter_mut().enumerate() {
                let right = bar.right() - i as f32 * w;
                *r = Rect::from_min_max(pos2(right - w, bar.top()), pos2(right, bar.bottom()));
            }
        }
        _ => {
            let (w, gap, pad) = match style {
                "gnome" => (h.min(26.0), 10.0, 10.0),
                "kde" => (h.min(22.0), 6.0, 8.0),
                "winxp" => (h.min(22.0), 2.0, 6.0),
                "omarchy" => (h, 4.0, 6.0),
                _ => ((h * 1.25).round(), 2.0, 4.0),
            };
            let bh = if style == "cid" || style == "omarchy" { h } else { w };
            let cy = y + h * 0.5;
            let mut x = bar.right() - pad;
            for r in out.iter_mut() {
                *r = Rect::from_min_size(pos2(x - w, cy - bh * 0.5), vec2(w, bh));
                x -= w + gap;
            }
        }
    }
    out
}

/// Un degradado de arriba abajo.
fn gradient(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.left_bottom(), bottom);
    m.colored_vertex(r.right_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(Shape::mesh(m));
}

/// El dibujo de cada botón, centrado en `c`, de lado `d` y con trazo `s`.
fn glyph(p: &Painter, b: Btn, c: egui::Pos2, d: f32, s: Stroke, chevrons: bool) {
    let at = |x: f32, y: f32| pos2(c.x + x * d * 0.5, c.y + y * d * 0.5);
    match b {
        Btn::Close => {
            p.line_segment([at(-1.0, -1.0), at(1.0, 1.0)], s);
            p.line_segment([at(-1.0, 1.0), at(1.0, -1.0)], s);
        }
        Btn::Min if chevrons => {
            p.line(vec![at(-1.0, -0.45), at(0.0, 0.55), at(1.0, -0.45)], s);
        }
        Btn::Max if chevrons => {
            p.line(vec![at(-1.0, 0.45), at(0.0, -0.55), at(1.0, 0.45)], s);
        }
        Btn::Restore if chevrons => {
            // Un rombo, como en Breeze.
            p.add(Shape::closed_line(vec![at(0.0, -1.0), at(1.0, 0.0), at(0.0, 1.0), at(-1.0, 0.0)], s));
        }
        Btn::Min => {
            p.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], s);
        }
        Btn::Max => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -1.0), at(1.0, 1.0)), 1.0, s, StrokeKind::Middle);
        }
        Btn::Restore => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.5), at(0.5, 1.0)), 1.0, s, StrokeKind::Middle);
            p.line(vec![at(-0.5, -0.5), at(-0.5, -1.0), at(1.0, -1.0), at(1.0, 0.5), at(0.5, 0.5)], s);
        }
    }
}

/// Dibuja un botón. `radius` es la redondez de la interfaz (para el estilo de Cid).
pub fn draw(p: &Painter, style: &str, b: Btn, r: Rect, hover: bool, press: bool, t: &Theme, icon: f32, radius: f32) {
    let close = b == Btn::Close;
    let c = r.center();
    match style {
        "gnome" => {
            // Círculos grises siempre visibles; cerrar no es distinto.
            let k = if press { 0.28 } else if hover { 0.20 } else { 0.13 };
            p.circle_filled(c, r.width() * 0.5, mix(t.surface, t.fg, k));
            glyph(p, b, c, (r.width() * 0.34).round(), Stroke::new(1.5, t.fg), false);
        }
        "kde" => {
            // Sin fondo; al pasar, un círculo (rojo en cerrar) con el dibujo en claro.
            let (bg, fg) = match (hover || press, close) {
                (true, true) => (Some(if press { Color32::from_rgb(0xb0, 0x30, 0x3c) } else { Color32::from_rgb(0xda, 0x44, 0x53) }), Color32::WHITE),
                (true, false) => (Some(alpha(t.fg, if press { 0.85 } else { 0.7 })), t.surface),
                _ => (None, t.fg),
            };
            if let Some(bg) = bg {
                p.circle_filled(c, r.width() * 0.5, bg);
            }
            glyph(p, b, c, (r.width() * 0.4).round(), Stroke::new(1.4, fg), true);
        }
        "win11" => {
            // Rectángulos planos; cerrar se pone rojo.
            let bg = match (hover || press, close) {
                (true, true) => Some(if press { Color32::from_rgb(0xc8, 0x3c, 0x31) } else { Color32::from_rgb(0xc4, 0x2b, 0x1c) }),
                (true, false) => Some(alpha(t.fg, if press { 0.05 } else { 0.09 })),
                _ => None,
            };
            if let Some(bg) = bg {
                p.rect_filled(r, 0.0, bg);
            }
            let fg = if (hover || press) && close { Color32::WHITE } else { t.fg };
            glyph(p, b, pos2(c.x.round() + 0.5, c.y.round() + 0.5), 10.0, Stroke::new(1.0, fg), false);
        }
        "winxp" => {
            // Cuadrados azules redondeados con brillo y borde blanco; cerrar, rojo anaranjado.
            let (top, mid, bottom) = if close {
                (Color32::from_rgb(0xf0, 0xa0, 0x85), Color32::from_rgb(0xe0, 0x5a, 0x32), Color32::from_rgb(0xc2, 0x35, 0x12))
            } else {
                (Color32::from_rgb(0x8c, 0xb8, 0xff), Color32::from_rgb(0x3d, 0x7d, 0xf0), Color32::from_rgb(0x1f, 0x52, 0xd6))
            };
            let lift = |col: Color32| if press { mix(col, Color32::BLACK, 0.15) } else if hover { mix(col, Color32::WHITE, 0.18) } else { col };
            let rad = 3.0;
            p.rect_filled(r, rad, lift(mid));
            let inner = r.shrink(1.5);
            let half = pos2(inner.right(), inner.top() + inner.height() * 0.45);
            gradient(p, Rect::from_min_max(inner.left_top(), half), lift(top), lift(mid));
            gradient(p, Rect::from_min_max(pos2(inner.left(), half.y), inner.right_bottom()), lift(mid), lift(bottom));
            p.rect_stroke(r, rad, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside);
            let d = (r.width() * 0.42).round();
            let s = Stroke::new(2.2, Color32::WHITE);
            let at = |x: f32, y: f32| pos2(c.x + x * d * 0.5, c.y + y * d * 0.5);
            match b {
                // Una raya corta abajo a la izquierda.
                Btn::Min => {
                    p.line_segment([at(-0.8, 0.75), at(0.1, 0.75)], Stroke::new(2.6, Color32::WHITE));
                }
                // Un cuadro con el borde de arriba grueso.
                Btn::Max => {
                    p.rect_stroke(Rect::from_min_max(at(-0.9, -0.9), at(0.9, 0.9)), 0.0, Stroke::new(1.2, Color32::WHITE), StrokeKind::Middle);
                    p.line_segment([at(-0.9, -0.75), at(0.9, -0.75)], Stroke::new(2.4, Color32::WHITE));
                }
                Btn::Restore => {
                    p.rect_stroke(Rect::from_min_max(at(-0.9, -0.2), at(0.4, 0.95)), 0.0, Stroke::new(1.2, Color32::WHITE), StrokeKind::Middle);
                    p.line_segment([at(-0.9, -0.1), at(0.4, -0.1)], Stroke::new(2.0, Color32::WHITE));
                    p.line(vec![at(-0.4, -0.2), at(-0.4, -0.9), at(0.95, -0.9), at(0.95, 0.35), at(0.4, 0.35)], Stroke::new(1.2, Color32::WHITE));
                }
                Btn::Close => glyph(p, b, c, d * 0.9, s, false),
            }
        }
        "omarchy" => {
            // Planos y con esquinas rectas; al pasar, el borde de la ventana
            // activa de Hyprland (el acento), rojo en cerrar.
            let col = if close { t.red } else { t.accent };
            if hover || press {
                if press {
                    p.rect_filled(r, 0.0, alpha(col, 0.18));
                }
                p.rect_stroke(r, 0.0, Stroke::new(2.0, col), StrokeKind::Inside);
            }
            let fg = if hover || press { col } else { t.muted };
            glyph(p, b, c, (r.height() * 0.32).round(), Stroke::new(1.6, fg), false);
        }
        _ => {
            // El de Cid: un fondo redondeado al pasar, rojo en cerrar.
            if hover || press {
                p.rect_filled(r, radius.min(r.height() * 0.5), if close { t.red } else { t.raised });
            }
            let fg = if (hover || press) && close { Color32::WHITE } else { t.fg };
            glyph(p, b, c, (icon * 0.62).round(), Stroke::new(1.5, fg), false);
        }
    }
}
