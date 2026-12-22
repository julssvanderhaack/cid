//! Plegar código y los marcadores. Un pliegue se guarda por la línea que lo
//! abre; lo que esconde se calcula por las llaves (`{` … `}`), por la
//! sangría (Python, YAML…) o por los títulos de Markdown. Cuando una edición
//! añade o quita líneas, los pliegues y marcadores de debajo se desplazan.

use crate::doc::{disp_col, Doc};
use std::collections::HashMap;

/// De las líneas plegadas y marcadas se recuerda cómo empiezan.
const SEEN: usize = 300;

#[derive(Default)]
pub struct Folds {
    /// Las líneas que abren un pliegue cerrado.
    pub closed: Vec<usize>,
    /// Las líneas marcadas (Ctrl+F2).
    pub marks: Vec<usize>,
    /// Lo escondido ahora: (primera, última) línea, ordenado.
    pub hidden: Vec<(usize, usize)>,
    cache: HashMap<usize, Option<usize>>,
    cache_ver: u64,
    lines: usize,
    /// El texto de las líneas plegadas y marcadas, para seguirlas al editar.
    seen: HashMap<usize, String>,
}

fn indent_of(text: &str) -> Option<usize> {
    let t = text.trim_start();
    if t.is_empty() {
        None
    } else {
        Some(disp_col(text, text.chars().count() - t.chars().count()))
    }
}

fn heading_level(text: &str) -> Option<usize> {
    let n = text.chars().take_while(|c| *c == '#').count();
    (n > 0 && n <= 6 && text[n..].starts_with(' ')).then_some(n)
}

impl Doc {
    /// Hasta qué línea llega el bloque que abre `line` (lo que se escondería).
    pub fn fold_end(&mut self, line: usize) -> Option<usize> {
        let ver = self.buf.version();
        if self.folds.cache_ver != ver {
            self.folds.cache.clear();
            self.folds.cache_ver = ver;
        }
        if let Some(v) = self.folds.cache.get(&line) {
            return *v;
        }
        let v = self.compute_fold_end(line);
        self.folds.cache.insert(line, v);
        v
    }

    fn compute_fold_end(&self, line: usize) -> Option<usize> {
        let n = self.buf.len_lines();
        // (en uno grande no se pliega: buscar dónde acaba un bloque lo recorre)
        if line + 1 >= n || self.big() || self.buf.long_len(line).is_some() {
            return None;
        }
        // Un volcado de visor_pv: cada sección, hasta la siguiente.
        if self.syn.fp {
            return crate::fpdump::section_end(&self.buf, line);
        }
        let text = self.buf.line_text(line);
        // Los títulos de Markdown: hasta el siguiente del mismo nivel o mayor.
        if self.name.ends_with(".md") || self.name.ends_with(".markdown") {
            let level = heading_level(&text)?;
            let mut end = line;
            for j in line + 1..n {
                let t = self.buf.line_text(j);
                if heading_level(&t).is_some_and(|l| l <= level) {
                    break;
                }
                if !t.trim().is_empty() {
                    end = j;
                }
            }
            return (end > line).then_some(end);
        }
        // Una llave (o corchete, o paréntesis) abierta al final de la línea.
        let trimmed = text.trim_end();
        let code = trimmed.split("//").next().unwrap_or(trimmed).trim_end();
        if let Some(open) = code.chars().last().filter(|c| matches!(c, '{' | '[' | '(')) {
            let close = match open {
                '{' => '}',
                '[' => ']',
                _ => ')',
            };
            let start = self.buf.line_start(line) + code.chars().count() - 1;
            let total = self.buf.len_chars();
            let mut depth = 0i32;
            let mut p = start;
            let stop = total.min(start + 400_000);
            while p < stop {
                match self.buf.char_at(p) {
                    Some(c) if c == open => depth += 1,
                    Some(c) if c == close => {
                        depth -= 1;
                        if depth == 0 {
                            let m = self.buf.line_of(p);
                            // La línea que cierra se queda a la vista.
                            let starts_closed = self.buf.line_text(m).trim_start().starts_with(close);
                            let end = if starts_closed { m.saturating_sub(1) } else { m };
                            return (end > line).then_some(end);
                        }
                    }
                    _ => {}
                }
                p += 1;
            }
            return None;
        }
        // Estilo Allman: la llave sola en la línea de abajo.
        if self.buf.line_text(line + 1).trim() == "{" && indent_of(&text) == indent_of(&self.buf.line_text(line + 1)) {
            return self.compute_fold_end(line + 1).map(|e| e.max(line + 1));
        }
        // Por la sangría: lo que sigue más sangrado.
        let base = indent_of(&text)?;
        let mut end = line;
        for j in line + 1..n.min(line + 100_000) {
            let t = self.buf.line_text(j);
            match indent_of(&t) {
                None => continue,
                Some(i) if i > base => end = j,
                Some(_) => break,
            }
        }
        (end > line).then_some(end)
    }

