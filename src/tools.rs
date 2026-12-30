//! Las herramientas de edición, como las de gedit: comentar, mover y ordenar
//! líneas, mayúsculas y minúsculas, unir líneas, quitar espacios finales, la
//! fecha, las estadísticas del documento, el paréntesis pareja y cerrar solos
//! los paréntesis y las comillas.

use crate::doc::Doc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    ToggleComment,
    MoveUp,
    MoveDown,
    SortLines,
    SortReverse,
    Unique,
    Upper,
    Lower,
    Title,
    JoinLines,
    TrimTrailing,
    DeleteLine,
    InsertDate,
    TabsToSpaces,
    SpacesToTabs,
}

/// Cómo se comenta una línea en ese lenguaje: (prefijo, sufijo).
pub fn comment_for(syntax: &str) -> (&'static str, &'static str) {
    let n = syntax.to_lowercase();
    // Los nombres de una letra («r») valen como palabra entera, no como letra suelta dentro de otra.
    let any = |names: &[&str]| names.iter().any(|x| if x.len() == 1 { n.split(|c: char| !c.is_alphanumeric()).any(|w| w == *x) } else { n.contains(x) });
    if any(&["html", "xml", "markdown", "svg", "vue"]) {
        ("<!-- ", " -->")
    } else if n == "css" {
        ("/* ", " */")
    } else if any(&["python", "shell", "bash", "yaml", "toml", "ruby", "makefile", "perl", "dockerfile", "cmake", "ini", "conf", "nix", "r", "fish", "zsh", "tcl", "powershell", "elixir", "julia", "gitignore", "properties", "awk", "sed"])
        && !any(&["rust", "javascript", "typescript", "groovy", "kotlin", "protobuf", "markdown", "ocaml", "erlang"])
    {
        ("# ", "")
    } else if any(&["lua", "sql", "haskell", "ada", "elm", "vhdl"]) {
        ("-- ", "")
    } else if any(&["lisp", "scheme", "clojure", "assembly", "asm"]) {
        ("; ", "")
    } else if (any(&["tex"]) && !n.contains("text")) || any(&["erlang", "matlab", "prolog"]) {
        ("% ", "")
    } else if any(&["vim"]) {
        ("\" ", "")
    } else if any(&["batch"]) {
        ("REM ", "")
    } else {
        ("// ", "")
    }
}

impl Doc {
    /// Las líneas que toca la selección (o la del cursor): primera y última.
    fn line_span(&self) -> (usize, usize) {
        let n = self.buf.len_chars();
        let (a, b) = (self.caret.min(self.anchor).min(n), self.caret.max(self.anchor).min(n));
        let first = self.buf.line_of(a);
        let mut last = self.buf.line_of(b);
        // Una selección que acaba al principio de una línea no la incluye.
        if last > first && b == self.buf.line_start(last) {
            last -= 1;
        }
        (first, last)
    }

    /// Cambia las líneas `first..=last` por `lines` y las deja elegidas.
    fn set_lines(&mut self, first: usize, last: usize, lines: &[String]) {
        let (a, b) = (self.buf.line_start(first), self.buf.line_end(last));
        let text = lines.join("\n");
        if self.buf.slice(a, b) == text {
            return;
        }
        self.single_cursor();
        self.buf.break_group();
        self.replace_range(a, b, &text);
        self.buf.break_group();
        self.anchor = a;
        self.caret = a + text.chars().count();
    }

    fn lines(&self, first: usize, last: usize) -> Vec<String> {
        (first..=last).map(|l| self.buf.line_text(l)).collect()
    }

