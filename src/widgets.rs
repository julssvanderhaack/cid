//! Las piezas de la interfaz, dibujadas a mano con los colores del tema:
//! botones, cajas de texto, casillas e iconos de línea.

use crate::theme::{mix, Theme};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui};

#[derive(Clone)]
pub struct Look {
    pub t: Theme,
    pub size: f32,   // la letra de la interfaz
    pub radius: f32, // la redondez de las esquinas
}

pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn ui_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ui-bold".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn text_w(p: &Painter, text: &str, font: FontId) -> f32 {
    p.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x
}

/// El texto, recortado con «…» si no cabe en `max_w`.
pub fn elide(p: &Painter, text: &str, font: FontId, max_w: f32) -> String {
    if text_w(p, text, font.clone()) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "…";
        if text_w(p, &s, font.clone()) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Lock,
    Sidebar,
    Folder,
    Search,
    Terminal,
    Gear,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Close,
    Minimize,
    Fullscreen,
    Plus,
    Play,
    Hammer,
    Claude,
    /// GitHub Copilot: una cabecita con gafas (dibujo propio, no su logo).
    Copilot,
    /// OpenCode: un marco con un bloque dentro (dibujo propio, no su logo).
    OpenCode,
    /// Codex: el indicador de una terminal, «>_», en un marco (dibujo propio).
    Codex,
    /// Antigravity: algo que sube, con el suelo debajo (dibujo propio).
    Antigravity,
    /// Gemini: una estrella de cuatro puntas (dibujo propio).
    Gemini,
    /// Una hoja con una lupa: los agentes que consultan documentación.
    DocSearch,
    Note,
    Edit,
    History,
    Up,
    Down,
    Logo,
    Flask,
    Save,
    Undo,
    Redo,
    /// Dos flechas en círculo: volver a leer.
    Refresh,
    /// Una marca de «sí».
    Check,
    Tabs,
    Outline,
    Snippet,
    Eye,
    Wrap,
    Split,
    Git,
    /// Dos páginas, una al lado de la otra.
    TwoPages,
    /// La página entera: una hoja entre dos topes, arriba y abajo.
    FitPage,
    /// Una impresora con su hoja.
    Print,
    /// Una flecha que sale de una bandeja: exportar.
    Export,
    /// Dos hojas, una sobre otra: copiar.
    Copy,
    /// Un clip: adjuntar.
    Attach,
    /// Un cuadrado lleno: parar.
    Stop,
    /// Una hoja con la esquina doblada: un fichero.
    File,
    /// Tres rayas cada vez más cortas: ordenar.
    Sort,
    /// Una «i» en un círculo: qué información se ve.
    Info,
    /// Una estrella de cuatro puntas con otra pequeña: lo que hace la IA.
    Spark,
}

