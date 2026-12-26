//! El documento de una nota: párrafos con trozos de texto con estilo
//! (tipografía, tamaño, negrita, colores, enlaces...), tablas, imágenes y
//! líneas. Una posición es (bloque, celda si es una tabla, carácter).

use egui::Color32;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub b: bool,
    pub i: bool,
    pub u: bool,
    pub s: bool,
    /// Vacío: la de la nota.
    pub font: String,
    /// 0: el del tipo de párrafo.
    pub size: f32,
    pub color: Option<Color32>,
    /// El resaltado (el «marcador»).
    pub mark: Option<Color32>,
    pub link: String,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub st: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    P,
    H1,
    H2,
    H3,
    Bullet,
    Number,
    Todo(bool),
    Quote,
    Code,
}

impl Kind {
    pub fn is_list(self) -> bool {
        matches!(self, Kind::Bullet | Kind::Number | Kind::Todo(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub kind: Kind,
    pub indent: u8,
    pub align: Align,
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub rows: Vec<Vec<Para>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub src: String,
    /// El ancho en puntos (0: el suyo, sin pasar del de la página).
    pub w: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(Para),
    Table(Table),
    Image(Image),
    Rule,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub created: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub b: usize,
    /// En una tabla: (fila, columna).
    pub cell: Option<(usize, usize)>,
    /// El carácter; en una imagen o una línea, 0 (antes) o 1 (después).
    pub c: usize,
}

impl Pos {
    pub fn new(b: usize, c: usize) -> Self {
        Pos { b, cell: None, c }
    }
}

fn byte_of(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map(|(i, _)| i).unwrap_or(s.len())
}

impl Para {
    pub fn new(kind: Kind) -> Self {
        Para { kind, indent: 0, align: Align::Left, runs: vec![] }
    }

    pub fn with_text(kind: Kind, text: &str, st: Style) -> Self {
        let mut p = Para::new(kind);
        if !text.is_empty() {
            p.runs.push(Run { text: text.to_string(), st });
        }
        p
    }

    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.chars().count()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.text.is_empty())
    }

    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// Junta los trozos seguidos con el mismo estilo y quita los vacíos
    /// (salvo uno, que guarda el estilo de un párrafo vacío).
    pub fn normalize(&mut self) {
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len());
        let keep = self.runs.first().map(|r| r.st.clone());
        for r in self.runs.drain(..) {
            if r.text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(l) if l.st == r.st => l.text.push_str(&r.text),
                _ => out.push(r),
            }
        }
        if out.is_empty() {
            if let Some(st) = keep.filter(|s| *s != Style::default()) {
                out.push(Run { text: String::new(), st });
            }
        }
        self.runs = out;
    }

    /// Parte los trozos para que haya un corte justo en `c`; devuelve el índice del trozo que empieza ahí.
    fn cut(&mut self, c: usize) -> usize {
        let mut at = 0;
        for i in 0..self.runs.len() {
            let n = self.runs[i].text.chars().count();
            if c == at {
                return i;
            }
            if c < at + n {
                let b = byte_of(&self.runs[i].text, c - at);
                let tail = self.runs[i].text.split_off(b);
                let st = self.runs[i].st.clone();
                self.runs.insert(i + 1, Run { text: tail, st });
                return i + 1;
            }
            at += n;
        }
        self.runs.len()
    }

    /// El estilo para escribir en `c`: el del carácter de antes (o el de después, al principio).
    pub fn style_at(&self, c: usize) -> Style {
        let mut at = 0;
        let mut last = None;
        for r in &self.runs {
            let n = r.text.chars().count();
            if c > at && c <= at + n {
                return r.st.clone();
            }
            if c == 0 && at == 0 {
                last = Some(r.st.clone());
                break;
            }
            at += n;
            last = Some(r.st.clone());
        }
        let mut st = last.unwrap_or_default();
        // Un enlace no se alarga al escribir detrás.
        if c >= self.len() {
            st.link.clear();
        }
        st
    }

    pub fn insert(&mut self, c: usize, text: &str, st: &Style) {
        let i = self.cut(c);
        self.runs.insert(i, Run { text: text.to_string(), st: st.clone() });
        self.normalize();
    }

    pub fn insert_runs(&mut self, c: usize, runs: Vec<Run>) {
        let i = self.cut(c);
        for (k, r) in runs.into_iter().enumerate() {
            self.runs.insert(i + k, r);
        }
        self.normalize();
    }

    pub fn slice(&self, a: usize, b: usize) -> Vec<Run> {
        let mut p = self.clone();
        let i = p.cut(a);
        let j = p.cut(b.max(a));
        p.runs[i..j].to_vec()
    }

    pub fn delete(&mut self, a: usize, b: usize) {
        if b <= a {
            return;
        }
        let keep = self.style_at(a.max(1).min(self.len()));
        let i = self.cut(a);
        let j = self.cut(b);
        self.runs.drain(i..j);
        if self.runs.is_empty() {
            self.runs.push(Run { text: String::new(), st: keep });
        }
        self.normalize();
    }

    pub fn restyle(&mut self, a: usize, b: usize, f: &dyn Fn(&mut Style)) {
        if b <= a {
            return;
        }
        let i = self.cut(a);
        let j = self.cut(b);
        for r in &mut self.runs[i..j] {
            f(&mut r.st);
        }
        self.normalize();
    }

    /// Todo el texto de a..b tiene esta propiedad.
    pub fn all(&self, a: usize, b: usize, f: &dyn Fn(&Style) -> bool) -> bool {
        if b <= a {
            return f(&self.style_at(a));
        }
        self.slice(a, b).iter().filter(|r| !r.text.is_empty()).all(|r| f(&r.st))
    }

    /// Lo que va de `c` al final pasa a un párrafo nuevo.
    pub fn split_off(&mut self, c: usize) -> Para {
        let st = self.style_at(c);
        let i = self.cut(c);
        let tail: Vec<Run> = self.runs.drain(i..).collect();
        let kind = match self.kind {
            Kind::Title | Kind::H1 | Kind::H2 | Kind::H3 => Kind::P,
            Kind::Todo(_) => Kind::Todo(false),
            k => k,
        };
        let mut p = Para { kind, indent: self.indent, align: self.align, runs: tail };
        if p.runs.is_empty() {
            let mut st = st;
            st.link.clear();
            p.runs.push(Run { text: String::new(), st });
        }
        if self.runs.is_empty() {
            self.runs.push(Run { text: String::new(), st: p.runs[0].st.clone() });
        }
        self.normalize();
        p.normalize();
        p
    }

    pub fn append(&mut self, other: Para) {
        self.runs.extend(other.runs);
        self.normalize();
    }

    /// Dónde empieza y acaba la palabra de `c`.
    pub fn word_at(&self, c: usize) -> (usize, usize) {
        let ch: Vec<char> = self.text().chars().collect();
        let w = |x: char| x.is_alphanumeric() || x == '_';
        let c = c.min(ch.len());
        let mut a = c;
        let mut b = c;
        if c < ch.len() && w(ch[c]) || c > 0 && w(ch[c - 1]) {
            while a > 0 && w(ch[a - 1]) {
                a -= 1;
            }
            while b < ch.len() && w(ch[b]) {
                b += 1;
            }
        } else if c < ch.len() {
            b = c + 1;
        }
        (a, b)
    }

    /// El salto de Ctrl+← y Ctrl+→.
    pub fn word_jump(&self, c: usize, right: bool) -> usize {
        let ch: Vec<char> = self.text().chars().collect();
        let w = |x: char| x.is_alphanumeric() || x == '_';
        let mut c = c.min(ch.len());
        if right {
            while c < ch.len() && !w(ch[c]) {
                c += 1;
            }
            while c < ch.len() && w(ch[c]) {
                c += 1;
            }
        } else {
            while c > 0 && !w(ch[c - 1]) {
                c -= 1;
            }
            while c > 0 && w(ch[c - 1]) {
                c -= 1;
            }
        }
        c
    }

    pub fn link_at(&self, c: usize) -> Option<String> {
        let mut at = 0;
        for r in &self.runs {
            let n = r.text.chars().count();
            if c >= at && c < at + n && !r.st.link.is_empty() {
                return Some(r.st.link.clone());
            }
            at += n;
        }
        None
    }

    /// El tramo del enlace que pasa por `c`.
    pub fn link_span(&self, c: usize) -> Option<(usize, usize)> {
        let mut at = 0;
        for r in &self.runs {
            let n = r.text.chars().count();
            if c >= at && c <= at + n && !r.st.link.is_empty() {
                return Some((at, at + n));
            }
            at += n;
        }
        None
    }
}

