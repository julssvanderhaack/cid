//! Editar a la vez la etiqueta de apertura y la de cierre (HTML, XML, Vue…):
//! al cambiar el nombre de `<div` cambia el de su `</div>`, y al revés.

use crate::doc::Doc;

/// Lo que se sabe antes de escribir: dónde empieza el nombre de esta
/// etiqueta, cuánto mide, y dónde está el de su pareja (en caracteres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    version: u64,
    start: usize,
    len: usize,
    partner: usize,
    partner_len: usize,
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
}

const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Si `pos` está en el nombre de una etiqueta: (inicio, fin, es de cierre).
fn name_at(t: &[char], pos: usize) -> Option<(usize, usize, bool)> {
    let pos = pos.min(t.len());
    let mut s = pos;
    while s > 0 && is_name(t[s - 1]) {
        s -= 1;
    }
    let mut e = pos;
    while e < t.len() && is_name(t[e]) {
        e += 1;
    }
    if s >= 1 && t[s - 1] == '<' {
        Some((s, e, false))
    } else if s >= 2 && t[s - 1] == '/' && t[s - 2] == '<' {
        Some((s, e, true))
    } else {
        None
    }
}

/// Las etiquetas con ese nombre: (inicio del nombre, es de cierre, se cierra sola).
fn tags_named(t: &[char], name: &[char]) -> Vec<(usize, bool, bool)> {
    let mut out = Vec::new();
    let n = name.len();
    let mut i = 0;
    while i + 1 + n <= t.len() {
        if t[i] != '<' {
            i += 1;
            continue;
        }
        let close = t.get(i + 1) == Some(&'/');
        let s = i + 1 + close as usize;
        if s + n <= t.len() && t[s..s + n] == *name && !t.get(s + n).is_some_and(|c| is_name(*c)) {
            let mut self_closing = false;
            if !close {
                // Hasta su «>», sin meterse en otra etiqueta.
                let mut k = s + n;
                while k < t.len() && t[k] != '>' && t[k] != '<' {
                    k += 1;
                }
                self_closing = k < t.len() && t[k] == '>' && t[k - 1] == '/';
            }
            out.push((s, close, self_closing));
            i = s + n;
            continue;
        }
        i += 1;
    }
    out
}

/// La pareja de la etiqueta cuyo nombre está en `s..e`.
fn partner(t: &[char], s: usize, e: usize, close: bool) -> Option<usize> {
    let name: Vec<char> = t[s..e].to_vec();
    if name.is_empty() || VOID.iter().any(|v| v.eq_ignore_ascii_case(&name.iter().collect::<String>())) {
        return None;
    }
    let tags = tags_named(t, &name);
    let me = tags.iter().position(|x| x.0 == s)?;
    if tags[me].2 {
        return None; // <div/>
    }
    let mut depth = 0i32;
    if !close {
        for &(p, c, sc) in &tags[me + 1..] {
            if sc {
                continue;
            }
            if c {
                if depth == 0 {
                    return Some(p);
                }
                depth -= 1;
            } else {
                depth += 1;
            }
        }
    } else {
        for &(p, c, sc) in tags[..me].iter().rev() {
            if sc {
                continue;
            }
            if !c {
                if depth == 0 {
                    return Some(p);
                }
                depth -= 1;
            } else {
                depth += 1;
            }
        }
    }
    None
}

/// Las sintaxis donde tiene sentido.
pub fn applies(syntax: &str) -> bool {
    let s = syntax.to_ascii_lowercase();
    ["html", "xml", "vue", "svelte", "svg", "jsx", "tsx", "php", "astro", "xhtml"].iter().any(|k| s.contains(k))
}

/// Antes de lo que se escriba: la pareja de la etiqueta del cursor, si la hay
/// (o la de antes, si se sigue en el mismo nombre).
pub fn before(doc: &Doc) -> Option<Link> {
    if doc.multi() || doc.buf.len_chars() > 1_000_000 {
        return None;
    }
    if let Some(l) = doc.tag_link.filter(|l| l.version == doc.buf.version() && (l.start..=l.start + l.len).contains(&doc.caret)) {
        return Some(l);
    }
    let t: Vec<char> = doc.buf.text().chars().collect();
    let (s, e, close) = name_at(&t, doc.caret)?;
    let p = partner(&t, s, e, close)?;
    Some(Link { version: doc.buf.version(), start: s, len: e - s, partner: p, partner_len: e - s })
}