    pub fn toggle_comment(&mut self, syntax: &str) {
        let (pre, post) = comment_for(syntax);
        let (first, last) = self.line_span();
        let lines = self.lines(first, last);
        let p = pre.trim_end();
        let q = post.trim_start();
        let full: Vec<&String> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
        let all = !full.is_empty() && full.iter().all(|l| l.trim_start().starts_with(p) && l.trim_end().ends_with(q));
        // La sangría común: ahí va el comentario.
        // Solo espacios y tabuladores (un byte cada uno): el corte vale para todas las líneas.
        let indent = full.iter().map(|l| l.len() - l.trim_start_matches([' ', '\t']).len()).min().unwrap_or(0);
        let out: Vec<String> = lines
            .iter()
            .map(|l| {
                if l.trim().is_empty() {
                    return l.clone();
                }
                if all {
                    let lead = &l[..l.len() - l.trim_start().len()];
                    let mut rest = l.trim_start()[p.len()..].to_string();
                    if pre.ends_with(' ') && rest.starts_with(' ') {
                        rest.remove(0);
                    }
                    if !q.is_empty() {
                        if let Some(cut) = rest.trim_end().strip_suffix(q).map(str::len) {
                            rest.truncate(cut);
                            if post.starts_with(' ') && rest.ends_with(' ') {
                                rest.pop();
                            }
                        }
                    }
                    format!("{lead}{rest}")
                } else {
                    format!("{}{pre}{}{post}", &l[..indent], &l[indent..])
                }
            })
            .collect();
        let single = first == last && self.selection().is_none();
        let caret = self.caret;
        let before = self.buf.len_chars() as isize;
        self.set_lines(first, last, &out);
        if single {
            let d = self.buf.len_chars() as isize - before;
            let pos = ((caret as isize + d).max(self.buf.line_start(first) as isize) as usize).min(self.buf.line_end(first));
            self.set_caret(pos, false);
        }
    }

    pub fn move_lines(&mut self, down: bool) {
        let (first, last) = self.line_span();
        let n = self.buf.len_lines();
        if (down && last + 1 >= n) || (!down && first == 0) {
            return;
        }
        let (caret, anchor) = (self.caret, self.anchor);
        let (from, to) = if down { (first, last + 1) } else { (first - 1, last) };
        let mut lines = self.lines(from, to);
        let delta: isize = if down {
            let moved = lines.pop().unwrap();
            let d = moved.chars().count() as isize + 1;
            lines.insert(0, moved);
            d
        } else {
            let moved = lines.remove(0);
            let d = -(moved.chars().count() as isize + 1);
            lines.push(moved);
            d
        };
        self.set_lines(from, to, &lines);
        // Lo elegido va con sus líneas; si acababa al principio de la línea de
        // después y ahora son las últimas, se queda al final del texto.
        let n = self.buf.len_chars() as isize;
        self.caret = (caret as isize + delta).clamp(0, n) as usize;
        self.anchor = (anchor as isize + delta).clamp(0, n) as usize;
        self.reveal = true;
    }