    /// Pone al día lo escondido; se llama antes de dibujar.
    pub fn fold_refresh(&mut self) {
        // Si la edición ha añadido o quitado líneas, desplazar lo de debajo.
        let n = self.buf.len_lines();
        if self.folds.lines != 0 && self.folds.lines != n {
            let delta = n as isize - self.folds.lines as isize;
            let pivot = self.edit_line;
            let seen = std::mem::take(&mut self.folds.seen);
            let buf = &self.buf;
            let shift = |v: &mut Vec<usize>| {
                v.retain(|l| delta >= 0 || *l <= pivot || *l as isize > pivot as isize - delta);
                for l in v.iter_mut() {
                    // La línea donde se editó baja si su texto está ahora más abajo.
                    let moved = *l == pivot
                        && delta > 0
                        && seen.get(l).is_some_and(|t| {
                            let to = (*l as isize + delta) as usize;
                            to < n && buf.line_head(to, SEEN) == *t && buf.line_head(*l, SEEN) != *t
                        });
                    if *l > pivot || moved {
                        *l = (*l as isize + delta).max(0) as usize;
                    }
                }
                v.retain(|l| *l < n);
                v.sort_unstable();
                v.dedup();
            };
            shift(&mut self.folds.closed);
            shift(&mut self.folds.marks);
        }
        // Tras recargar el fichero (más corto) puede quedar algo más allá del final.
        self.folds.closed.retain(|l| *l < n);
        self.folds.marks.retain(|l| *l < n);
        self.folds.lines = n;
        self.folds.seen = self.folds.closed.iter().chain(self.folds.marks.iter()).map(|l| (*l, self.buf.line_head(*l, SEEN))).collect();
        let mut hidden = Vec::new();
        let closed = self.folds.closed.clone();
        let mut keep = Vec::new();
        for h in closed {
            if let Some(end) = self.fold_end(h) {
                hidden.push((h + 1, end));
                keep.push(h);
            }
        }
        self.folds.closed = keep;
        hidden.sort_unstable();
        // Un cursor dentro de lo escondido abre el pliegue.
        let cl = self.buf.line_of(self.caret.min(self.buf.len_chars()));
        if hidden.iter().any(|(a, b)| cl >= *a && cl <= *b) {
            self.folds.closed.retain(|h| !(cl > *h && self.folds.hidden.iter().chain(hidden.iter()).any(|(a, b)| *a == h + 1 && cl <= *b)));
            hidden.retain(|(a, b)| !(cl >= *a && cl <= *b));
        }
        self.folds.hidden = hidden;
    }

    pub fn is_hidden(&self, line: usize) -> bool {
        self.folds.hidden.iter().any(|(a, b)| line >= *a && line <= *b)
    }

    /// La línea visible más cercana yendo en esa dirección.
    pub fn skip_hidden(&self, mut line: usize, down: bool) -> usize {
        for (a, b) in &self.folds.hidden {
            if line >= *a && line <= *b {
                line = if down { b + 1 } else { a - 1 };
            }
        }
        line.min(self.buf.len_lines() - 1)
    }