/// Después: si el nombre ha cambiado, el de la pareja también.
pub fn after(doc: &mut Doc, link: Option<Link>) {
    let Some(l) = link else {
        doc.tag_link = None;
        return;
    };
    if doc.buf.version() == l.version {
        doc.tag_link = Some(l);
        return;
    }
    let t: Vec<char> = doc.buf.text().chars().collect();
    let caret = doc.caret;
    // Sigue en el nombre de la misma etiqueta (que empieza donde empezaba).
    let Some((s, e, _)) = name_at(&t, caret).filter(|(s, _, _)| *s == l.start) else {
        doc.tag_link = None;
        return;
    };
    let delta = (e - s) as isize - l.len as isize;
    // La pareja se ha movido si estaba detrás.
    let p = if l.partner > l.start { (l.partner as isize + delta) as usize } else { l.partner };
    // Donde se espera la pareja tiene que seguir habiendo un nombre de etiqueta entero.
    let whole = p + l.partner_len <= t.len()
        && p >= 1
        && (t[p - 1] == '<' || (p >= 2 && t[p - 1] == '/' && t[p - 2] == '<'))
        && !t.get(p + l.partner_len).is_some_and(|c| is_name(*c));
    if !whole {
        doc.tag_link = None;
        return;
    }
    let new: String = t[s..e].iter().collect();
    let old: String = t[p..p + l.partner_len].iter().collect();
    if new != old {
        doc.buf.hold = true;
        doc.replace_range(p, p + l.partner_len, &new);
        doc.buf.hold = false;
        // replace_range deja el cursor tras lo cambiado: vuelve a su sitio.
        let back = if p < s { (caret as isize + (new.chars().count() as isize - l.partner_len as isize)) as usize } else { caret };
        doc.set_caret(back, false);
    }
    let start = if p < s { (s as isize + new.chars().count() as isize - l.partner_len as isize) as usize } else { s };
    let partner_now = p;
    doc.tag_link = Some(Link { version: doc.buf.version(), start, len: e - s, partner: partner_now, partner_len: new.chars().count() });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn finds_partners() {
        let t = chars("<div><div>a</div><br><img/></div>");
        // El primer «div» (nombre en 1..4) se cierra con el último.
        assert_eq!(partner(&t, 1, 4, false), Some(29));
        assert_eq!(partner(&t, 29, 32, true), Some(1));
        assert_eq!(partner(&t, 6, 9, false), Some(13));
        assert_eq!(partner(&t, 18, 20, false), None); // br
        assert_eq!(name_at(&t, 2), Some((1, 4, false)));
        assert_eq!(name_at(&t, 11), None);
    }
}

#[cfg(test)]
mod doc_tests {
    use super::*;
    use crate::syntax::Syntaxes;

    #[test]
    fn renames_partner_and_undoes_together() {
        let syn = Syntaxes::new();
        let src = "<div>\n  <div>x</div>\n</div>\n";
        let mut d = Doc::from_text(1, src, None, "a.html".into(), &syn);
        d.set_caret(4, false); // tras «<div»
        for c in ["s", "e", "c"] {
            let l = before(&d);
            d.type_text(c);
            after(&mut d, l);
        }
        assert_eq!(d.buf.text(), "<divsec>\n  <div>x</div>\n</divsec>\n");
        for _ in 0..3 {
            let l = before(&d);
            d.backspace(false);
            after(&mut d, l);
        }
        assert_eq!(d.buf.text(), src);
        // Deshacer no deja una sin la otra.
        while d.buf.can_undo() {
            d.undo();
            let t = d.buf.text();
            let open = t.lines().next().unwrap().to_string();
            let close = t.lines().nth(2).unwrap().to_string();
            assert_eq!(open.trim_start_matches('<'), close.trim_start_matches("</"), "{t:?}");
        }
    }
}