pub fn draw_icon(p: &Painter, rect: Rect, icon: Icon, color: Color32, second: Color32) {
    let _ = second; // el logo lleva sus propios colores
    let s = Stroke::new(1.6, color);
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let at = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
    let line = |a: Pos2, b: Pos2| {
        p.line_segment([a, b], s);
    };
    match icon {
        Icon::Sidebar => {
            let b = Rect::from_min_max(at(-0.9, -0.65), at(0.9, 0.65));
            p.rect_stroke(b, 3.0, s, StrokeKind::Inside);
            line(at(-0.25, -0.65), at(-0.25, 0.65));
        }
        Icon::Folder => {
            p.line(
                vec![
                    at(-0.9, -0.6),
                    at(-0.3, -0.6),
                    at(-0.05, -0.3),
                    at(0.9, -0.3),
                    at(0.9, 0.65),
                    at(-0.9, 0.65),
                    at(-0.9, -0.6),
                ],
                s,
            );
        }
        Icon::Search => {
            p.circle_stroke(at(-0.15, -0.15), r * 0.55, s);
            line(at(0.27, 0.27), at(0.85, 0.85));
        }
        Icon::Terminal => {
            let b = Rect::from_min_max(at(-0.95, -0.7), at(0.95, 0.7));
            p.rect_stroke(b, 3.0, s, StrokeKind::Inside);
            p.line(vec![at(-0.55, -0.3), at(-0.2, 0.0), at(-0.55, 0.3)], s);
            line(at(0.0, 0.32), at(0.5, 0.32));
        }
        Icon::Gear => {
            p.circle_stroke(c, r * 0.32, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sn, cs) = a.sin_cos();
                line(at(cs * 0.58, sn * 0.58), at(cs * 0.9, sn * 0.9));
            }
            p.circle_stroke(c, r * 0.6, s);
        }
        Icon::ChevronDown => {
            p.line(vec![at(-0.5, -0.25), at(0.0, 0.3), at(0.5, -0.25)], s);
        }
        Icon::ChevronRight => {
            p.line(vec![at(-0.25, -0.5), at(0.3, 0.0), at(-0.25, 0.5)], s);
        }
        Icon::ChevronLeft => {
            p.line(vec![at(0.25, -0.5), at(-0.3, 0.0), at(0.25, 0.5)], s);
        }
        Icon::Close => {
            line(at(-0.6, -0.6), at(0.6, 0.6));
            line(at(-0.6, 0.6), at(0.6, -0.6));
        }
        Icon::Minimize => line(at(-0.65, 0.0), at(0.65, 0.0)),
        Icon::Fullscreen => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.line(vec![at(sx * 0.7, sy * 0.25), at(sx * 0.7, sy * 0.7), at(sx * 0.25, sy * 0.7)], s);
            }
        }
        Icon::Plus => {
            line(at(-0.6, 0.0), at(0.6, 0.0));
            line(at(0.0, -0.6), at(0.0, 0.6));
        }
        Icon::Claude => {
            // Un destello de rayos, como el de Claude.
            let c = rect.center();
            let r = rect.width().min(rect.height()) * 0.5;
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::PI / 4.0 + 0.2;
                let len = if k % 2 == 0 { 1.0 } else { 0.72 };
                let d = egui::vec2(a.cos(), a.sin());
                p.line_segment([c + d * r * 0.18, c + d * r * len], egui::Stroke::new((r * 0.22).max(1.4), color));
            }
        }
        Icon::Copilot => {
            // La cabeza (un rectángulo redondeado), dos gafas y la boca.
            let st = Stroke::new((r * 0.16).max(1.4), color);
            let head = Rect::from_min_max(at(-0.85, -0.55), at(0.85, 0.8));
            p.rect_stroke(head, r * 0.4, st, egui::StrokeKind::Middle);
            p.circle_filled(at(-0.36, -0.05), r * 0.26, color);
            p.circle_filled(at(0.36, -0.05), r * 0.26, color);
            p.line_segment([at(-0.25, 0.45), at(0.25, 0.45)], st);
        }
        Icon::OpenCode => {
            // El marco y, dentro, un bloque en la mitad de abajo.
            let st = Stroke::new((r * 0.16).max(1.4), color);
            p.rect_stroke(Rect::from_min_max(at(-0.75, -0.85), at(0.75, 0.85)), r * 0.08, st, egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(at(-0.38, -0.05), at(0.38, 0.5)), 0.0, color);
        }
        Icon::Codex => {
            // Un marco redondeado con «>_» dentro.
            let st = Stroke::new((r * 0.16).max(1.4), color);
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.75), at(0.9, 0.75)), r * 0.35, st, egui::StrokeKind::Middle);
            p.line(vec![at(-0.5, -0.3), at(-0.12, 0.0), at(-0.5, 0.3)], st);
            p.line_segment([at(0.08, 0.32), at(0.5, 0.32)], st);
        }
        Icon::Antigravity => {
            let st = Stroke::new((r * 0.2).max(1.5), color);
            p.line(vec![at(-0.7, 0.35), at(0.0, -0.8), at(0.7, 0.35)], st);
            p.line_segment([at(-0.45, 0.8), at(0.45, 0.8)], st);
        }
        Icon::Gemini => {
            // Cuatro puntas, cada una un rombo desde el centro.
            for (x, y) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                let k = 0.24;
                let side = |s: f32| at((x + s * y) * k, (y - s * x) * k);
                p.add(egui::Shape::convex_polygon(vec![c, side(1.0), at(x, y), side(-1.0)], color, Stroke::NONE));
            }
        }
        Icon::DocSearch => {
            // La hoja (con la esquina doblada y dos renglones) y, encima, una lupa.
            let s = Stroke::new((r * 0.13).max(1.4), color);
            p.line(vec![at(0.05, -0.9), at(-0.75, -0.9), at(-0.75, 0.75), at(-0.05, 0.75)], s);
            p.line(vec![at(0.05, -0.9), at(0.45, -0.5), at(0.45, -0.25)], s);
            p.line_segment([at(-0.48, -0.45), at(-0.05, -0.45)], s);
            p.line_segment([at(-0.48, -0.15), at(-0.2, -0.15)], s);
            p.circle_stroke(at(0.22, 0.22), r * 0.33, s);
            p.line_segment([at(0.46, 0.46), at(0.85, 0.85)], Stroke::new((r * 0.2).max(1.8), color));
        }
        Icon::Edit => {
            // Un lápiz en diagonal.
            p.line(vec![at(-0.75, 0.75), at(-0.7, 0.35), at(0.45, -0.8), at(0.8, -0.45), at(-0.35, 0.7), at(-0.75, 0.75)], s);
            line(at(0.25, -0.6), at(0.6, -0.25));
        }
        Icon::Note => {
            // Una hoja con la esquina doblada y renglones.
            p.line(vec![at(0.25, -0.85), at(-0.65, -0.85), at(-0.65, 0.85), at(0.65, 0.85), at(0.65, -0.45), at(0.25, -0.85), at(0.25, -0.45), at(0.65, -0.45)], s);
            line(at(-0.38, -0.1), at(0.38, -0.1));
            line(at(-0.38, 0.22), at(0.38, 0.22));
            line(at(-0.38, 0.54), at(0.12, 0.54));
        }
        Icon::History => {
            let c = rect.center();
            let r = rect.width().min(rect.height()) * 0.42;
            p.circle_stroke(c, r, s);
            line(at(0.0, -0.4), at(0.0, 0.0));
            line(at(0.0, 0.0), at(0.3, 0.2));
        }
        Icon::Lock => {
            // El cuerpo y el arco del candado.
            p.add(egui::Shape::closed_line(vec![at(-0.6, -0.05), at(0.6, -0.05), at(0.6, 0.8), at(-0.6, 0.8)], s));
            let arc: Vec<egui::Pos2> = (0..=10).map(|i| {
                let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                at(0.38 * a.cos(), -0.45 + 0.42 * a.sin())
            }).collect();
            p.line(arc, s);
            line(at(-0.38, -0.45), at(-0.38, -0.05));
            line(at(0.38, -0.45), at(0.38, -0.05));
        }
        Icon::Hammer => {
            // El mango en diagonal y la cabeza arriba.
            line(at(-0.7, 0.75), at(0.25, -0.2));
            let head = vec![at(-0.15, -0.55), at(0.35, -0.95), at(0.85, -0.45), at(0.35, 0.05)];
            p.add(egui::Shape::closed_line(head, s));
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(vec![at(-0.45, -0.6), at(0.6, 0.0), at(-0.45, 0.6)], egui::Color32::TRANSPARENT, s));
        }
        Icon::Spark => {
            let star = |x: f32, y: f32, k: f32| {
                let q = k * 0.28;
                let v = [(0.0, -k), (q, -q), (k, 0.0), (q, q), (0.0, k), (-q, q), (-k, 0.0), (-q, -q)];
                v.iter().map(|(a, b)| at(x + a, y + b)).collect::<Vec<_>>()
            };
            p.add(egui::Shape::closed_line(star(-0.15, 0.15, 0.78), s));
            p.add(egui::Shape::closed_line(star(0.68, -0.66, 0.3), Stroke::new(1.2, color)));
        }
        Icon::Up => {
            line(at(0.0, 0.6), at(0.0, -0.6));
            p.line(vec![at(-0.45, -0.15), at(0.0, -0.6), at(0.45, -0.15)], s);
        }
        Icon::Down => {
            line(at(0.0, -0.6), at(0.0, 0.6));
            p.line(vec![at(-0.45, 0.15), at(0.0, 0.6), at(0.45, 0.15)], s);
        }
        Icon::Save => {
            p.line(vec![at(-0.8, -0.8), at(0.45, -0.8), at(0.8, -0.45), at(0.8, 0.8), at(-0.8, 0.8), at(-0.8, -0.8)], s);
            p.line(vec![at(-0.45, 0.8), at(-0.45, 0.15), at(0.45, 0.15), at(0.45, 0.8)], s);
            p.line(vec![at(-0.4, -0.8), at(-0.4, -0.35), at(0.2, -0.35), at(0.2, -0.8)], s);
        }
        Icon::Undo | Icon::Redo => {
            let k = if icon == Icon::Undo { 1.0 } else { -1.0 };
            let mut pts = vec![at(-0.8 * k, -0.25), at(0.3 * k, -0.25)];
            for i in 1..=8 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 8.0;
                pts.push(at((0.3 + a.cos() * 0.425) * k, 0.175 + a.sin() * 0.425));
            }
            pts.push(at(-0.35 * k, 0.6));
            p.line(pts, s);
            p.line(vec![at(-0.42 * k, -0.63), at(-0.8 * k, -0.25), at(-0.42 * k, 0.13)], s);
        }
        Icon::TwoPages => {
            let rs = Stroke::new(1.4, color);
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.65), at(-0.1, 0.65)), 1.0, rs, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(0.1, -0.65), at(0.9, 0.65)), 1.0, rs, egui::StrokeKind::Middle);
        }
        Icon::Print => {
            // La hoja de arriba, el cuerpo y la hoja que sale.
            p.line(vec![at(-0.5, -0.25), at(-0.5, -0.85), at(0.5, -0.85), at(0.5, -0.25)], s);
            p.line(vec![at(-0.5, 0.45), at(-0.9, 0.45), at(-0.9, -0.25), at(0.9, -0.25), at(0.9, 0.45), at(0.5, 0.45)], s);
            p.rect_stroke(Rect::from_min_max(at(-0.5, 0.1), at(0.5, 0.85)), 0.0, s, StrokeKind::Middle);
        }
        Icon::Export => {
            p.line(vec![at(-0.85, 0.15), at(-0.85, 0.8), at(0.85, 0.8), at(0.85, 0.15)], s);
            line(at(0.0, 0.3), at(0.0, -0.8));
            p.line(vec![at(-0.42, -0.4), at(0.0, -0.82), at(0.42, -0.4)], s);
        }
        Icon::FitPage => {
            let rs = Stroke::new(1.4, color);
            p.rect_stroke(Rect::from_min_max(at(-0.45, -0.55), at(0.45, 0.55)), 1.0, rs, egui::StrokeKind::Middle);
            line(at(-0.75, -0.85), at(0.75, -0.85));
            line(at(-0.75, 0.85), at(0.75, 0.85));
        }
        Icon::Copy => {
            p.rect_stroke(Rect::from_min_max(at(-0.25, -0.25), at(0.8, 0.8)), 2.0, s, StrokeKind::Middle);
            p.line(vec![at(0.3, -0.5), at(0.3, -0.8), at(-0.8, -0.8), at(-0.8, 0.3), at(-0.5, 0.3)], s);
        }
        Icon::Attach => {
            // Un clip: dos tramos rectos unidos por arcos.
            let arc = |cx: f32, cy: f32, rr: f32, a0: f32, a1: f32| -> Vec<Pos2> { (0..=10).map(|i| { let a = a0 + (a1 - a0) * i as f32 / 10.0; at(cx + rr * a.cos(), cy + rr * a.sin()) }).collect() };
            let pi = std::f32::consts::PI;
            let mut pts = vec![at(0.35, -0.2), at(0.35, 0.45)];
            pts.extend(arc(0.0, 0.45, 0.35, 0.0, pi));
            pts.push(at(-0.35, -0.5));
            pts.extend(arc(0.05, -0.5, 0.4, pi, 2.0 * pi));
            pts.push(at(0.45, 0.25));
            p.line(pts, s);
            let mut inner = vec![at(-0.12, -0.45), at(-0.12, 0.35)];
            inner.extend(arc(0.0, 0.35, 0.12, pi, 0.0));
            inner.push(at(0.12, -0.2));
            p.line(inner, s);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(at(-0.55, -0.55), at(0.55, 0.55)), 2.0, color);
        }
        Icon::File => {
            p.line(vec![at(0.25, -0.85), at(-0.65, -0.85), at(-0.65, 0.85), at(0.65, 0.85), at(0.65, -0.45), at(0.25, -0.85), at(0.25, -0.45), at(0.65, -0.45)], s);
        }
        Icon::Sort => {
            // Tres rayas cada vez más cortas: el botón de ordenar.
            line(at(-0.8, -0.55), at(0.8, -0.55));
            line(at(-0.8, 0.0), at(0.45, 0.0));
            line(at(-0.8, 0.55), at(0.1, 0.55));
        }
        Icon::Info => {
            // Una «i» dentro de un círculo.
            p.circle_stroke(c, r * 0.85, s);
            p.circle_filled(at(0.0, -0.45), (r * 0.11).max(1.0), color);
            line(at(0.0, -0.08), at(0.0, 0.5));
        }
        Icon::Check => {
            p.line(vec![at(-0.7, 0.05), at(-0.2, 0.55), at(0.75, -0.5)], Stroke::new(2.0, color));
        }
        Icon::Refresh => {
            // Una circunferencia abierta arriba a la derecha, con su punta.
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + 0.45 + i as f32 * (2.0 * std::f32::consts::PI - 0.9) / 20.0;
                    at(a.cos() * 0.72, a.sin() * 0.72)
                })
                .collect();
            let end = *pts.last().unwrap();
            p.line(pts, s);
            p.line(vec![end + egui::vec2(-0.42 * r, -0.12 * r), end, end + egui::vec2(-0.08 * r, 0.42 * r)], s);
        }
        Icon::Split => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.65), at(0.9, 0.65)), 3.0, s, StrokeKind::Inside);
            line(at(0.0, -0.65), at(0.0, 0.65));
        }
        Icon::Git => {
            line(at(-0.45, -0.45), at(-0.45, 0.45));
            p.circle_stroke(at(-0.45, -0.68), r * 0.2, s);
            p.circle_stroke(at(-0.45, 0.68), r * 0.2, s);
            p.circle_stroke(at(0.5, -0.35), r * 0.2, s);
            p.line(vec![at(0.5, -0.15), at(0.5, 0.05), at(-0.45, 0.3)], s);
        }
        Icon::Tabs => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.65), at(0.9, 0.65)), 3.0, s, StrokeKind::Inside);
            line(at(-0.9, -0.15), at(0.9, -0.15));
            line(at(-0.15, -0.65), at(-0.15, -0.15));
        }
        Icon::Outline => {
            line(at(-0.45, -0.55), at(0.85, -0.55));
            line(at(-0.05, 0.0), at(0.85, 0.0));
            line(at(-0.05, 0.55), at(0.85, 0.55));
            p.circle_filled(at(-0.78, -0.55), r * 0.12, color);
            p.circle_filled(at(-0.38, 0.0), r * 0.12, color);
            p.circle_filled(at(-0.38, 0.55), r * 0.12, color);
        }
        Icon::Snippet => {
            for k in [1.0f32, -1.0] {
                p.line(
                    vec![at(-0.3 * k, -0.8), at(-0.55 * k, -0.8), at(-0.55 * k, -0.2), at(-0.85 * k, 0.0), at(-0.55 * k, 0.2), at(-0.55 * k, 0.8), at(-0.3 * k, 0.8)],
                    s,
                );
            }
        }
        Icon::Eye => {
            p.line(
                vec![at(-0.95, 0.0), at(-0.5, -0.42), at(0.0, -0.58), at(0.5, -0.42), at(0.95, 0.0), at(0.5, 0.42), at(0.0, 0.58), at(-0.5, 0.42), at(-0.95, 0.0)],
                s,
            );
            p.circle_stroke(c, r * 0.24, s);
        }
        Icon::Wrap => {
            line(at(-0.85, -0.6), at(0.85, -0.6));
            p.line(vec![at(-0.85, 0.0), at(0.55, 0.0), at(0.85, 0.15), at(0.85, 0.45), at(0.55, 0.6), at(0.0, 0.6)], s);
            p.line(vec![at(0.25, 0.35), at(0.0, 0.6), at(0.25, 0.85)], s);
            line(at(-0.85, 0.6), at(-0.4, 0.6));
        }
        Icon::Logo => crate::logo::draw(p, rect),
        Icon::Flask => {
            // Un matraz: el cuello, el cuerpo y el líquido.
            p.line(vec![at(-0.25, -0.85), at(-0.25, -0.2), at(-0.8, 0.75), at(0.8, 0.75), at(0.25, -0.2), at(0.25, -0.85)], s);
            line(at(-0.45, -0.85), at(0.45, -0.85));
            line(at(-0.5, 0.25), at(0.5, 0.25));
        }
    }
}

