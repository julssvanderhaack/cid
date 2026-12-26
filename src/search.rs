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

/// Todas las veces que `query` sale en el texto (dentro de una línea). Va
/// letra a letra por los trozos de la cuerda, sin copiar ninguna línea.
pub fn find_all(buf: &Buffer, query: &str, ignore_case: bool) -> Vec<Match> {
    let mut out = Vec::new();
    let fold = |c: char| {
        if !ignore_case {
            c
        } else if c.is_ascii() {
            c.to_ascii_lowercase()
        } else {
            lower(c)
        }
    };
    let q: Vec<char> = query.chars().map(fold).collect();
    let Some(&q0) = q.first() else { return out };
    // Cuánto de lo buscado vale todavía cuando la letra `i` no coincide (KMP).
    let mut back = vec![0; q.len()];
    let mut k = 0;
    for i in 1..q.len() {
        while k > 0 && q[i] != q[k] {
            k = back[k - 1];
        }
        k += (q[i] == q[k]) as usize;
        back[i] = k;
    }
    let rope = buf.rope();
    let (mut at, mut have) = (0, 0); // el byte del trozo y cuántas letras coinciden ya
    for chunk in rope.chunks() {
        let ascii = chunk.is_ascii();
        if have == 0 && ascii {
            // Sin la primera letra no empieza ninguna aquí.
            let starts = |b: &u8| fold(*b as char) == q0;
            if !q0.is_ascii() || !chunk.as_bytes().iter().any(starts) {
                at += chunk.len();
                continue;
            }
        }
        for (b, c) in chunk.char_indices() {
            let f = fold(c);
            while have > 0 && f != q[have] {
                have = back[have - 1];
            }
            have += (f == q[have]) as usize;
            if have == q.len() {
                have = 0;
                let end = rope.byte_to_char(at + b) + 1;
                let start = end - q.len();
                let line = rope.char_to_line(start);
                let ls = rope.line_to_char(line);
                out.push(Match { line, start: start - ls, end: end - ls });
                if out.len() >= MATCH_MAX {
                    return out;
                }
            } else if c == '\n' {
                have = 0; // una coincidencia no pasa de línea
            }
        }
        at += chunk.len();
    }
    out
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
    fn por_trozos_igual_que_por_lineas() {
        // Varios KB, para que haya coincidencias partidas entre dos trozos.
        let text = "aab aaab AaB İstanbul K ñandú ÑANDÚ 日本語\naa\nab x".repeat(700);
        let b = Buffer::new(&text);
        for q in ["aab", "a", "aa", "ñandú", "istanbul", "k", "本語", "x", "zz", "b aaab AaB", "\n", "b\n"] {
            for ic in [false, true] {
                assert_eq!(find_all(&b, q, ic), find_in(b.rope().lines().map(|l| l.chars()), q, ic), "{q:?} {ic}");
            }
        }
    }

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