impl Block {
    pub fn len(&self) -> usize {
        match self {
            Block::Text(p) => p.len(),
            _ => 1,
        }
    }

    pub fn plain(&self) -> String {
        match self {
            Block::Text(p) => p.text(),
            Block::Table(t) => t.rows.iter().map(|r| r.iter().map(Para::text).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n"),
            Block::Image(i) => format!("[{}]", i.src),
            Block::Rule => "———".into(),
        }
    }
}

impl Table {
    pub fn new(rows: usize, cols: usize) -> Self {
        Table { rows: (0..rows.max(1)).map(|_| (0..cols.max(1)).map(|_| Para::new(Kind::P)).collect()).collect() }
    }

    pub fn cols(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(1)
    }

    pub fn fix(&mut self) {
        let n = self.cols();
        for r in &mut self.rows {
            while r.len() < n {
                r.push(Para::new(Kind::P));
            }
        }
    }
}

impl Page {
    pub fn new(title: &str, created: &str) -> Self {
        Page { created: created.to_string(), blocks: vec![Block::Text(Para::with_text(Kind::Title, title, Style::default())), Block::Text(Para::new(Kind::P))] }
    }

    pub fn title(&self) -> String {
        match self.blocks.first() {
            Some(Block::Text(p)) if p.kind == Kind::Title => p.text().trim().to_string(),
            _ => String::new(),
        }
    }

