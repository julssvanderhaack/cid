//! El autocompletado: las palabras del texto abierto y las palabras clave del
//! lenguaje, más lo que diga su servidor LSP si está instalado.

use crate::doc::{is_word, Doc};
use std::collections::HashSet;

#[derive(Clone, Default)]
pub struct Item {
    pub label: String,
    pub insert: String,
    pub detail: String,
    /// Un esqueleto (if, switch, for…): lo que se pone, con `\t` y `$0`.
    pub snippet: Option<String>,
}

pub struct Popup {
    pub start: usize, // dónde empieza la palabra que se escribe
    pub prefix: String,
    pub items: Vec<Item>,
    pub sel: usize,
    pub scroll: usize,
    pub lsp_req: Option<i64>,
    pub lsp_items: Vec<Item>,
    /// Los esqueletos que empiezan por lo escrito: van los primeros.
    pub snippets: Vec<Item>,
}

pub const SHOWN: usize = 9;

fn keywords(syntax: &str) -> &'static str {
    match syntax {
        "Rust" => "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while String Vec Option Result Some None Ok Err Box println format derive Default Clone Debug usize isize u8 u16 u32 u64 i8 i16 i32 i64 f32 f64 bool char str",
        "C" | "C++" | "Objective-C" => "auto break case char const continue default do double else enum extern float for goto if inline int long register return short signed sizeof static struct switch typedef union unsigned void volatile while include define ifdef ifndef endif pragma NULL true false bool size_t uint8_t uint16_t uint32_t uint64_t int8_t int16_t int32_t int64_t printf malloc free class namespace template typename public private protected virtual override nullptr new delete this using std string vector",
        "Python" => "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield self print len range str int float list dict set tuple open isinstance enumerate __init__ __name__ __main__",
        "JavaScript" | "JavaScript (Babel)" | "TypeScript" | "TypeScriptReact" => "async await break case catch class const continue debugger default delete do else export extends false finally for function if import in instanceof let new null return super switch this throw true try typeof undefined var void while yield console log document window Promise interface type implements readonly string number boolean any unknown never",
        "Go" => "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var nil true false string int int64 float64 bool error byte rune make len append fmt Println Printf Errorf",
        "Java" | "C#" | "Kotlin" => "abstract boolean break byte case catch char class const continue default do double else enum extends final finally float for if implements import instanceof int interface long native new null package private protected public return short static super switch synchronized this throw throws try void volatile while true false String System Override namespace using var string bool override fun val when",
        "Ada" => "abort abs abstract accept access aliased all and array at begin body case constant declare delay delta digits do else elsif end entry exception exit for function generic goto if in interface is limited loop mod new not null of or others out overriding package pragma private procedure protected raise range record rem renames requeue return reverse select separate some subtype synchronized tagged task terminate then type until use when while with xor Integer Natural Positive Float Boolean Character String Duration True False Ada Text_IO Put_Line Put Get_Line New_Line Integer_Text_IO Unbounded_String Containers Vectors Image Length First Last Range Access",
        "Bourne Again Shell (bash)" => "if then else elif fi for while until do done case esac function in select return exit echo printf read local export readonly declare unset source alias cd pwd test true false shift break continue trap eval exec set",
        "Lua" => "and break do else elseif end false for function goto if in local nil not or repeat return then true until while print pairs ipairs require string table math tostring tonumber type setmetatable",
        "SQL" => "SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE ALTER DROP INDEX VIEW JOIN LEFT RIGHT INNER OUTER ON GROUP BY ORDER HAVING LIMIT OFFSET UNION DISTINCT AS AND OR NOT NULL PRIMARY KEY FOREIGN REFERENCES DEFAULT COUNT SUM AVG MIN MAX BEGIN COMMIT ROLLBACK",
        "HTML" => "html head body div span title meta link script style section article header footer nav main form input button label select option table thead tbody href class src alt type name value",
        "CSS" => "color background margin padding border display flex grid position absolute relative fixed width height font-size font-family font-weight text-align justify-content align-items important none block inline",
        _ => "",
    }
}

fn starts_ci(word: &str, prefix: &str) -> bool {
    let mut w = word.chars();
    prefix.chars().all(|p| w.next().is_some_and(|c| c.to_lowercase().eq(p.to_lowercase())))
}