/// Un botón de texto. `on`: encendido, en el color de acento.
pub fn button(ui: &mut Ui, rect: Rect, id: Id, label: &str, lk: &Look, enabled: bool, on: bool) -> Response {
    let label = crate::i18n::tr(label);
    let label: &str = &label;
    let t = &lk.t;
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let (bg, fg) = if on {
        (t.accent, t.on_accent)
    } else if !enabled {
        (t.raised, t.muted)
    } else if resp.is_pointer_button_down_on() {
        (t.border, t.fg)
    } else if resp.hovered() {
        (mix(t.raised, t.border, 0.6), t.fg)
    } else {
        (t.raised, t.fg)
    };
    p.rect_filled(rect, lk.radius.min(rect.height() * 0.5), bg);
    let font = if on { ui_bold(lk.size) } else { ui_font(lk.size) };
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp
}

/// Un botón con borde de acento, como «Cerrar» en los diálogos.
pub fn outline_button(ui: &mut Ui, rect: Rect, id: Id, label: &str, lk: &Look, primary: bool) -> Response {
    let label = crate::i18n::tr(label);
    let label: &str = &label;
    let t = &lk.t;
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let color = if primary { t.accent } else { t.border };
    let rad = lk.radius.min(rect.height() * 0.5);
    if resp.hovered() {
        p.rect_filled(rect, rad, mix(t.surface, color, 0.25));
    }
    p.rect_stroke(rect, rad, Stroke::new(1.5, color), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, ui_bold(lk.size), if primary { t.accent } else { t.fg });
    resp
}