    /// El texto, para buscar y para el resumen de la lista.
    pub fn plain(&self) -> String {
        self.blocks.iter().skip(1).map(Block::plain).collect::<Vec<_>>().join("\n")
    }

    /// Que siempre haya un título primero y un párrafo para escribir al final.
    pub fn fix(&mut self) {
        match self.blocks.first_mut() {
            Some(Block::Text(p)) => {
                p.kind = Kind::Title;
                p.indent = 0;
            }
            _ => self.blocks.insert(0, Block::Text(Para::new(Kind::Title))),
        }
        for b in self.blocks.iter_mut().skip(1) {
            match b {
                Block::Text(p) if p.kind == Kind::Title => p.kind = Kind::H1,
                Block::Table(t) => t.fix(),
                _ => {}
            }
        }
        if !matches!(self.blocks.last(), Some(Block::Text(_))) || self.blocks.len() < 2 {
            self.blocks.push(Block::Text(Para::new(Kind::P)));
        }
    }

    pub fn para(&self, p: Pos) -> Option<&Para> {
        match (self.blocks.get(p.b)?, p.cell) {
            (Block::Text(x), None) => Some(x),
            (Block::Table(t), Some((r, c))) => t.rows.get(r)?.get(c),
            _ => None,
        }
    }

    pub fn para_mut(&mut self, p: Pos) -> Option<&mut Para> {
        match (self.blocks.get_mut(p.b)?, p.cell) {
            (Block::Text(x), None) => Some(x),
            (Block::Table(t), Some((r, c))) => t.rows.get_mut(r)?.get_mut(c),
            _ => None,
        }
    }

    /// El largo de lo que hay en `p` (un párrafo, una celda, o 1 si es una imagen).
    pub fn len_at(&self, p: Pos) -> usize {
        match self.para(p) {
            Some(x) => x.len(),
            None => 1,
        }
    }

    pub fn clamp(&self, mut p: Pos) -> Pos {
        p.b = p.b.min(self.blocks.len().saturating_sub(1));
        match &self.blocks[p.b] {
            Block::Table(t) => {
                let (r, c) = p.cell.unwrap_or((0, 0));
                let r = r.min(t.rows.len() - 1);
                let c = c.min(t.rows[r].len() - 1);
                p.cell = Some((r, c));
            }
            _ => p.cell = None,
        }
        p.c = p.c.min(self.len_at(p));
        p
    }

