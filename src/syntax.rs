//! Coloreado de sintaxis con las gramáticas de Sublime Text (syntect, más las
//! de bat con two-face: unos 200 lenguajes). Cada trozo sale con una clase
//! (palabra clave, tipo, cadena...) como en core/syntax.c de SkyTermX; el
//! color de cada clase lo pone el tema al dibujar.
//!
//! Las líneas se analizan en orden, guardando el estado en el que empieza
//! cada una; un cambio invalida de su línea en adelante, y se vuelve a
//! analizar poco a poco (con un tope de tiempo por fotograma).

use crate::buffer::Buffer;
use crate::theme::Theme;
use egui::Color32;
use std::str::FromStr;
use std::time::{Duration, Instant};
use syntect::highlighting::{
    Color, FontStyle, HighlightState, Highlighter, RangedHighlightIterator, ScopeSelectors, StyleModifier,
    Theme as SynTheme, ThemeItem, ThemeSettings,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Class {
    Text = 0,
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Preproc,
    Function,
    Variable,
    Constant,
    Tag,
    Attr,
    Heading,
    Added,
    Removed,
    Operator,
}

const CLASSES: [Class; 16] = [
    Class::Text,
    Class::Keyword,
    Class::Type,
    Class::String,
    Class::Number,
    Class::Comment,
    Class::Preproc,
    Class::Function,
    Class::Variable,
    Class::Constant,
    Class::Tag,
    Class::Attr,
    Class::Heading,
    Class::Added,
    Class::Removed,
    Class::Operator,
];

impl Class {
    /// Los colores de Xedit: los de la terminal del tema.
    pub fn color(self, t: &Theme) -> Color32 {
        match self {
            Class::Text | Class::Operator => t.fg,
            Class::Keyword => t.ansi[5],
            Class::Type => t.ansi[6],
            Class::String => t.ansi[2],
            Class::Number | Class::Constant => t.ansi[3],
            Class::Comment => t.muted,
            Class::Preproc | Class::Tag => t.ansi[4],
            Class::Function => t.blue,
            Class::Variable => t.warn,
            Class::Attr => t.ansi[6],
            Class::Heading => t.accent,
            Class::Added => t.green,
            Class::Removed => t.red,
        }
    }
    pub fn bold(self) -> bool {
        matches!(self, Class::Keyword | Class::Heading)
    }
    pub fn italic(self) -> bool {
        matches!(self, Class::Comment)
    }
}

/// Qué ámbitos (scopes) de las gramáticas son de cada clase.
const RULES: &[(&str, Class)] = &[
    ("comment", Class::Comment),
    ("string", Class::String),
    ("constant.numeric", Class::Number),
    ("constant.language, constant.character, constant.other, variable.language", Class::Constant),
    ("keyword, storage", Class::Keyword),
    ("keyword.operator, punctuation", Class::Operator),
    ("keyword.operator.word, keyword.operator.logical.python", Class::Keyword),
    (
        "support.type, support.class, entity.other.inherited-class, storage.type.primitive, meta.generic storage.type",
        Class::Type,
    ),
    ("support.function, variable.function, support.macro", Class::Function),
    ("variable.other.readwrite, variable.other.member, variable.parameter, punctuation.definition.variable", Class::Variable),
    ("entity.name.tag, meta.tag punctuation.definition.tag", Class::Tag),
    ("entity.other.attribute-name, meta.mapping.key string, meta.object-literal.key, support.type.property-name", Class::Attr),
    ("meta.preprocessor, keyword.control.import, keyword.control.directive, meta.annotation, variable.annotation, entity.name.label", Class::Preproc),
    
    ("markup.inserted", Class::Added),
    ("markup.deleted", Class::Removed),
    ("markup.raw, markup.quote", Class::String),
    ("markup.bold, markup.italic", Class::Constant),
    ("markup.underline.link", Class::Function),
];

/// Lo que el fichero define (para navegar por él): los ámbitos, su clase y
/// qué es (1 función, 2 tipo, 3 módulo, 4 título, 5 constante o macro).
const DEFS: &[(&str, Class, u8)] = &[
    ("entity.name.function", Class::Function, 1),
    (
        "entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, entity.name.interface, \
         entity.name.type, entity.name.impl, entity.name.union",
        Class::Type,
        2,
    ),
    ("entity.name.namespace, entity.name.module", Class::Type, 3),
    ("markup.heading, entity.name.section", Class::Heading, 4),
    ("entity.name.constant, entity.name.macro", Class::Function, 5),
];

#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub start: u32, // bytes de la línea (sin su salto)
    pub end: u32,
    pub cls: Class,
    pub def: u8, // 0, o qué define (DEFS)
}