pub fn icon_button(ui: &mut Ui, rect: Rect, id: Id, icon: Icon, lk: &Look, on: bool, flat: bool) -> Response {
    let t = &lk.t;
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let rad = lk.radius.min(rect.height() * 0.5);
    if on {
        p.rect_filled(rect, rad, t.raised);
    } else if resp.hovered() {
        p.rect_filled(rect, rad, mix(t.raised, t.border, if flat { 0.0 } else { 0.6 }));
    } else if !flat {
        p.rect_filled(rect, rad, t.raised);
    }
    let color = if on { t.accent } else if resp.hovered() { t.fg } else if flat { t.muted } else { t.fg };
    let side = (rect.height().min(rect.width()) * 0.62).min(lk.size * 1.4);
    draw_icon(p, Rect::from_center_size(rect.center(), vec2(side, side)), icon, color, t.vnc);
    resp
}

/// Una caja de texto de una línea, con el borde de acento mientras tiene el teclado.
pub fn field(ui: &mut Ui, rect: Rect, id: Id, text: &mut String, hint: &str, lk: &Look, monospace: bool) -> Response {
    let hint = crate::i18n::tr(hint);
    let hint: &str = &hint;
    let t = &lk.t;
    let focused = ui.memory(|m| m.has_focus(id));
    let rad = lk.radius.min(rect.height() * 0.5);
    ui.painter().rect_filled(rect, rad, t.surface);
    ui.painter().rect_stroke(
        rect,
        rad,
        Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { t.accent } else { t.border }),
        StrokeKind::Inside,
    );
    let font = if monospace { mono(lk.size) } else { ui_font(lk.size) };
    let inner = rect.shrink2(vec2(9.0, 2.0));
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(font)
        .text_color(t.fg)
        .hint_text(egui::RichText::new(hint).color(t.muted))
        .desired_width(inner.width())
        .align(egui::Align2::LEFT_CENTER)
        .margin(egui::Margin::ZERO);
    let resp = ui.put(inner, edit);
    text_edit_context_menu(resp, id, text)
}

