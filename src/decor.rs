//! Lo que el editor dibuja además del texto: guías de sangría, la cabecera
//! fija, los colores CSS y el minimapa.

use crate::doc::{disp_col, Doc};
use egui::Color32;

/// Zonas del editor que se pueden pulsar (guardadas del fotograma anterior).
#[derive(Clone, Copy, Debug)]
pub enum Hot {
    /// El «⋯» de una línea plegada.
    Fold(usize),
    /// Una muestra de color: dónde está su texto y el color.
    Color(usize, usize, Color32),
    /// Una línea de la cabecera fija.
    Sticky(usize),
    /// Un botón de un conflicto: (conflicto, 0 la mía · 1 la suya · 2 ambas · 3 comparar).
    Conflict(usize, u8),
    /// La bombilla de los arreglos.
    Bulb,
    /// El ▶ de una prueba (su línea).
    Test(usize),
}

pub fn indent_cols(text: &str) -> Option<usize> {
    let t = text.trim_start();
    if t.is_empty() {
        None
    } else {
        Some(disp_col(text, text.chars().count() - t.chars().count()))
    }
}

/// La sangría que tiene (o hereda, si está en blanco) una línea.
pub fn guide_indent(doc: &Doc, line: usize) -> usize {
    if let Some(i) = indent_cols(&doc.buf.line_text(line)) {
        return i;
    }
    let n = doc.buf.len_lines();
    let next = (line + 1..n.min(line + 40)).find_map(|l| indent_cols(&doc.buf.line_text(l))).unwrap_or(0);
    let prev = (line.saturating_sub(40)..line).rev().find_map(|l| indent_cols(&doc.buf.line_text(l))).unwrap_or(0);
    next.min(prev)
}

fn is_header_candidate(text: &str) -> bool {
    let t = text.trim_start();
    !(t.starts_with('}')
        || t.starts_with(')')
        || t.starts_with(']')
        || t.starts_with('#')
        || t.starts_with("//")
        || t.starts_with("/*")
        || t.starts_with('*')
        || t.starts_with("--")
        || t.starts_with("<!--"))
}

/// `} else {`, `} else if x {`, `} catch (e) {`…: cierra un bloque y abre otro.
fn continues_block(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('}') && t.ends_with('{') && t.len() > 2
}

/// Las líneas que abren los bloques donde está `line` (de fuera a dentro),
/// todas, como en VS Code: la clase o el `impl`, la función y los bloques
/// hasta el de dentro. Nunca más de `limit`: si no caben, se quita primero lo
/// de fuera de la función, y luego los de en medio; la función se queda la
/// primera.
pub fn sticky_lines(doc: &Doc, line: usize, limit: usize) -> Vec<usize> {
    let n = doc.buf.len_lines();
    let Some(mut cur) = (line..n.min(line + 50)).find_map(|l| indent_cols(&doc.buf.line_text(l))) else {
        return vec![];
    };
    let mut out = Vec::new();
    for l in (line.saturating_sub(10_000)..line).rev() {
        if cur == 0 {
            break;
        }
        let text = doc.buf.line_text(l);
        if let Some(i) = indent_cols(&text) {
            if i < cur && is_header_candidate(&text) && !doc.is_hidden(l) && !starts_quiet(doc, l, &text) {
                // Una llave sola en su línea: la cabecera es la de antes.
                let mut h = l;
                if text.trim() == "{" && l > 0 && indent_cols(&doc.buf.line_text(l - 1)).is_some() {
                    h = l - 1;
                }
                out.push(h);
                cur = i;
            } else if i < cur && continues_block(&text) && !doc.is_hidden(l) && !starts_quiet(doc, l, &text) {
                // `} else {`, `} catch … {`: abre el bloque donde estás. Como
                // en VS Code, va él solo: el `if` de arriba ya se cerró.
                out.push(l);
                cur = i;
            }
        }
    }
    out.reverse();
    let limit = limit.max(1);
    if out.len() <= limit {
        return out;
    }
    // No caben: fuera lo de fuera de la función…
    let func = out.iter().rposition(|l| defines_fn(doc, *l)).unwrap_or(0);
    out.drain(..func.min(out.len() - limit));
    // …y si aún sobran, la función la primera y detrás los de más dentro.
    if out.len() > limit {
        let inner = out.split_off(out.len() - (limit - 1));
        out.truncate(if limit > 1 { 1 } else { 0 });
        out.extend(inner);
    }
    out
}