    /// Borra de `a` a `b` (a <= b). Devuelve dónde queda el cursor.
    pub fn delete(&mut self, a: Pos, b: Pos) -> Pos {
        if a == b {
            return a;
        }
        if a.b == b.b {
            if a.cell.is_some() && a.cell == b.cell || matches!(self.blocks[a.b], Block::Text(_)) {
                if let Some(p) = self.para_mut(a) {
                    p.delete(a.c, b.c);
                }
                return a;
            }
            // Una imagen, una línea o una tabla entera.
            if a.c == 0 && b.c >= 1 || a.cell.is_some() {
                self.blocks[a.b] = Block::Text(Para::new(Kind::P));
                self.fix();
                return Pos::new(a.b, 0);
            }
            return a;
        }
        // Por varios bloques: se queda el principio del primero y el final del último.
        let tail = match &mut self.blocks[b.b] {
            Block::Text(p) if b.cell.is_none() => Some(p.split_off(b.c)),
            _ if b.c == 0 && b.cell.is_none() => None,
            _ => None,
        };
        let keep_last = !matches!(self.blocks[b.b], Block::Text(_)) && b.c == 0 && b.cell.is_none();
        let first_text = matches!(self.blocks[a.b], Block::Text(_)) && a.cell.is_none();
        let from = if first_text {
            a.b + 1
        } else if a.c == 0 || a.cell.is_some() {
            a.b
        } else {
            a.b + 1
        };
        let to = if keep_last { b.b } else { b.b + 1 };
        if first_text {
            if let Block::Text(p) = &mut self.blocks[a.b] {
                let n = p.len();
                p.delete(a.c, n);
            }
        }
        if from < to {
            self.blocks.drain(from..to);
        }
        let at = if first_text { Pos::new(a.b, a.c) } else { Pos::new(from, 0) };
        if let Some(t) = tail {
            if first_text {
                if let Block::Text(p) = &mut self.blocks[a.b] {
                    p.append(t);
                }
            } else {
                self.blocks.insert(from, Block::Text(t));
            }
        }
        self.fix();
        self.clamp(at)
    }

    /// Lo que hay de `a` a `b`, como bloques (para copiar).
    pub fn fragment(&self, a: Pos, b: Pos) -> Vec<Block> {
        if a.b == b.b {
            if let Some(p) = self.para(a) {
                if a.cell == b.cell {
                    let mut q = p.clone();
                    q.runs = p.slice(a.c, b.c);
                    if q.kind == Kind::Title {
                        q.kind = Kind::P;
                    }
                    return vec![Block::Text(q)];
                }
            }
            return vec![self.blocks[a.b].clone()];
        }
        let mut out = Vec::new();
        for (i, block) in self.blocks.iter().enumerate().take(b.b + 1).skip(a.b) {
            match block {
                Block::Text(p) => {
                    let s = if i == a.b { a.c } else { 0 };
                    let e = if i == b.b { b.c } else { p.len() };
                    let mut q = p.clone();
                    q.runs = p.slice(s, e);
                    if q.kind == Kind::Title {
                        q.kind = Kind::H1;
                    }
                    out.push(Block::Text(q));
                }
                other => {
                    if !(i == a.b && a.c >= 1 && a.cell.is_none()) && !(i == b.b && b.c == 0 && b.cell.is_none()) {
                        out.push(other.clone());
                    }
                }
            }
        }
        out
    }

