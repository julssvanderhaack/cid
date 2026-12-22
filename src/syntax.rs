//! Coloreado de sintaxis con las gramáticas de Sublime Text (syntect, más las
//! de bat con two-face: unos 200 lenguajes). Cada trozo sale con una clase
//! (palabra clave, tipo, cadena...); el
//! color de cada clase lo pone el tema al dibujar.
//!
//! Las líneas se analizan en orden, guardando el estado en el que empieza
//! cada una; un cambio invalida de su línea en adelante, y se vuelve a
//! analizar poco a poco (con un tope de tiempo por fotograma).

use crate::buffer::Buffer;
use crate::theme::{mix, Theme};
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
    // Las de los volcados de visor_pv (.fp, ver fpdump.rs), con los colores de fpview.
    /// Adornos: asteriscos, rayas y los guiones de lo que no tiene valor.
    Dim,
    /// El título de un apartado, entre signos de igual.
    Subhead,
    /// Los títulos de las columnas de una tabla.
    Header,
    /// La clave de «clave : valor» y el nombre de un campo ADEXP.
    Key,
    /// Su valor.
    Value,
    /// Una fecha y hora.
    Stamp,
    /// Una posición.
    Geo,
    /// Lo que dice que algo ha ido mal.
    Alert,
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
            Class::Dim => mix(t.bg, t.muted, 0.8),
            Class::Subhead => t.blue,
            Class::Header => mix(t.fg, crate::fpdump::strong(t), 0.55),
            Class::Key => mix(t.blue, t.fg, 0.3),
            Class::Value => mix(t.fg, crate::fpdump::strong(t), 0.7),
            Class::Stamp => t.ansi[5],
            Class::Geo => mix(t.fg, t.ansi[2], 0.6),
            Class::Alert => t.ansi[9],
        }
    }
    pub fn bold(self) -> bool {
        matches!(self, Class::Keyword | Class::Heading | Class::Subhead | Class::Header | Class::Alert)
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
        // Un volcado de visor_pv no es de ninguna gramática: va aparte (DocSyntax::fp).
        if crate::fpdump::is_fp(file_name) {
            return self.plain;
        }
        let ext = file_name.rsplit('.').next().unwrap_or("");
        // Un .h es casi siempre de C (o de C++), no de Objective-C como dice la sintaxis.
        if ext.eq_ignore_ascii_case("h") && file_name.contains('.') {
            if let Some(i) = self.set.syntaxes().iter().position(|x| x.name == "C") {
                return i;
            }
        }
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

/// «\\section{Título}» → (el título, su nivel).
fn tex_heading(text: &str) -> Option<(String, usize)> {
    let t = text.trim_start().strip_prefix('\\')?;
    let levels = [("part", 0), ("chapter", 0), ("section", 1), ("subsection", 2), ("subsubsection", 3), ("paragraph", 4), ("frametitle", 2)];
    let (cmd, depth) = levels.iter().find(|(c, _)| t.starts_with(c) && t[c.len()..].starts_with(['{', '*', '[']))?;
    let rest = t[cmd.len()..].trim_start_matches('*');
    // Un título corto entre corchetes no es el que se ve: se salta.
    let rest = if rest.starts_with('[') { &rest[rest.find(']')? + 1..] } else { rest };
    let body = rest.strip_prefix('{')?;
    let mut lvl = 0;
    let mut end = body.len();
    for (i, c) in body.char_indices() {
        match c {
            '{' => lvl += 1,
            '}' if lvl == 0 => {
                end = i;
                break;
            }
            '}' => lvl -= 1,
            _ => {}
        }
    }
    let name = body[..end].trim();
    (!name.is_empty()).then(|| (name.to_string(), *depth))
}

/// «package [body] X is», «type T is», «task [type|body] T is»… → el nombre.
fn ada_decl(text: &str) -> Option<String> {
    let t = text.trim_start();
    let low = t.to_ascii_lowercase();
    if !(low.trim_end().ends_with(" is") || low.contains(" is ") || low.contains(" is\t")) {
        return None;
    }
    let mut words = low.split_whitespace();
    let first = words.next()?;
    let mut skip = match first {
        "package" | "task" | "protected" => 1,
        "type" | "subtype" => 1,
        _ => return None,
    };
    if matches!(first, "package" | "task" | "protected") && matches!(words.next(), Some("body" | "type")) {
        skip = 2;
    }
    let name = t.split_whitespace().nth(skip)?;
    let name: String = name.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
    (!name.is_empty() && name.chars().next().is_some_and(|c| c.is_alphabetic())).then_some(name)
}

const LINE_MAX: usize = 3000; // una línea más larga no se colorea

pub struct DocSyntax {
    pub syntax: usize,
    /// Un volcado de visor_pv (.fp): se colorea como en fpview y no con una
    /// gramática (`syntax` es la del texto plano). No sale en la lista de
    /// lenguajes; elegir uno de ella lo quita.
    pub fp: bool,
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
        Self { syntax, fp: false, states: vec![], spans: vec![], depths: vec![] }
    }

    /// La de un fichero, por su nombre o su primera línea.
    pub fn for_file(syn: &Syntaxes, name: &str, first_line: &str) -> Self {
        let mut ds = Self::new(syn.detect(name, first_line));
        ds.fp = crate::fpdump::is_fp(name);
        ds
    }

    pub fn set_syntax(&mut self, syntax: usize) {
        self.syntax = syntax;
        self.fp = false;
        // Todo de nuevo: el estado de la primera línea era de la gramática anterior.
        self.states.clear();
        self.spans.clear();
        self.depths.clear();
    }

    /// Pasa a colorearse como un volcado de visor_pv.
    pub fn set_fp(&mut self, plain: usize) {
        self.set_syntax(plain);
        self.fp = true;
    }

    /// Suelta lo analizado (y su memoria): un documento grande va sin colorear.
    pub fn forget(&mut self) {
        if !self.spans.is_empty() || !self.states.is_empty() {
            self.states = vec![];
            self.spans = vec![];
            self.depths = vec![];
        }
    }

    pub fn invalidate(&mut self, line: usize) {
        // En un volcado, una línea cambiada puede hacer (o deshacer) títulos de tabla las de encima.
        let line = if self.fp { line.saturating_sub(crate::fpdump::HEADER_REACH) } else { line };
        if line < self.spans.len() {
            self.spans.truncate(line);
            self.states.truncate(line + 1);
            self.depths.truncate(line + 1);
        }
    }

    /// Los paréntesis abiertos al empezar la línea (si ya se ha coloreado hasta ahí).
    pub fn depth(&self, line: usize) -> Option<u32> {
        // Los paréntesis de un volcado no se colorean por parejas.
        if self.fp {
            return None;
        }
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
        // Un volcado: sus secciones, como las llama visor_pv.
        if self.fp {
            return crate::fpdump::sections(buf);
        }
        let mut out: Vec<Symbol> = Vec::new();
        for (line, spans) in self.spans.iter().enumerate() {
            if line >= buf.len_lines() {
                break;
            }
            // LaTeX: \chapter, \section… (su nivel, lo que va dentro de qué).
            if buf.line_text(line).trim_start().starts_with('\\') {
                if let Some((name, depth)) = tex_heading(&buf.line_text(line)) {
                    out.push(Symbol { line, name, kind: 4, depth });
                    continue;
                }
            }
            let Some(sp) = spans.iter().find(|s| s.def != 0) else {
                // Ada (y VHDL): «package X is», «type T is…», que la gramática no marca.
                let text = buf.line_text(line);
                if let Some(name) = ada_decl(&text) {
                    let cols: usize = text.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { indent } else { 1 }).sum();
                    out.push(Symbol { line, name, kind: 2, depth: (cols / indent.max(1)).min(8) });
                }
                continue;
            };
            let text = buf.line_text(line);
            // «end Nombre;» cierra lo de arriba (Ada, Ruby…): no es otro.
            if text.trim_start().get(..4).is_some_and(|w| w.eq_ignore_ascii_case("end ")) {
                continue;
            }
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
        if self.fp {
            let n = buf.len_lines();
            let start = Instant::now();
            let mut k = 0;
            while self.spans.len() <= upto {
                let i = self.spans.len();
                let text = buf.line_text(i);
                let spans = if text.len() <= LINE_MAX {
                    let next: Vec<String> = (i + 1..n.min(i + 1 + crate::fpdump::HEADER_REACH)).map(|j| buf.line_text(j)).collect();
                    crate::fpdump::spans(&text, &next)
                } else {
                    Vec::new()
                };
                self.spans.push(spans);
                k += 1;
                if k % 64 == 0 && start.elapsed() > budget {
                    break;
                }
            }
            return self.spans.len() > upto;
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
#[cfg(test)]
mod ada {
    use super::*;
    #[test]
    fn titulos_de_latex() {
        assert_eq!(tex_heading("\\section{Introducción}"), Some(("Introducción".into(), 1)));
        assert_eq!(tex_heading("  \\subsection*{Uno {con} llaves}"), Some(("Uno {con} llaves".into(), 2)));
        assert_eq!(tex_heading("\\section[corto]{Largo}"), Some(("Largo".into(), 1)));
        assert_eq!(tex_heading("\\sectionmark{x}"), None);
    }

    #[test]
    fn cabecera_h_es_c() {
        let syn = Syntaxes::new();
        assert_eq!(syn.name(syn.detect("inventario.h", "")), "C");
        assert_eq!(syn.name(syn.detect("a.hpp", "")), "C++");
    }

    #[test]
    fn simbolos_de_ada() {
        let syn = Syntaxes::new();
        for f in ["a.adb", "a.ads", "a.gpr"] {
            assert_eq!(syn.name(syn.detect(f, "")), "Ada");
        }
        let src = "with Ada.Text_IO;\npackage body Pila is\n   type Nodo is record\n      X : Integer;\n   end record;\n   procedure Meter (P : in out Pila; X : Integer) is\n   begin\n      null;\n   end Meter;\n   function Tope (P : Pila) return Integer is (0);\nend Pila;\n";
        let buf = Buffer::new(src);
        let mut ds = DocSyntax::new(syn.detect("a.adb", ""));
        assert!(ds.ensure(&syn, &buf, buf.len_lines() - 1, Duration::from_secs(5)));
        let names: Vec<(usize, String)> = ds.symbols(&buf, 3).into_iter().map(|s| (s.line, s.name)).collect();
        assert_eq!(names, vec![(1, "Pila".into()), (2, "Nodo".into()), (5, "Meter".into()), (9, "Tope".into())]);
    }
}