/// La cabecera fija cuando arriba del todo se ve la fila `first` (`line_at`
/// da la línea de cada fila), como en VS Code: la fila `i` de la cabecera
/// lleva el bloque que contiene la línea que queda debajo de ella, de fuera a
/// dentro, mientras le quede algo debajo. Así un bloque sale en cuanto su
/// cabecera sube y se va justo cuando sube su llave de cierre.
pub fn sticky_header(doc: &Doc, first: usize, limit: usize, line_at: impl Fn(usize) -> usize) -> Vec<usize> {
    let mut heads: Vec<usize> = Vec::new();
    for i in 0..limit.max(1) {
        let chain = sticky_lines(doc, line_at(first + i), usize::MAX);
        if chain.len() <= i || chain[..i] != heads[..] {
            break;
        }
        heads.push(chain[i]);
    }
    heads
}

/// La línea empieza dentro de una cadena o de un comentario de varias líneas
/// (si ya está coloreada): no abre ningún bloque aunque no tenga sangría.
fn starts_quiet(doc: &Doc, line: usize, text: &str) -> bool {
    use crate::syntax::Class;
    let b = text.len() - text.trim_start().len();
    if doc.syn.spans(line).is_some_and(|sp| sp.iter().any(|s| (s.start as usize) <= b && b < s.end as usize && matches!(s.cls, Class::String | Class::Comment)))
    {
        return true;
    }
    // Las comillas que cierran una cadena que viene de la línea de antes.
    if line > 0 && text.trim_start().starts_with(['"', '\'', '`']) {
        let prev = doc.buf.line_text(line - 1);
        let end = prev.trim_end().len();
        return end > 0 && doc.syn.spans(line - 1).is_some_and(|sp| sp.iter().any(|s| s.cls == Class::String && s.start == 0 && s.end as usize >= end));
    }
    false
}

/// La línea define una función (según el coloreado, o por cómo empieza).
fn defines_fn(doc: &Doc, line: usize) -> bool {
    if doc.syn.spans(line).is_some_and(|sp| sp.iter().any(|s| s.def == 1)) {
        return true;
    }
    let text = doc.buf.line_text(line);
    let mut words = text.split_whitespace();
    words.any(|w| {
        let w = w.split('(').next().unwrap_or(w);
        matches!(w, "fn" | "def" | "function" | "func" | "fun" | "sub" | "procedure")
    })
}

fn hex(s: &str) -> Option<u8> {
    u8::from_str_radix(s, 16).ok()
}