    pub fn apply_tool(&mut self, tool: Tool, syntax: &str) {
        match tool {
            Tool::ToggleComment => self.toggle_comment(syntax),
            Tool::MoveUp => self.move_lines(false),
            Tool::MoveDown => self.move_lines(true),
            Tool::SortLines | Tool::SortReverse | Tool::Unique => {
                // Sin nada elegido: todo el fichero.
                let (first, last) = if self.selection().is_some() { self.line_span() } else { (0, self.buf.len_lines() - 1) };
                let mut lines = self.lines(first, last);
                let tail_empty = lines.last().is_some_and(|l| l.is_empty()) && lines.len() > 1;
                if tail_empty {
                    lines.pop();
                }
                match tool {
                    Tool::Unique => {
                        let mut seen = std::collections::HashSet::new();
                        lines.retain(|l| seen.insert(l.clone()));
                    }
                    _ => {
                        lines.sort_by_key(|a| a.to_lowercase());
                        if tool == Tool::SortReverse {
                            lines.reverse();
                        }
                    }
                }
                if tail_empty {
                    lines.push(String::new());
                }
                self.set_lines(first, last, &lines);
            }
            Tool::Upper | Tool::Lower | Tool::Title => {
                let (a, b) = match self.selection() {
                    Some(s) => s,
                    None => match crate::code::word_at(self, self.caret) {
                        Some((a, b, _)) => (a, b),
                        None => return,
                    },
                };
                let text = self.buf.slice(a, b);
                let new = match tool {
                    Tool::Upper => text.to_uppercase(),
                    Tool::Lower => text.to_lowercase(),
                    _ => {
                        let mut out = String::with_capacity(text.len());
                        let mut start = true;
                        for c in text.chars() {
                            if c.is_alphanumeric() {
                                if start {
                                    out.extend(c.to_uppercase());
                                } else {
                                    out.extend(c.to_lowercase());
                                }
                                start = false;
                            } else {
                                out.push(c);
                                start = true;
                            }
                        }
                        out
                    }
                };
                if new != text {
                    self.single_cursor();
                    self.buf.break_group();
                    self.replace_range(a, b, &new);
                    self.buf.break_group();
                    self.anchor = a;
                    self.caret = a + new.chars().count();
                }
            }
            Tool::JoinLines => {
                let (first, mut last) = self.line_span();
                if first == last {
                    last = (first + 1).min(self.buf.len_lines() - 1);
                }
                let lines = self.lines(first, last);
                let mut joined = lines[0].trim_end().to_string();
                for l in &lines[1..] {
                    if !l.trim().is_empty() {
                        joined.push(' ');
                        joined.push_str(l.trim());
                    }
                }
                self.set_lines(first, last, &[joined]);
                let end = self.caret;
                self.set_caret(end, false);
            }
            Tool::TrimTrailing => {
                self.trim_trailing();
            }
            Tool::DeleteLine => {
                let (first, last) = self.line_span();
                let n = self.buf.len_lines();
                let (a, b) = if last + 1 < n {
                    (self.buf.line_start(first), self.buf.line_start(last + 1))
                } else if first > 0 {
                    (self.buf.line_end(first - 1), self.buf.line_end(last))
                } else {
                    (0, self.buf.line_end(last))
                };
                self.single_cursor();
                self.buf.break_group();
                self.replace_range(a, b, "");
                self.buf.break_group();
                let line = first.min(self.buf.len_lines() - 1);
                self.set_caret(self.buf.line_start(line), false);
            }
            Tool::InsertDate => {
                let s = crate::sys::date("%Y-%m-%d %H:%M", None);
                if !s.is_empty() {
                    self.single_cursor();
                    self.insert_text(&s);
                }
            }
            Tool::TabsToSpaces | Tool::SpacesToTabs => {
                let width = if self.indent == "\t" { 4 } else { self.indent.len().max(1) };
                let last = self.buf.len_lines() - 1;
                let lines: Vec<String> = self
                    .lines(0, last)
                    .into_iter()
                    .map(|l| {
                        let lead_len = l.len() - l.trim_start_matches([' ', '\t']).len();
                        let cols: usize = l[..lead_len].chars().fold(0, |c, ch| if ch == '\t' { c + width - c % width } else { c + 1 });
                        let lead = if tool == Tool::TabsToSpaces { " ".repeat(cols) } else { format!("{}{}", "\t".repeat(cols / width), " ".repeat(cols % width)) };
                        format!("{lead}{}", &l[lead_len..])
                    })
                    .collect();
                let caret = self.caret;
                self.set_lines(0, last, &lines);
                self.indent = if tool == Tool::TabsToSpaces { " ".repeat(width) } else { "\t".to_string() };
                self.set_caret(caret.min(self.buf.len_chars()), false);
            }
        }
    }

    /// Quita los espacios del final de las líneas. Devuelve cuántas ha tocado.
    pub fn trim_trailing(&mut self) -> usize {
        self.trim_trailing_but(None)
    }