/// Algo que el fichero define, para el panel de navegación.
#[derive(Clone, Debug)]
pub struct Symbol {
    pub line: usize,
    pub name: String,
    pub kind: u8,
    pub depth: usize,
}

pub struct Syntaxes {
    pub set: SyntaxSet,
    theme: SynTheme,
    /// Los nombres, ordenados, con su índice en `set`.
    pub names: Vec<(String, usize)>,
    pub plain: usize,
}

impl Syntaxes {
    pub fn new() -> Self {
        let set = two_face::syntax::extra_newlines();
        let scopes = RULES
            .iter()
            .map(|(sel, cls)| (*sel, *cls, 0u8))
            .chain(DEFS.iter().copied())
            .map(|(sel, cls, def)| ThemeItem {
                scope: ScopeSelectors::from_str(sel).unwrap_or_default(),
                style: StyleModifier {
                    foreground: Some(Color { r: cls as u8, g: def, b: 0, a: 255 }),
                    background: None,
                    font_style: Some(FontStyle::empty()),
                },
            })
            .collect();
        let theme = SynTheme {
            name: None,
            author: None,
            settings: ThemeSettings { foreground: Some(Color { r: 0, g: 0, b: 0, a: 255 }), ..Default::default() },
            scopes,
        };
        let plain = set.syntaxes().iter().position(|s| s.name == "Plain Text").unwrap_or(0);
        let mut names: Vec<(String, usize)> =
            set.syntaxes().iter().enumerate().filter(|(_, s)| !s.hidden).map(|(i, s)| (s.name.clone(), i)).collect();
        names.sort_by_key(|(n, _)| n.to_lowercase());
        Self { set, theme, names, plain }
    }

    pub fn name(&self, idx: usize) -> &str {
        if idx == self.plain {
            "Texto plano"
        } else {
            &self.set.syntaxes()[idx].name
        }
    }

    /// Por el nombre del fichero, su extensión o su primera línea (#!, <?xml).
    pub fn detect(&self, file_name: &str, first_line: &str) -> usize {
        let ext = file_name.rsplit('.').next().unwrap_or("");
        let found = self
            .set
            .find_syntax_by_extension(file_name)
            .or_else(|| self.set.find_syntax_by_extension(ext))
            .or_else(|| self.set.find_syntax_by_extension(&ext.to_lowercase()))
            .or_else(|| self.set.find_syntax_by_first_line(first_line));
        match found {
            Some(s) => self.set.syntaxes().iter().position(|x| x.name == s.name).unwrap_or(self.plain),
            None => self.plain,
        }
    }
}

const LINE_MAX: usize = 3000; // una línea más larga no se colorea

pub struct DocSyntax {
    pub syntax: usize,
    states: Vec<(ParseState, HighlightState)>, // states[i]: cómo empieza la línea i
    spans: Vec<Vec<Span>>,
    depths: Vec<u32>, // depths[i]: cuántos paréntesis abiertos hay al empezar la línea i
}