/// Los colores escritos en una línea: `#rgb`, `#rrggbb`, `#rrggbbaa`,
/// `rgb(…)` y `rgba(…)`. Devuelve (desde, hasta) en caracteres y el color.
pub fn find_colors(text: &str) -> Vec<(usize, usize, Color32)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '#' && (i == 0 || !chars[i - 1].is_alphanumeric() && chars[i - 1] != '&') {
            let len = chars[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
            let after_ok = chars.get(i + 1 + len).is_none_or(|c| !(c.is_alphanumeric() || *c == '_' || *c == '-'));
            if matches!(len, 3 | 4 | 6 | 8) && after_ok {
                let h: String = chars[i + 1..i + 1 + len].iter().collect();
                let color = match len {
                    3 | 4 => {
                        let d = |k: usize| hex(&h[k..k + 1].repeat(2));
                        let a = if len == 4 { d(3) } else { Some(255) };
                        d(0).zip(d(1)).zip(d(2)).zip(a).map(|(((r, g), b), a)| Color32::from_rgba_unmultiplied(r, g, b, a))
                    }
                    _ => {
                        let d = |k: usize| hex(&h[k * 2..k * 2 + 2]);
                        let a = if len == 8 { d(3) } else { Some(255) };
                        d(0).zip(d(1)).zip(d(2)).zip(a).map(|(((r, g), b), a)| Color32::from_rgba_unmultiplied(r, g, b, a))
                    }
                };
                if let Some(color) = color {
                    out.push((i, i + 1 + len, color));
                }
                i += 1 + len;
                continue;
            }
        }
        if (c == 'r' || c == 'R') && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let rest: String = chars[i..chars.len().min(i + 40)].iter().collect();
            let lower = rest.to_lowercase();
            let head = if lower.starts_with("rgba(") {
                5
            } else if lower.starts_with("rgb(") {
                4
            } else {
                0
            };
            if head > 0 {
                if let Some(close) = rest.find(')') {
                    let inner = &rest[head..close];
                    let parts: Vec<&str> = inner.split([',', ' ', '/']).map(str::trim).filter(|p| !p.is_empty()).collect();
                    let num = |p: &str| -> Option<f32> {
                        if let Some(pc) = p.strip_suffix('%') {
                            pc.parse::<f32>().ok().map(|v| v / 100.0 * 255.0)
                        } else {
                            p.parse::<f32>().ok()
                        }
                    };
                    if parts.len() == 3 || parts.len() == 4 {
                        let rgb: Option<Vec<f32>> = parts[..3].iter().map(|p| num(p)).collect();
                        let a = match parts.get(3) {
                            Some(p) => p.strip_suffix('%').map(|v| v.parse::<f32>().ok().map(|v| v / 100.0)).unwrap_or_else(|| p.parse::<f32>().ok()),
                            None => Some(1.0),
                        };
                        if let (Some(rgb), Some(a)) = (rgb, a) {
                            let b = |v: f32| v.round().clamp(0.0, 255.0) as u8;
                            let color = Color32::from_rgba_unmultiplied(b(rgb[0]), b(rgb[1]), b(rgb[2]), b(a * 255.0));
                            let end = i + rest[..=close].chars().count();
                            out.push((i, end, color));
                            i = end;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Escribe un color en el mismo estilo que `orig`.
pub fn format_color(orig: &str, c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if orig.trim_start().to_lowercase().starts_with("rgb") {
        if a == 255 && !orig.to_lowercase().starts_with("rgba") {
            format!("rgb({r}, {g}, {b})")
        } else {
            let fa = (a as f32 / 255.0 * 100.0).round() / 100.0;
            format!("rgba({r}, {g}, {b}, {fa})")
        }
    } else {
        let upper = orig.chars().any(|c| c.is_ascii_uppercase());
        let s = if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") };
        if upper {
            s.to_uppercase()
        } else {
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        let c = find_colors("color: #fff; background: rgba(10, 20, 30, 0.5); #define x #12345g");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0..c[0].1, 7..11);
        assert_eq!(c[0].2, Color32::WHITE);
        assert_eq!(c[1].2.to_srgba_unmultiplied()[..3], [10, 20, 30]);
        assert_eq!(format_color("#FFF", Color32::from_rgb(255, 0, 16)), "#FF0010");
        assert_eq!(format_color("rgb(1,2,3)", Color32::from_rgb(4, 5, 6)), "rgb(4, 5, 6)");
        assert!(find_colors("#include <x>").is_empty());
    }

    #[test]
    fn sticky() {
        let syn = crate::syntax::Syntaxes::new();
        let mut d = Doc::untitled(1, 1, &syn);
        d.insert_text("fn a() {\n    if x {\n        uno();\n\n        dos();\n    }\n}\n");
        assert_eq!(sticky_lines(&d, 4, 10), vec![0, 1]);
        assert_eq!(sticky_lines(&d, 5, 10), vec![0]);
        assert!(sticky_lines(&d, 0, 10).is_empty());
        let mut a = Doc::untitled(2, 1, &syn);
        a.insert_text("int f()\n{\n    x();\n}\n");
        assert_eq!(sticky_lines(&a, 2, 10), vec![0]);
        // En el `else`: su `} else {`, sin el `if`, que ya se cerró.
        let mut e = Doc::untitled(3, 1, &syn);
        e.insert_text("fn c() {\n    if x {\n        uno();\n    } else {\n        dos();\n    }\n}\n");
        assert_eq!(sticky_lines(&e, 4, 10), vec![0, 3]);
        assert_eq!(sticky_lines(&e, 2, 10), vec![0, 1]);
        // Una escalera de `else if`: solo la rama donde estás.
        let mut g = Doc::untitled(4, 1, &syn);
        g.insert_text("fn d() {\n    if a {\n        x();\n    } else if b {\n        y();\n    } else {\n        z();\n    }\n}\n");
        assert_eq!(sticky_lines(&g, 6, 10), vec![0, 5]);
    }

    #[test]
    fn cabecera_como_vscode() {
        let syn = crate::syntax::Syntaxes::new();
        let mut d = Doc::untitled(1, 1, &syn);
        d.insert_text("impl A {\n    fn b() {\n        if x {\n            uno();\n            dos();\n        } else {\n            tres();\n            cuatro();\n        }\n        cinco();\n    }\n}\n");
        let h = |first: usize| sticky_header(&d, first, 10, |r| r);
        // El `impl` y la función no se van mientras se está dentro.
        assert_eq!(h(2), vec![0, 1, 2]);
        // El `if` se va cuando su `} else {` llega debajo; luego sale el `else`.
        assert_eq!(h(3), vec![0, 1]);
        assert_eq!(h(4), vec![0, 1, 5]);
        assert_eq!(h(5), vec![0, 1, 5]);
        // Cerrado el `else`, la función sigue.
        assert_eq!(h(8), vec![0, 1]);
        assert_eq!(h(10), vec![0]);
    }

    #[test]
    fn sticky_no_pierde_la_funcion() {
        let syn = crate::syntax::Syntaxes::new();
        // Muy anidado: la función va la primera aunque no quepan todos.
        let mut d = Doc::untitled(1, 1, &syn);
        d.insert_text("impl A {\n    fn b() {\n        if x {\n            for y in z {\n                match y {\n                    _ => {\n                        c();\n                    }\n                }\n            }\n        }\n    }\n}\n");
        // Todos, de fuera a dentro, como en VS Code: el `impl` también.
        assert_eq!(sticky_lines(&d, 6, 10), vec![0, 1, 2, 3, 4, 5]);
        // Sin sitio para el `impl`: se va él antes que la función.
        assert_eq!(sticky_lines(&d, 6, 5), vec![1, 2, 3, 4, 5]);
        // Sin sitio: la función la primera y los de más dentro.
        assert_eq!(sticky_lines(&d, 6, 3), vec![1, 4, 5]);
        // Poco anidado: cabe también lo de fuera.
        assert_eq!(sticky_lines(&d, 2, 10), vec![0, 1]);
        // Una cadena de varias líneas sin sangría dentro de la función.
        let mut s = Doc::untitled(2, 1, &syn);
        s.insert_text("fn t() {\n    let x = r#\"\nhola\nadiós\n\"#;\n    uno();\n}\n");
        s.syn.set_syntax(syn.detect("x.rs", ""));
        s.syn.ensure(&syn, &s.buf, 20, std::time::Duration::from_secs(5));
        assert_eq!(sticky_lines(&s, 5, 10), vec![0]);
    }
}