/// El menú de texto del clic derecho, compartido por los campos y el chat del agente.
pub fn text_edit_context_menu(mut resp: Response, id: Id, text: &mut String) -> Response {
    // El menú del clic derecho, como en el código: elegir todo, copiar y pegar.
    let mut pasted = false;
    resp.context_menu(|ui| {
        use egui::text::{CCursor, CCursorRange};
        let ctx = ui.ctx().clone();
        let sel = egui::TextEdit::load_state(&ctx, id).and_then(|s| s.cursor.char_range());
        if ui.button(crate::i18n::tr("Seleccionar todo")).clicked() {
            let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::select_all_str(text)));
            egui::TextEdit::store_state(&ctx, id, st);
            ctx.memory_mut(|m| m.request_focus(id));
            ui.close();
        }
        let has = sel.is_some() || !text.is_empty();
        if ui.add_enabled(has, egui::Button::new(crate::i18n::tr("Copiar"))).clicked() {
            let s = sel.map(|r| r.slice_str(text).to_string()).unwrap_or_else(|| text.clone());
            if !s.is_empty() {
                ctx.copy_text(s);
            }
            ui.close();
        }
        if ui.button(crate::i18n::tr("Pegar")).clicked() {
            if let Some(s) = crate::sys::clip_text().filter(|s| !s.is_empty()) {
                let s = crate::cliphist::line_endings(&s);
                let (a, b) = sel.map(|r| {
                    let range = r.as_sorted_char_range();
                    let byte = |n: usize| text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len());
                    (byte(range.start.0), byte(range.end.0))
                }).unwrap_or((text.len(), text.len()));
                let end = text[..a].chars().count() + s.chars().count();
                text.replace_range(a..b, &s);
                pasted = true;
                ctx.memory_mut(|m| m.request_focus(id));
                let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
                st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(end), CCursor::new(end))));
                egui::TextEdit::store_state(&ctx, id, st);
            }
            ui.close();
        }
    });
    if pasted { resp.mark_changed(); }
    resp
}