/// Los paréntesis de una línea que cuentan (fuera de cadenas y comentarios):
/// (byte, profundidad), y la profundidad al acabar.
pub fn brackets(text: &str, spans: &[Span], mut depth: u32) -> (Vec<(usize, u32)>, u32) {
    let mut out = Vec::new();
    let quiet = |b: usize| spans.iter().any(|s| (s.start as usize) <= b && b < s.end as usize && matches!(s.cls, Class::String | Class::Comment));
    for (b, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' if !quiet(b) => {
                out.push((b, depth));
                depth += 1;
            }
            ')' | ']' | '}' if !quiet(b) => {
                depth = depth.saturating_sub(1);
                out.push((b, depth));
            }
            _ => {}
        }
    }
    (out, depth)
}

impl DocSyntax {
    pub fn new(syntax: usize) -> Self {
        Self { syntax, states: vec![], spans: vec![], depths: vec![] }
    }

    pub fn set_syntax(&mut self, syntax: usize) {
        self.syntax = syntax;
        // Todo de nuevo: el estado de la primera línea era de la gramática anterior.
        self.states.clear();
        self.spans.clear();
        self.depths.clear();
    }

    pub fn invalidate(&mut self, line: usize) {
        if line < self.spans.len() {
            self.spans.truncate(line);
            self.states.truncate(line + 1);
            self.depths.truncate(line + 1);
        }
    }

    /// Los paréntesis abiertos al empezar la línea (si ya se ha coloreado hasta ahí).
    pub fn depth(&self, line: usize) -> Option<u32> {
        if line < self.spans.len() {
            self.depths.get(line).copied()
        } else {
            None
        }
    }

    pub fn spans(&self, line: usize) -> Option<&[Span]> {
        self.spans.get(line).map(|v| v.as_slice())
    }

    /// Cuántas líneas están analizadas.
    pub fn parsed(&self) -> usize {
        self.spans.len()
    }