    /// Pega unos bloques en `at`. Devuelve dónde queda el cursor.
    pub fn insert_blocks(&mut self, at: Pos, mut frag: Vec<Block>) -> Pos {
        if frag.is_empty() {
            return at;
        }
        // Un solo trozo de texto, o dentro de una celda: va en línea.
        let inline = frag.len() == 1 && matches!(frag[0], Block::Text(_)) || at.cell.is_some();
        if inline {
            let runs: Vec<Run> = frag
                .iter()
                .filter_map(|b| match b {
                    Block::Text(p) => Some(p.runs.clone()),
                    Block::Table(_) | Block::Image(_) | Block::Rule => {
                        let t = b.plain();
                        (!t.is_empty()).then(|| vec![Run { text: t, st: Style::default() }])
                    }
                })
                .enumerate()
                .flat_map(|(k, mut r)| {
                    if k > 0 {
                        r.insert(0, Run { text: " ".into(), st: Style::default() });
                    }
                    r
                })
                .collect();
            let n: usize = runs.iter().map(|r| r.text.chars().count()).sum();
            if let Some(p) = self.para_mut(at) {
                // Un párrafo vacío toma el tipo del que se pega.
                if p.is_empty() && at.cell.is_none() && p.kind == Kind::P {
                    if let Block::Text(src) = &frag[0] {
                        p.kind = src.kind;
                        p.indent = src.indent;
                        p.align = src.align;
                    }
                }
                p.insert_runs(at.c, runs);
                return Pos { c: at.c + n, ..at };
            }
            // Sobre una imagen o una línea: va detrás, en un párrafo nuevo.
            self.blocks.insert(at.b + 1, Block::Text(Para::new(Kind::P)));
            return self.insert_blocks(Pos::new(at.b + 1, 0), frag);
        }
        // Varios bloques: se parte el párrafo y se meten entre medias.
        let (head_b, tail) = match &mut self.blocks[at.b] {
            Block::Text(p) => {
                let t = p.split_off(at.c);
                (at.b, Some(t))
            }
            _ if at.c == 0 => {
                self.blocks.insert(at.b, Block::Text(Para::new(Kind::P)));
                (at.b, None)
            }
            _ => {
                self.blocks.insert(at.b + 1, Block::Text(Para::new(Kind::P)));
                (at.b + 1, None)
            }
        };
        // El primero, si es texto, se junta con el principio.
        if let (Block::Text(_), Block::Text(head)) = (&frag[0], &self.blocks[head_b]) {
            let head_empty = head.is_empty();
            if let Block::Text(first) = frag.remove(0) {
                if let Block::Text(head) = &mut self.blocks[head_b] {
                    if head_empty && head.kind != Kind::Title {
                        head.kind = first.kind;
                        head.indent = first.indent;
                        head.align = first.align;
                    }
                    head.append(first);
                }
            }
        }
        let mut i = head_b + 1;
        let mut cur = Pos::new(head_b, self.len_at(Pos::new(head_b, 0)));
        for b in frag {
            self.blocks.insert(i, b);
            cur = Pos::new(i, self.blocks[i].len());
            i += 1;
        }
        if let Some(t) = tail {
            // El último, si es texto, se junta con el final.
            match self.blocks.get_mut(i - 1) {
                Some(Block::Text(p)) if i - 1 != head_b => {
                    let n = p.len();
                    p.append(t);
                    cur = Pos::new(i - 1, n);
                }
                _ => {
                    self.blocks.insert(i, Block::Text(t));
                    if !matches!(self.blocks[i - 1], Block::Text(_)) {
                        cur = Pos::new(i, 0);
                    }
                }
            }
        }
        self.fix();
        self.clamp(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> Style {
        Style { b: true, ..Default::default() }
    }

    #[test]
    fn para_ops() {
        let mut p = Para::with_text(Kind::P, "hola mundo", Style::default());
        p.restyle(0, 4, &|s| s.b = true);
        assert_eq!(p.runs.len(), 2);
        assert!(p.all(0, 4, &|s| s.b) && !p.all(0, 6, &|s| s.b));
        p.insert(4, "!", &bold());
        assert_eq!(p.text(), "hola! mundo");
        assert_eq!(p.runs[0].text, "hola!");
        let q = p.split_off(5);
        assert_eq!((p.text().as_str(), q.text().as_str()), ("hola!", " mundo"));
        p.append(q);
        p.delete(0, 6);
        assert_eq!(p.text(), "mundo");
        assert_eq!(p.word_at(2), (0, 5));
    }

    #[test]
    fn page_ops() {
        let mut pg = Page::new("Título", "");
        pg.blocks[1] = Block::Text(Para::with_text(Kind::P, "uno", Style::default()));
        pg.blocks.push(Block::Text(Para::with_text(Kind::P, "dos", Style::default())));
        pg.fix();
        let frag = pg.fragment(Pos::new(1, 1), Pos::new(2, 2));
        assert_eq!(frag.len(), 2);
        let at = pg.delete(Pos::new(1, 1), Pos::new(2, 2));
        assert_eq!(at, Pos::new(1, 1));
        assert_eq!(pg.para(Pos::new(1, 0)).unwrap().text(), "us");
        let at = pg.insert_blocks(at, frag);
        assert_eq!(pg.para(Pos::new(1, 0)).unwrap().text(), "uno");
        assert_eq!(pg.para(Pos::new(2, 0)).unwrap().text(), "dos");
        assert_eq!(at, Pos::new(2, 2));
        let at = pg.insert_blocks(Pos::new(2, 1), vec![Block::Table(Table::new(2, 2)), Block::Text(Para::with_text(Kind::P, "x", Style::default()))]);
        assert!(matches!(pg.blocks[3], Block::Table(_)));
        assert_eq!(pg.para(Pos::new(4, 0)).unwrap().text(), "xos");
        assert_eq!(at, Pos::new(4, 1));
    }
}
