//! Buscar y reemplazar en el texto abierto, como el Buscar de Xedit.

use crate::buffer::Buffer;

pub const MATCH_MAX: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub start: usize, // caracteres dentro de la línea
    pub end: usize,
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Todas las veces que `query` sale en el texto (dentro de una línea).
pub fn find_all(buf: &Buffer, query: &str, ignore_case: bool) -> Vec<Match> {
    find_in(buf.rope().lines().map(|l| l.chars()), query, ignore_case)
}

/// Lo mismo en unos textos sueltos (los párrafos y las celdas de una nota):
/// la «línea» de cada coincidencia es el número del texto.
pub fn find_in<I: Iterator<Item = char>>(texts: impl Iterator<Item = I>, query: &str, ignore_case: bool) -> Vec<Match> {
    let mut out = Vec::new();
    let q: Vec<char> = if ignore_case { query.chars().map(lower).collect() } else { query.chars().collect() };
    if q.is_empty() {
        return out;
    }
    let mut chars: Vec<char> = Vec::new();
    for (line, l) in texts.enumerate() {
        chars.clear();
        if ignore_case {
            chars.extend(l.map(lower));
        } else {
            chars.extend(l);
        }
        if chars.len() < q.len() {
            continue;
        }
        let mut i = 0;
        while i + q.len() <= chars.len() {
            if chars[i] == q[0] && chars[i..i + q.len()] == q[..] {
                out.push(Match { line, start: i, end: i + q.len() });
                if out.len() >= MATCH_MAX {
                    return out;
                }
                i += q.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Con «Ignorar mayúsculas», el nuevo se escribe como estaba el viejo:
/// PUERTO → PORT, Puerto → Port, puerto → port.
pub fn adapt_case(found: &str, replacement: &str, ignore_case: bool) -> String {
    if !ignore_case || !found.chars().any(|c| c.is_alphabetic()) {
        return replacement.to_string();
    }
    let letters = || found.chars().filter(|c| c.is_alphabetic());
    if letters().all(|c| c.is_uppercase()) && letters().count() > 1 {
        replacement.to_uppercase()
    } else if found.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut cs = replacement.chars();
        match cs.next() {
            Some(f) => f.to_uppercase().chain(cs).collect(),
            None => String::new(),
        }
    } else {
        replacement.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_adapts() {
        let b = Buffer::new("El puerto\nPUERTO y Puerto\nnada");
        let m = find_all(&b, "puerto", true);
        assert_eq!(m.len(), 3);
        assert_eq!(m[1], Match { line: 1, start: 0, end: 6 });
        assert_eq!(find_all(&b, "puerto", false).len(), 1);
        assert_eq!(adapt_case("PUERTO", "port", true), "PORT");
        assert_eq!(adapt_case("Puerto", "port", true), "Port");
        assert_eq!(adapt_case("puerto", "port", true), "port");
        assert_eq!(adapt_case("PUERTO", "port", false), "port");
    }
}