    /// Lo mismo, sin tocar esa línea (en la que se está escribiendo).
    pub fn trim_trailing_but(&mut self, but: Option<usize>) -> usize {
        let caret = self.caret;
        let mut edits: Vec<(usize, usize)> = Vec::new();
        for line in (0..self.buf.len_lines()).filter(|l| Some(*l) != but) {
            let text = self.buf.line_text(line);
            let keep = text.trim_end_matches([' ', '\t']).chars().count();
            let n = text.chars().count();
            if keep < n {
                let ls = self.buf.line_start(line);
                edits.push((ls + keep, ls + n));
            }
        }
        if edits.is_empty() {
            return 0;
        }
        self.single_cursor();
        self.buf.break_group();
        self.buf.hold = true;
        let mut new_caret = caret;
        for (a, b) in edits.iter().rev() {
            self.replace_range(*a, *b, "");
            if caret >= *b {
                new_caret -= b - a;
            } else if caret > *a {
                new_caret -= caret - a;
            }
        }
        self.buf.hold = false;
        self.buf.break_group();
        self.set_caret(new_caret.min(self.buf.len_chars()), false);
        edits.len()
    }

    /// Líneas, palabras y caracteres del documento y de lo elegido.
    pub fn stats(&self) -> String {
        let count = |text: &str| -> (usize, usize, usize, usize) {
            let lines = if text.is_empty() { 0 } else { text.lines().count().max(1) };
            (lines, text.split_whitespace().count(), text.chars().count(), text.chars().filter(|c| !c.is_whitespace()).count())
        };
        let all = self.buf.text();
        let (l, w, c, n) = count(&all);
        let mut out = format!("«{}»\n\nLíneas: {l}\nPalabras: {w}\nCaracteres: {c}\nCaracteres sin espacios: {n}\nBytes: {}", self.name, all.len());
        if let Some(sel) = self.selected_text() {
            let (l, w, c, n) = count(&sel);
            out.push_str(&format!("\n\nLo elegido\nLíneas: {l}\nPalabras: {w}\nCaracteres: {c}\nCaracteres sin espacios: {n}"));
        }
        out
    }