    pub fn toggle_fold(&mut self, line: usize) {
        if let Some(i) = self.folds.closed.iter().position(|h| *h == line) {
            self.folds.closed.remove(i);
        } else if self.fold_end(line).is_some() {
            self.folds.closed.push(line);
            self.folds.closed.sort_unstable();
            // El cursor no puede quedar dentro.
            let cl = self.buf.line_of(self.caret);
            if let Some(end) = self.fold_end(line) {
                if cl > line && cl <= end {
                    self.set_caret(self.buf.line_end(line), false);
                }
            }
        }
        self.fold_refresh();
    }

    /// El bloque donde está el cursor (o el que abre su línea).
    pub fn fold_here(&mut self, fold: bool) {
        let cl = self.buf.line_of(self.caret.min(self.buf.len_chars()));
        if !fold {
            // Abrir el de esta línea, o el que la contiene.
            if self.folds.closed.contains(&cl) {
                self.toggle_fold(cl);
            }
            return;
        }
        if self.big() {
            return;
        }
        let mut l = cl;
        loop {
            if !self.folds.closed.contains(&l) && self.fold_end(l).is_some_and(|e| e >= cl) {
                self.toggle_fold(l);
                return;
            }
            if l == 0 {
                return;
            }
            l -= 1;
        }
    }

    pub fn fold_all(&mut self, fold: bool) {
        self.folds.closed.clear();
        if fold && !self.big() {
            let n = self.buf.len_lines().min(200_000);
            let mut l = 0;
            while l < n {
                // Solo los de fuera: los de dentro quedan escondidos con ellos.
                match self.fold_end(l) {
                    Some(end) => {
                        self.folds.closed.push(l);
                        l = end + 1;
                    }
                    None => l += 1,
                }
            }
            let cl = self.buf.line_of(self.caret);
            if self.folds.closed.iter().any(|h| cl > *h && self.compute_fold_end(*h).is_some_and(|e| cl <= e)) {
                let h = *self.folds.closed.iter().rev().find(|h| **h < cl).unwrap();
                self.set_caret(self.buf.line_end(h), false);
            }
        }
        self.fold_refresh();
    }

    pub fn toggle_mark(&mut self) {
        let cl = self.buf.line_of(self.caret.min(self.buf.len_chars()));
        self.toggle_mark_at(cl);
    }

    pub fn toggle_mark_at(&mut self, line: usize) {
        match self.folds.marks.binary_search(&line) {
            Ok(i) => {
                self.folds.marks.remove(i);
            }
            Err(i) => self.folds.marks.insert(i, line),
        }
        self.fold_refresh();
    }

    /// Al marcador siguiente (o anterior), dando la vuelta.
    pub fn next_mark(&mut self, down: bool) -> bool {
        let marks = &self.folds.marks;
        if marks.is_empty() {
            return false;
        }
        let cl = self.buf.line_of(self.caret.min(self.buf.len_chars()));
        let target = if down {
            marks.iter().find(|l| **l > cl).or(marks.first())
        } else {
            marks.iter().rev().find(|l| **l < cl).or(marks.last())
        };
        if let Some(&l) = target {
            self.set_caret(self.buf.line_start(l.min(self.buf.len_lines() - 1)), false);
            self.center = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::doc::Doc;
    use crate::syntax::Syntaxes;

    #[test]
    fn folds() {
        let syn = Syntaxes::new();
        let mut d = Doc::untitled(1, 1, &syn);
        d.insert_text("int f() {\n    a();\n    b();\n}\nint g;\n");
        assert_eq!(d.fold_end(0), Some(2));
        d.set_caret(0, false);
        d.toggle_fold(0);
        assert!(d.is_hidden(1) && d.is_hidden(2) && !d.is_hidden(3));
        assert_eq!(d.skip_hidden(1, true), 3);
        // Una línea nueva encima desplaza el pliegue.
        d.set_caret(0, false);
        d.insert_text("// hola\n");
        d.fold_refresh();
        assert_eq!(d.folds.closed, vec![1]);
        assert!(d.is_hidden(2) && !d.is_hidden(1));

        let mut p = Doc::untitled(2, 1, &syn);
        p.insert_text("def f():\n    x = 1\n\n    return x\ny = 2\n");
        assert_eq!(p.fold_end(0), Some(3));
    }
}