    /// Lo que definen las líneas ya analizadas: funciones, tipos, títulos...
    /// `indent`: cuántas columnas es una sangría, para saber qué va dentro de qué.
    pub fn symbols(&self, buf: &Buffer, indent: usize) -> Vec<Symbol> {
        let mut out: Vec<Symbol> = Vec::new();
        for (line, spans) in self.spans.iter().enumerate() {
            let Some(sp) = spans.iter().find(|s| s.def != 0) else { continue };
            if line >= buf.len_lines() {
                break;
            }
            let text = buf.line_text(line);
            // Lo seguido de la misma clase (el título entero, un nombre con ::).
            let mut end = sp.end;
            for s in spans.iter().filter(|s| s.start >= sp.end) {
                if s.def == sp.def && s.start == end {
                    end = s.end;
                }
            }
            let Some(raw) = text.get(sp.start as usize..(end as usize).min(text.len())) else { continue };
            let (name, depth) = if sp.def == 4 {
                let hashes = text.trim_start().chars().take_while(|c| *c == '#').count();
                (raw.trim_matches(|c: char| c == '#' || c.is_whitespace()).to_string(), hashes.saturating_sub(1))
            } else {
                let cols: usize = text.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { indent } else { 1 }).sum();
                (raw.trim().to_string(), cols / indent.max(1))
            };
            if name.is_empty() || name.chars().all(|c| !c.is_alphanumeric()) {
                continue;
            }
            out.push(Symbol { line, name, kind: sp.def, depth: depth.min(8) });
        }
        out
    }

    /// Analiza hasta la línea `upto` (incluida) o hasta agotar `budget`.
    /// Devuelve true si llegó.
    pub fn ensure(&mut self, syn: &Syntaxes, buf: &Buffer, upto: usize, budget: Duration) -> bool {
        let upto = upto.min(buf.len_lines().saturating_sub(1));
        if self.spans.len() > upto {
            return true;
        }
        if self.syntax == syn.plain {
            return true; // nada que colorear: spans() da None y se dibuja liso
        }
        let hl = Highlighter::new(&syn.theme);
        if self.states.is_empty() {
            let syntax = &syn.set.syntaxes()[self.syntax];
            self.states.push((ParseState::new(syntax), HighlightState::new(&hl, ScopeStack::new())));
            self.depths = vec![0];
        }
        let start = Instant::now();
        let mut n = 0;
        while self.spans.len() <= upto {
            let i = self.spans.len();
            let (mut ps, mut hs) = self.states[i].clone();
            let mut line = buf.rope().line(i).to_string();
            let mut out = Vec::new();
            if line.len() <= LINE_MAX {
                if !line.ends_with('\n') {
                    line.push('\n');
                }
                if let Ok(ops) = ps.parse_line(&line, &syn.set) {
                    let text_len = (line.len() - 1) as u32;
                    for (style, _, range) in RangedHighlightIterator::new(&mut hs, &ops, &line, &hl) {
                        let cls = CLASSES[(style.foreground.r as usize).min(CLASSES.len() - 1)];
                        let (s, e) = (range.start as u32, (range.end as u32).min(text_len));
                        if s >= e {
                            continue;
                        }
                        let def = style.foreground.g;
                        match out.last_mut() {
                            Some(Span { end, cls: c, def: d, .. }) if *c == cls && *d == def && *end == s => *end = e,
                            _ => out.push(Span { start: s, end: e, cls, def }),
                        }
                    }
                }
            }
            let d0 = self.depths.get(i).copied().unwrap_or(0);
            let d1 = if line.len() <= LINE_MAX { brackets(line.trim_end_matches('\n'), &out, d0).1 } else { d0 };
            self.depths.truncate(i + 1);
            self.depths.push(d1);
            self.spans.push(out);
            self.states.push((ps, hs));
            n += 1;
            if n % 16 == 0 && start.elapsed() > budget {
                break;
            }
        }
        self.spans.len() > upto
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn bench_last_line() {
        let syn = Syntaxes::new();
        let text = std::fs::read_to_string(std::env::var("CID_BENCH").unwrap()).unwrap();
        let mut buf = Buffer::new(&text);
        let mut ds = DocSyntax::new(syn.detect("a.c", ""));
        let t = Instant::now();
        assert!(ds.ensure(&syn, &buf, buf.len_lines() - 1, Duration::from_secs(60)));
        eprintln!("todo: {:?}", t.elapsed());
        for k in 0..5 {
            let end = buf.len_chars();
            buf.insert(end, "int v = a + b;");
            let last = buf.len_lines() - 1;
            ds.invalidate(last);
            let t = Instant::now();
            ds.ensure(&syn, &buf, last, Duration::from_secs(60));
            eprintln!("línea {last} ({k}): {:?}", t.elapsed());
        }
    }

    #[test]
    fn bracket_depths() {
        let syn = Syntaxes::new();
        let buf = Buffer::new("int f(int a) {\n    g(\"(\", [1]);\n}\n");
        let mut ds = DocSyntax::new(syn.detect("a.c", ""));
        assert!(ds.ensure(&syn, &buf, buf.len_lines() - 1, Duration::from_secs(5)));
        assert_eq!((ds.depth(0), ds.depth(1), ds.depth(2)), (Some(0), Some(1), Some(1)));
        let (marks, end) = brackets(&buf.line_text(1), ds.spans(1).unwrap(), 1);
        // g( [ ] ): el «(» de la cadena no cuenta.
        assert_eq!(marks.iter().map(|m| m.1).collect::<Vec<_>>(), vec![1, 2, 2, 1]);
        assert_eq!(end, 1);
    }

    #[test]
    fn symbols_of_c() {
        let syn = Syntaxes::new();
        let buf = Buffer::new("struct espada { int filo; };\n\nint main(void) {\n    return 0;\n}\n");
        let mut ds = DocSyntax::new(syn.detect("a.c", ""));
        assert!(ds.ensure(&syn, &buf, buf.len_lines() - 1, Duration::from_secs(5)));
        let syms = ds.symbols(&buf, 4);
        let names: Vec<(&str, u8)> = syms.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert_eq!(names, vec![("espada", 2), ("main", 1)], "{:?}", ds.spans(0));
    }
}