    /// El paréntesis, corchete o llave pareja del que hay junto al cursor.
    pub fn bracket_pair(&self) -> Option<(usize, usize)> {
        const OPEN: &str = "([{";
        const CLOSE: &str = ")]}";
        let n = self.buf.len_chars();
        let caret = self.caret.min(n);
        for pos in [caret, caret.wrapping_sub(1)] {
            let Some(c) = (pos < n).then(|| self.buf.char_at(pos)).flatten() else { continue };
            if let Some(i) = OPEN.find(c) {
                let (open, close) = (c, CLOSE.as_bytes()[i] as char);
                let mut depth = 0;
                for p in pos..n.min(pos + 40_000) {
                    match self.buf.char_at(p) {
                        Some(x) if x == open => depth += 1,
                        Some(x) if x == close => {
                            depth -= 1;
                            if depth == 0 {
                                return Some((pos, p));
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
            if let Some(i) = CLOSE.find(c) {
                let (close, open) = (c, OPEN.as_bytes()[i] as char);
                let mut depth = 0;
                let mut p = pos + 1;
                let stop = pos.saturating_sub(40_000);
                while p > stop {
                    p -= 1;
                    match self.buf.char_at(p) {
                        Some(x) if x == close => depth += 1,
                        Some(x) if x == open => {
                            depth -= 1;
                            if depth == 0 {
                                return Some((p, pos));
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
        }
        None
    }

    /// Escribir con cierre automático: `(` pone también `)`, y escribir el
    /// cierre que ya está lo salta. Devuelve si se ha encargado del texto.
    pub fn type_paired(&mut self, text: &str) -> bool {
        let mut it = text.chars();
        let (Some(c), None) = (it.next(), it.next()) else { return false };
        let next = self.buf.char_at(self.caret);
        let closer = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '"' | '\'' | '`' => Some(c),
            _ => None,
        };
        // Lo elegido se envuelve.
        if let (Some(close), Some((a, b))) = (closer, self.selection()) {
            let inner = self.buf.slice(a, b);
            self.buf.break_group();
            self.replace_range(a, b, &format!("{c}{inner}{close}"));
            self.buf.break_group();
            self.anchor = a + 1;
            self.caret = b + 1;
            return true;
        }
        if self.selection().is_some() {
            return false;
        }
        // El cierre que ya está escrito se salta.
        if matches!(c, ')' | ']' | '}' | '"' | '\'' | '`') && next == Some(c) {
            let prev = self.caret.checked_sub(1).and_then(|p| self.buf.char_at(p));
            if !(matches!(c, '"' | '\'' | '`') && prev == Some('\\')) {
                self.set_caret(self.caret + 1, false);
                return true;
            }
        }
        let Some(close) = closer else { return false };
        let free = next.is_none_or(|n| n.is_whitespace() || ")]}>,;:".contains(n));
        if !free {
            return false;
        }
        if matches!(c, '"' | '\'' | '`') {
            // Una comilla tras una letra es un apóstrofo o el cierre de otra.
            let prev = self.caret.checked_sub(1).and_then(|p| self.buf.char_at(p));
            if prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == c || p == '\\') {
                return false;
            }
        }
        self.type_text(&format!("{c}{close}"));
        self.set_caret(self.caret - 1, false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Syntaxes;

    fn doc(text: &str) -> Doc {
        let syn = Syntaxes::new();
        let mut d = Doc::untitled(1, 1, &syn);
        d.insert_text(text);
        d
    }

    #[test]
    fn comment_markers_by_language() {
        assert_eq!(comment_for("R").0, "# ");
        assert_eq!(comment_for("Python").0, "# ");
        // La «r» suelta dentro de otro nombre no cuenta.
        for l in ["Dart", "Verilog", "Fortran (Modern)", "ActionScript", "Protocol Buffer"] {
            assert_eq!(comment_for(l).0, "// ", "{l}");
        }
        assert_eq!(comment_for("Clojure").0, "; ");
        assert_eq!(comment_for("Prolog").0, "% ");
        assert_eq!(comment_for("LaTeX").0, "% ");
        assert_eq!(comment_for("Plain Text").0, "// ");
    }

    #[test]
    fn comment_with_wide_whitespace() {
        // Una línea empieza por un espacio ideográfico (3 bytes) y la otra por uno normal.
        let mut d = doc("\u{3000}uno\n dos");
        d.anchor = 0;
        d.caret = d.buf.len_chars();
        d.toggle_comment("Rust");
        assert_eq!(d.buf.text(), "// \u{3000}uno\n//  dos");
        // Quitar un comentario de bloque que se solapa consigo mismo no rompe nada.
        let mut d = doc("<!-->");
        d.toggle_comment("HTML");
    }

    #[test]
    fn comment_and_lines() {
        let mut d = doc("  uno\n  dos\ntres");
        d.anchor = 0;
        d.caret = 9;
        d.toggle_comment("Rust");
        assert_eq!(d.buf.text(), "  // uno\n  // dos\ntres");
        d.toggle_comment("Rust");
        assert_eq!(d.buf.text(), "  uno\n  dos\ntres");
        d.set_caret(0, false);
        d.move_lines(true);
        assert_eq!(d.buf.text(), "  dos\n  uno\ntres");
        d.apply_tool(Tool::SortReverse, "");
        assert_eq!(d.buf.text(), "tres\n  uno\n  dos");
        d.set_caret(0, false);
        d.apply_tool(Tool::DeleteLine, "");
        assert_eq!(d.buf.text(), "  uno\n  dos");
        d.toggle_comment("HTML");
        assert_eq!(d.buf.text(), "  <!-- uno -->\n  dos");
        d.toggle_comment("HTML");
        assert_eq!(d.buf.text(), "  uno\n  dos");
    }

    #[test]
    fn pairs_and_trim() {
        let mut d = doc("f");
        assert!(d.type_paired("("));
        assert_eq!(d.buf.text(), "f()");
        assert!(d.type_paired(")"));
        assert_eq!(d.caret, 3);
        assert_eq!(d.bracket_pair(), Some((1, 2)));
        let mut d = doc("a  \nb\t\nc");
        assert_eq!(d.trim_trailing(), 2);
        assert_eq!(d.buf.text(), "a\nb\nc");
    }
}
