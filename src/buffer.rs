//! El texto de un fichero abierto: una cuerda (rope) para insertar y borrar
//! rápido en cualquier sitio, deshacer y rehacer por pasos, y el historial de
//! cambios por línea como el de Notepad++: cada línea recuerda el cambio que la tocó por última vez.
//!
//! Las posiciones son índices de carácter en todo el texto. Dentro, las
//! líneas se separan siempre con '\n'; el salto del fichero se repone al
//! guardar.

use ropey::Rope;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Same,
    Unsaved,
    Saved,
}

struct Edit {
    insert: bool,
    at: usize,
    len: usize, // caracteres
    text: String,
    group: u64,
    seq: u64,
    prev: Vec<u64>, // las marcas de sus líneas antes
}

/// Desde cuántos caracteres una línea es «larga»: se dibuja partida en filas
/// y solo se prepara el trozo que se ve.
pub const LONG_LINE: usize = 10_000;

pub struct Buffer {
    rope: Rope,
    /// Las líneas largas, por orden: (línea, caracteres).
    longs: Vec<(usize, usize)>,
    seqs: Vec<u64>, // por línea: el cambio que la tocó (0: como vino)
    edits: Vec<Edit>,
    done: usize, // [0, done) aplicados; el resto se puede rehacer
    groups: u64,
    open: u64,
    changes: u64,
    saved: u64,
    saved_state: u64,
    /// La primera línea cambiada desde que se puso a usize::MAX.
    pub touched: usize,
    /// Mientras está puesto, break_group no hace nada: todo va al mismo paso
    /// de deshacer (lo que hacen varios cursores a la vez).
    pub hold: bool,
    /// Cuándo fue el último cambio.
    edited: std::time::Instant,
}

impl Buffer {
    /// Para las pruebas: cada línea tiene su marca de cambio.
    #[cfg(test)]
    pub fn check(&self) {
        assert_eq!(self.seqs.len(), self.rope.len_lines(), "una marca por línea");
        assert!(self.done <= self.edits.len());
        assert_eq!(self.longs, long_lines(&self.rope), "las líneas largas");
    }

    pub fn new(text: &str) -> Self {
        Self::from_rope(Rope::from_str(text))
    }