/// Las palabras del texto y del lenguaje que empiezan por `prefix`.
pub fn word_items(doc: &Doc, prefix: &str, syntax: &str) -> Vec<Item> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Item> = Vec::new();
    if prefix.is_empty() {
        return out;
    }
    for k in keywords(syntax).split(' ') {
        if k.len() > prefix.len() && starts_ci(k, prefix) && seen.insert(k.to_string()) {
            out.push(Item { label: k.to_string(), insert: k.to_string(), detail: syntax.to_string(), snippet: None });
        }
    }
    if doc.buf.len_chars() < 4_000_000 {
        let mut word = String::new();
        let mut pos: usize;
        let mut wstart = 0usize;
        let own = doc_start(doc); // la palabra del cursor no se ofrece a sí misma
        let mut push = |word: &mut String, wstart: usize| {
            if word.chars().count() > prefix.chars().count()
                && !word.starts_with(|c: char| c.is_ascii_digit())
                && wstart != own
                && starts_ci(word, prefix)
                && seen.insert(word.clone())
            {
                out.push(Item { label: word.clone(), insert: word.clone(), detail: String::new(), snippet: None });
            }
            word.clear();
        };
        // Solo alrededor del cursor: en un fichero grande, recorrerlo entero en
        // cada letra frena la escritura (las de todo el proyecto ya vienen del índice).
        const AROUND: usize = 3000;
        let line = doc.buf.line_col(doc.caret.min(doc.buf.len_chars())).0;
        let first = line.saturating_sub(AROUND);
        let last = (line + AROUND).min(doc.buf.len_lines());
        let (a, b) = (doc.buf.line_start(first), if last >= doc.buf.len_lines() { doc.buf.len_chars() } else { doc.buf.line_start(last) });
        // Con líneas larguísimas alrededor, un trozo a cada lado del cursor.
        const REACH: usize = 200_000;
        let (a, b) = (a.max(doc.caret.saturating_sub(REACH)), b.min(doc.caret + REACH));
        pos = a;
        for chunk in doc.buf.rope().slice(a..b).chunks() {
            for c in chunk.chars() {
                if is_word(c) {
                    if word.is_empty() {
                        wstart = pos;
                    }
                    word.push(c);
                } else if !word.is_empty() {
                    push(&mut word, wstart);
                }
                pos += 1;
            }
        }
        if !word.is_empty() {
            push(&mut word, wstart);
        }
    }
    // Primero las que empiezan igual (con sus mayúsculas), y por orden.
    out.sort_by(|a, b| {
        let (ea, eb) = (a.label.starts_with(prefix), b.label.starts_with(prefix));
        eb.cmp(&ea).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    out.truncate(300);
    out
}

/// Los esqueletos del lenguaje (y los propios) cuya palabra empieza por lo
/// escrito: «sw» trae «switch / case», «if» trae «if» e «if / else».
pub fn snippet_items(prefix: &str, syntax: &str, user: &[(String, String)]) -> Vec<Item> {
    if prefix.is_empty() {
        return vec![];
    }
    let fits = |label: &str| {
        let key = label.split([' ', '/']).next().unwrap_or(label);
        starts_ci(key, prefix) || starts_ci(label, prefix)
    };
    let mut out: Vec<Item> = Vec::new();
    let builtin = crate::snippets::for_syntax(syntax).iter().map(|s| (crate::i18n::tr(s.label).into_owned(), s.body.to_string()));
    for (label, body) in user.iter().cloned().chain(builtin) {
        if fits(&label) && !out.iter().any(|it| it.label == label) {
            out.push(Item { insert: String::new(), detail: "esqueleto".into(), snippet: Some(body), label });
        }
    }
    out
}

/// Dónde empieza la palabra del cursor: esa no se ofrece a sí misma.
fn doc_start(doc: &Doc) -> usize {
    doc.word_prefix().0
}

impl Popup {
    /// Junta lo del servidor (primero) con las palabras, sin repetir.
    pub fn merge(&mut self, words: Vec<Item>) {
        let mut seen: HashSet<String> = HashSet::new();
        let mut all: Vec<Item> = self.snippets.clone();
        for it in self.lsp_items.iter().filter(|it| self.prefix.is_empty() || starts_ci(&it.label, &self.prefix)) {
            if seen.insert(it.label.clone()) {
                all.push(it.clone());
            }
        }
        for it in words {
            if seen.insert(it.label.clone()) {
                all.push(it);
            }
        }
        self.items = all;
        self.sel = self.sel.min(self.items.len().saturating_sub(1));
        self.scroll = self.scroll.min(self.sel);
    }

    pub fn step(&mut self, delta: isize) {
        let n = self.items.len() as isize;
        if n == 0 {
            return;
        }
        self.sel = (self.sel as isize + delta).rem_euclid(n) as usize;
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + SHOWN {
            self.scroll = self.sel + 1 - SHOWN;
        }
    }
}