/// Una casilla con su texto. Devuelve si se ha pulsado y hasta dónde llega.
pub fn checkbox(ui: &mut Ui, pos: Pos2, h: f32, id: Id, label: &str, value: &mut bool, lk: &Look) -> (bool, f32) {
    let label = crate::i18n::tr(label);
    let label: &str = &label;
    let t = &lk.t;
    let font = ui_font(lk.size);
    let w = text_w(ui.painter(), label, font.clone());
    let side = (lk.size * 1.15).round();
    let rect = Rect::from_min_size(pos, vec2(side + 8.0 + w, h));
    let resp = ui.interact(rect, id, Sense::click());
    if resp.clicked() {
        *value = !*value;
    }
    let p = ui.painter();
    let b = Rect::from_min_size(pos2(pos.x, rect.center().y - side * 0.5), vec2(side, side));
    let rad = (lk.radius * 0.6).min(4.0);
    if *value {
        p.rect_filled(b, rad, t.accent);
        p.line(
            vec![
                pos2(b.left() + side * 0.22, b.center().y),
                pos2(b.left() + side * 0.42, b.bottom() - side * 0.26),
                pos2(b.right() - side * 0.2, b.top() + side * 0.26),
            ],
            Stroke::new(2.0, t.on_accent),
        );
    } else {
        p.rect_filled(b, rad, t.surface);
        p.rect_stroke(b, rad, Stroke::new(1.0, if resp.hovered() { t.muted } else { t.border }), StrokeKind::Inside);
    }
    p.text(pos2(b.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, font, t.fg);
    (resp.clicked(), rect.right())
}