    /// Con un texto que ya está en su cuerda (los saltos, como «\n»).
    pub fn from_rope(rope: Rope) -> Self {
        let n = rope.len_lines();
        Self {
            longs: long_lines(&rope),
            rope,
            seqs: vec![0; n],
            edits: vec![],
            done: 0,
            groups: 0,
            open: 0,
            changes: 0,
            saved: 0,
            saved_state: 0,
            touched: usize::MAX,
            hold: false,
            edited: std::time::Instant::now(),
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }
    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.len_lines()))
    }
    /// Caracteres de la línea, sin su salto.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0; // una línea que ya no existe (el texto se acortó) está vacía
        }
        let l = self.rope.line(line);
        let n = l.len_chars();
        if n > 0 && l.char(n - 1) == '\n' {
            n - 1
        } else {
            n
        }
    }
    /// Los caracteres de la línea, si es una línea larga.
    pub fn long_len(&self, line: usize) -> Option<usize> {
        self.longs.binary_search_by_key(&line, |l| l.0).ok().map(|i| self.longs[i].1)
    }
    pub fn longs(&self) -> &[(usize, usize)] {
        &self.longs
    }
    /// Los caracteres de la línea, sin su salto y sin copiarla.
    pub fn line_chars(&self, line: usize) -> impl Iterator<Item = char> + '_ {
        let line = (line < self.len_lines()).then(|| self.rope.line(line));
        line.into_iter().flat_map(|l| l.chars()).take_while(|c| *c != '\n')
    }
    /// El principio de la línea: como mucho `max` caracteres.
    pub fn line_head(&self, line: usize, max: usize) -> String {
        self.line_chars(line).take(max).collect()
    }
    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }
    pub fn line_text(&self, line: usize) -> String {
        if line >= self.len_lines() {
            return String::new();
        }
        let mut s = self.rope.line(line).to_string();
        if s.ends_with('\n') {
            s.pop();
        }
        s
    }
    pub fn line_of(&self, pos: usize) -> usize {
        self.rope.char_to_line(pos.min(self.len_chars()))
    }
    pub fn line_col(&self, pos: usize) -> (usize, usize) {
        let line = self.line_of(pos);
        (line, pos.min(self.len_chars()) - self.line_start(line))
    }
    pub fn char_at(&self, pos: usize) -> Option<char> {
        (pos < self.len_chars()).then(|| self.rope.char(pos))
    }
    pub fn slice(&self, start: usize, end: usize) -> String {
        let end = end.min(self.len_chars());
        self.rope.slice(start.min(end)..end).to_string()
    }
    pub fn text(&self) -> String {
        self.rope.to_string()
    }
    /// Un número que cambia con cada cambio (también deshacer y rehacer).
    pub fn version(&self) -> u64 {
        self.changes
    }
    /// Este texto sustituye a `old` (vuelto a leer del disco): su número sigue
    /// donde iba aquel. Empezando otra vez de cero, lo que se guarda por
    /// número de versión creería que nada ha cambiado.
    pub fn follow(&mut self, old: &Buffer) {
        self.changes = old.changes + 1;
    }
    /// Cuánto hace del último cambio.
    pub fn idle_for(&self) -> std::time::Duration {
        self.edited.elapsed()
    }

    fn touch(&mut self, line: usize) {
        if line < self.touched {
            self.touched = line;
        }
    }

    fn raw_insert(&mut self, at: usize, text: &str, seq: u64) -> usize {
        let line = self.rope.char_to_line(at);
        let col = at - self.rope.line_to_char(line);
        let old_len = self.line_len(line);
        self.touch(line);
        let breaks = text.bytes().filter(|b| *b == b'\n').count();
        self.rope.insert(at, text);
        if breaks == 0 {
            self.seqs[line] = seq;
        } else {
            let first_end = text.find('\n').unwrap_or(0);
            let tail_empty = text.ends_with('\n');
            let old_seq = self.seqs[line];
            if first_end > 0 || col < old_len {
                self.seqs[line] = seq; // (Enter al final: como estaba)
            }
            let mut fresh = vec![seq; breaks];
            if col == 0 && tail_empty {
                fresh[breaks - 1] = old_seq; // líneas enteras puestas delante: es la que era
            }
            self.seqs.splice(line + 1..line + 1, fresh);
        }
        // Por dentro de lo insertado solo hay que mirar si trae alguna larga.
        let inner = breaks > 1 && text.split('\n').any(|l| l.len() > LONG_LINE);
        self.relong(line, 0, breaks, inner);
        at + text.chars().count()
    }

    fn raw_delete(&mut self, start: usize, end: usize, seq: u64) {
        let sl = self.rope.char_to_line(start);
        let el = self.rope.char_to_line(end);
        self.touch(sl);
        if sl == el {
            self.seqs[sl] = seq;
        } else {
            let scol = start - self.rope.line_to_char(sl);
            let tail = self.line_len(el) - (end - self.rope.line_to_char(el));
            if scol < self.line_len(sl) || tail > 0 {
                self.seqs[sl] = seq;
            }
            self.seqs.drain(sl + 1..=el);
        }
        self.rope.remove(start..end);
        self.relong(sl, el - sl, 0, false);
    }

    /// Pone al día las líneas largas: `line` y las `gone` siguientes son ahora
    /// `line` y las `new` siguientes. `inner`: mirar también las de en medio.
    fn relong(&mut self, line: usize, gone: usize, new: usize, inner: bool) {
        let a = self.longs.partition_point(|l| l.0 < line);
        let b = self.longs.partition_point(|l| l.0 <= line + gone);
        for l in &mut self.longs[b..] {
            l.0 = l.0 - gone + new;
        }
        let long = |l: usize| Some((l, self.line_len(l))).filter(|x| x.1 > LONG_LINE);
        let fresh: Vec<(usize, usize)> = if inner {
            (line..=line + new).filter_map(long).collect()
        } else {
            let last = (new > 0).then_some(line + new);
            std::iter::once(line).chain(last).filter_map(long).collect()
        };
        self.longs.splice(a..b, fresh);
    }

    fn record(&mut self, insert: bool, at: usize, len: usize, text: String, prev: Vec<u64>) {
        self.edits.truncate(self.done);
        if self.open == 0 {
            self.groups += 1;
            self.open = self.groups;
        }
        self.edits.push(Edit { insert, at, len, text, group: self.open, seq: self.changes + 1, prev });
        self.done = self.edits.len();
    }

    /// Inserta `text` en `at`; devuelve dónde acaba lo insertado.
    pub fn insert(&mut self, at: usize, text: &str) -> usize {
        let at = at.min(self.len_chars());
        if text.is_empty() {
            return at;
        }
        let owned;
        let text = if text.contains('\r') {
            owned = text.replace("\r\n", "\n").replace('\r', "\n");
            owned.as_str()
        } else {
            text
        };
        let prev = self.seqs[self.rope.char_to_line(at)];
        let end = self.raw_insert(at, text, self.changes + 1);
        self.record(true, at, end - at, text.to_string(), vec![prev]);
        self.changes += 1;
        self.edited = std::time::Instant::now();
        end
    }

    /// Borra de `start` a `end` (en cualquier orden).
    pub fn delete(&mut self, start: usize, end: usize) {
        let n = self.len_chars();
        let (start, end) = (start.min(end).min(n), start.max(end).min(n));
        if start == end {
            return;
        }
        let (sl, el) = (self.rope.char_to_line(start), self.rope.char_to_line(end));
        let prev = self.seqs[sl..=el].to_vec();
        let text = self.slice(start, end);
        self.record(false, start, end - start, text, prev);
        self.raw_delete(start, end, self.changes + 1);
        self.changes += 1;
        self.edited = std::time::Instant::now();
    }

    /// El próximo cambio empieza un paso propio para deshacer.
    pub fn break_group(&mut self) {
        if self.hold {
            return;
        }
        self.open = 0;
    }
    pub fn can_undo(&self) -> bool {
        self.done > 0
    }
    pub fn can_redo(&self) -> bool {
        self.done < self.edits.len()
    }
    /// El mismo número: el mismo texto. Es el del último cambio aplicado, no el
    /// de su paso de deshacer: a un paso abierto se le siguen añadiendo letras.
    pub fn state(&self) -> u64 {
        if self.done > 0 {
            self.edits[self.done - 1].seq
        } else {
            0
        }
    }
    pub fn dirty(&self) -> bool {
        self.state() != self.saved_state
    }
    /// Que cuente como cambiado (p. ej. al cambiar la codificación).
    pub fn mark_unsaved(&mut self) {
        self.saved_state = u64::MAX;
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.changes;
        self.saved_state = self.state();
    }

    /// Deshace el último paso; devuelve dónde estaba el cambio.
    pub fn undo(&mut self) -> Option<usize> {
        if self.done == 0 {
            return None;
        }
        let g = self.edits[self.done - 1].group;
        let fresh = self.changes + 1;
        let mut caret = 0;
        while self.done > 0 && self.edits[self.done - 1].group == g {
            let i = self.done - 1;
            let (insert, at, len, seq) = (self.edits[i].insert, self.edits[i].at, self.edits[i].len, self.edits[i].seq);
            let was_saved = self.saved != 0 && seq <= self.saved;
            if insert {
                self.raw_delete(at, at + len, 0);
                let line = self.rope.char_to_line(at);
                self.seqs[line] = if was_saved { fresh } else { self.edits[i].prev[0] };
                caret = at;
            } else {
                let text = std::mem::take(&mut self.edits[i].text);
                let end = self.raw_insert(at, &text, 0);
                self.edits[i].text = text;
                let line = self.rope.char_to_line(at);
                for (k, p) in self.edits[i].prev.iter().enumerate() {
                    if line + k < self.seqs.len() {
                        self.seqs[line + k] = if was_saved { fresh } else { *p };
                    }
                }
                caret = end;
            }
            self.done -= 1;
        }
        self.open = 0;
        self.changes += 1;
        self.edited = std::time::Instant::now();
        Some(caret)
    }

    /// Rehace el paso deshecho más reciente; devuelve dónde acaba el cambio.
    pub fn redo(&mut self) -> Option<usize> {
        if self.done == self.edits.len() {
            return None;
        }
        let g = self.edits[self.done].group;
        let fresh = self.changes + 1;
        let mut caret = 0;
        while self.done < self.edits.len() && self.edits[self.done].group == g {
            let i = self.done;
            let (insert, at, len) = (self.edits[i].insert, self.edits[i].at, self.edits[i].len);
            let was_saved = self.saved != 0 && self.edits[i].seq <= self.saved;
            let seq = if was_saved { fresh } else { self.edits[i].seq };
            if insert {
                let text = std::mem::take(&mut self.edits[i].text);
                caret = self.raw_insert(at, &text, seq);
                self.edits[i].text = text;
            } else {
                self.raw_delete(at, at + len, seq);
                caret = at;
            }
            self.done += 1;
        }
        self.open = 0;
        self.changes += 1;
        self.edited = std::time::Instant::now();
        Some(caret)
    }

    /// La marca de la línea: como vino, cambiada sin guardar o cambiada y guardada.
    pub fn mark(&self, line: usize) -> Mark {
        match self.seqs.get(line) {
            None | Some(0) => Mark::Same,
            Some(&s) if !self.dirty() || s <= self.saved => Mark::Saved,
            _ => Mark::Unsaved,
        }
    }
}

/// Busca las líneas largas de un texto, trozo a trozo.
fn long_lines(rope: &Rope) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut line, mut run) = (0, 0);
    let chars = ropey::str_utils::byte_to_char_idx;
    for chunk in rope.chunks() {
        let b = chunk.as_bytes();
        let Some(first) = b.iter().position(|c| *c == b'\n') else {
            run += chars(chunk, b.len());
            continue;
        };
        run += chars(&chunk[..first], first);
        if run > LONG_LINE {
            out.push((line, run));
        }
        // (dentro de un trozo de la cuerda, de 1 KB, no cabe una larga)
        let last = b.iter().rposition(|c| *c == b'\n').unwrap_or(first);
        line += b.iter().filter(|c| **c == b'\n').count();
        run = chars(&chunk[last + 1..], b.len() - last - 1);
    }
    if run > LONG_LINE {
        out.push((line, run));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineas_largas_al_dia() {
        let long = "ñ".repeat(LONG_LINE + 5);
        let mut b = Buffer::new(&format!("a\n{long}\nb\n{long}"));
        assert_eq!(b.longs(), [(1, LONG_LINE + 5), (3, LONG_LINE + 5)]);
        b.insert(0, "x\ny\n");
        b.check();
        assert_eq!(b.long_len(3), Some(LONG_LINE + 5));
        // Partirla por la mitad, y volver a juntarla deshaciendo.
        b.break_group();
        b.insert(b.line_start(3) + 6000, "\n");
        b.check();
        assert_eq!(b.longs().len(), 1);
        b.undo();
        b.check();
        assert_eq!(b.longs().len(), 2);
        // Pegar varias, con una larga en medio; borrar de una larga a otra.
        b.break_group();
        b.insert(1, &format!("1\n{long}{long}\n2"));
        b.check();
        assert_eq!(b.longs().len(), 3);
        b.break_group();
        b.delete(b.line_start(1) + 3, b.line_end(b.len_lines() - 1) - 3);
        b.check();
        assert_eq!(b.longs().len(), 0);
        b.undo();
        b.check();
        assert_eq!(b.longs().len(), 3);
        assert_eq!(b.line_head(1, 3), "ñññ");
    }

    #[test]
    fn insert_delete_undo_redo() {
        let mut b = Buffer::new("uno\ndos\ntres");
        assert_eq!(b.len_lines(), 3);
        let e = b.insert(3, " y medio");
        assert_eq!(b.line_text(0), "uno y medio");
        assert_eq!(e, 11);
        assert_eq!(b.mark(0), Mark::Unsaved);
        assert_eq!(b.mark(1), Mark::Same);
        b.break_group();
        b.delete(0, 4);
        assert_eq!(b.line_text(0), "y medio");
        b.undo();
        assert_eq!(b.line_text(0), "uno y medio");
        b.undo();
        assert_eq!(b.text(), "uno\ndos\ntres");
        assert_eq!(b.mark(0), Mark::Same);
        assert!(!b.dirty());
        b.redo();
        b.redo();
        assert_eq!(b.line_text(0), "y medio");
        assert!(!b.can_redo());
    }

    #[test]
    fn marks_follow_save() {
        let mut b = Buffer::new("a\nb\nc\n");
        b.insert(1, "x");
        assert_eq!(b.mark(0), Mark::Unsaved);
        b.mark_saved();
        assert_eq!(b.mark(0), Mark::Saved);
        b.break_group();
        b.insert(4, "y"); // línea 1
        assert_eq!(b.mark(1), Mark::Unsaved);
        assert_eq!(b.mark(0), Mark::Saved);
        // Deshacer lo no guardado: vuelve a como vino.
        b.undo();
        assert_eq!(b.mark(1), Mark::Same);
        assert!(!b.dirty());
        // Deshacer algo ya guardado: ya no es lo que hay en el fichero.
        b.undo();
        assert_eq!(b.text(), "a\nb\nc\n");
        assert_eq!(b.mark(0), Mark::Unsaved);
        b.redo();
        assert!(!b.dirty());
        assert_eq!(b.mark(0), Mark::Saved);
    }

    #[test]
    fn multiline_marks() {
        let mut b = Buffer::new("uno\ndos");
        // Enter al final de una línea solo marca la nueva.
        b.insert(3, "\n");
        assert_eq!(b.len_lines(), 3);
        assert_eq!(b.mark(0), Mark::Same);
        assert_eq!(b.mark(1), Mark::Unsaved);
        assert_eq!(b.mark(2), Mark::Same);
        b.break_group();
        b.insert(0, "cero\n");
        assert_eq!(b.text(), "cero\nuno\n\ndos");
        assert_eq!(b.mark(0), Mark::Unsaved);
        assert_eq!(b.mark(1), Mark::Same);
        b.break_group();
        b.delete(2, 11); // de "ce|ro" hasta "d|os"
        assert_eq!(b.text(), "ceos");
        assert_eq!(b.len_lines(), 1);
        b.undo();
        assert_eq!(b.text(), "cero\nuno\n\ndos");
        assert_eq!(b.mark(1), Mark::Same);
        assert_eq!(b.mark(3), Mark::Same);
    }
}
