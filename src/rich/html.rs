//! Las notas se guardan en HTML (se abren en cualquier navegador). Aquí se
//! escribe ese HTML y se lee, tanto el propio como el que se pega de una web,
//! de un procesador de textos o de una hoja de cálculo.

use super::model::*;
use egui::Color32;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

pub const INDENT_PX: u32 = 30;

fn para_attrs(p: &Para) -> String {
    let mut css = Vec::new();
    if p.indent > 0 {
        css.push(format!("margin-left:{}px", p.indent as u32 * INDENT_PX));
    }
    match p.align {
        Align::Center => css.push("text-align:center".into()),
        Align::Right => css.push("text-align:right".into()),
        Align::Left => {}
    }
    let mut out = String::new();
    if let Kind::Todo(done) = p.kind {
        out.push_str(&format!(" data-todo=\"{}\"", if done { 1 } else { 0 }));
    }
    if !css.is_empty() {
        out.push_str(&format!(" style=\"{}\"", css.join(";")));
    }
    out
}

fn runs_html(runs: &[Run]) -> String {
    let mut out = String::new();
    for r in runs.iter().filter(|r| !r.text.is_empty()) {
        let st = &r.st;
        let mut open = String::new();
        let mut close = Vec::new();
        let mut tag = |o: String, c: &'static str| {
            open.push_str(&o);
            close.push(c);
        };
        if !st.link.is_empty() {
            tag(format!("<a href=\"{}\">", esc(&st.link)), "</a>");
        }
        if st.b {
            tag("<b>".into(), "</b>");
        }
        if st.i {
            tag("<i>".into(), "</i>");
        }
        if st.u {
            tag("<u>".into(), "</u>");
        }
        if st.s {
            tag("<s>".into(), "</s>");
        }
        if st.code {
            tag("<code>".into(), "</code>");
        }
        let mut css = Vec::new();
        if !st.font.is_empty() {
            css.push(format!("font-family:'{}'", st.font.replace(['\'', '"', '<', '>', '&', ';'], "")));
        }
        if st.size > 0.0 {
            css.push(format!("font-size:{}px", st.size.round()));
        }
        if let Some(c) = st.color {
            css.push(format!("color:{}", hex(c)));
        }
        if let Some(c) = st.mark {
            css.push(format!("background-color:{}", hex(c)));
        }
        if !css.is_empty() {
            tag(format!("<span style=\"{}\">", css.join(";")), "</span>");
        }
        out.push_str(&open);
        out.push_str(&esc(&r.text));
        for c in close.iter().rev() {
            out.push_str(c);
        }
    }
    out
}

fn para_html(p: &Para) -> String {
    let a = para_attrs(p);
    let body = runs_html(&p.runs);
    match p.kind {
        Kind::Title => format!("<h1 class=\"title\"{a}>{body}</h1>"),
        Kind::H1 => format!("<h1{a}>{body}</h1>"),
        Kind::H2 => format!("<h2{a}>{body}</h2>"),
        Kind::H3 => format!("<h3{a}>{body}</h3>"),
        Kind::Quote => format!("<blockquote{a}>{body}</blockquote>"),
        Kind::Code => format!("<pre{a}>{body}</pre>"),
        Kind::Todo(done) => format!("<p{a}><input type=\"checkbox\" disabled{}>{body}</p>", if done { " checked" } else { "" }),
        Kind::Bullet | Kind::Number | Kind::P => format!("<{}{a}>{body}</{}>", if p.kind == Kind::P { "p" } else { "li" }, if p.kind == Kind::P { "p" } else { "li" }),
    }
}

pub fn blocks_html(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut list: Option<Kind> = None;
    for b in blocks {
        let k = match b {
            Block::Text(p) if matches!(p.kind, Kind::Bullet | Kind::Number) => Some(p.kind),
            _ => None,
        };
        if list != k {
            match list {
                Some(Kind::Number) => out.push_str("</ol>\n"),
                Some(_) => out.push_str("</ul>\n"),
                None => {}
            }
            match k {
                Some(Kind::Number) => out.push_str("<ol>\n"),
                Some(_) => out.push_str("<ul>\n"),
                None => {}
            }
            list = k;
        }
        match b {
            Block::Text(p) => out.push_str(&para_html(p)),
            Block::Rule => out.push_str("<hr>"),
            Block::Image(i) => {
                let w = if i.w > 0.0 { format!(" width=\"{}\"", i.w.round()) } else { String::new() };
                out.push_str(&format!("<div class=\"img\"><img src=\"{}\"{w}></div>", esc(&i.src)));
            }
            Block::Table(t) => {
                out.push_str("<table>\n");
                for r in &t.rows {
                    out.push_str("<tr>");
                    for c in r {
                        let a = para_attrs(c);
                        out.push_str(&format!("<td{a}>{}</td>", runs_html(&c.runs)));
                    }
                    out.push_str("</tr>\n");
                }
                out.push_str("</table>");
            }
        }
        out.push('\n');
    }
    match list {
        Some(Kind::Number) => out.push_str("</ol>\n"),
        Some(_) => out.push_str("</ul>\n"),
        None => {}
    }
    out
}

const CSS: &str = "body{font-family:Ubuntu,'Segoe UI',sans-serif;font-size:15px;max-width:60em;margin:2em auto;padding:0 1em;line-height:1.45}\
p,li,h1,h2,h3,td,pre,blockquote{white-space:pre-wrap}p{margin:0 0 .35em}h1.title{font-size:28px;border-bottom:1px solid #ccc;padding-bottom:4px}\
.created{color:#888;font-size:12px;margin-bottom:1.5em}ul,ol{margin:0 0 .35em;padding-left:1.4em}\
blockquote{border-left:3px solid #bbb;margin:0 0 .35em;padding-left:.8em;color:#555;font-style:italic}\
pre{background:#f2f2f2;padding:2px 6px;margin:0;font-family:'JetBrains Mono',monospace}code{font-family:'JetBrains Mono',monospace;background:#f2f2f2}\
table{border-collapse:collapse;margin:.4em 0}td{border:1px solid #aaa;padding:4px 8px;vertical-align:top;min-width:4em}\
.img img{max-width:100%}hr{border:0;border-top:1px solid #bbb}";

/// Los trozos de un párrafo en Markdown (negrita, cursiva, tachado, código, enlaces).
fn runs_markdown(runs: &[super::model::Run]) -> String {
    let mut out = String::new();
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        let mut t = if r.st.code {
            format!("`{}`", r.text)
        } else {
            r.text.replace('\\', "\\\\").replace('*', "\\*").replace('_', "\\_").replace('`', "\\`")
        };
        if !r.st.code {
            // Los espacios de los bordes, fuera de las marcas.
            let lead = t.len() - t.trim_start().len();
            let trail = t.len() - t.trim_end().len();
            let core = t.trim().to_string();
            if !core.is_empty() {
                let mut c = core;
                if r.st.s {
                    c = format!("~~{c}~~");
                }
                if r.st.i {
                    c = format!("*{c}*");
                }
                if r.st.b {
                    c = format!("**{c}**");
                }
                t = format!("{}{c}{}", " ".repeat(lead), " ".repeat(trail));
            }
        }
        if !r.st.link.is_empty() {
            t = format!("[{t}]({})", r.st.link);
        }
        out.push_str(&t);
    }
    out
}

/// Una nota en Markdown: títulos, listas, casillas, citas, código, tablas e imágenes.
pub fn page_markdown(page: &Page) -> String {
    let mut out = String::new();
    let mut prev: Option<Kind> = None;
    let mut number = 0;
    for b in &page.blocks {
        let kind = if let Block::Text(p) = b { Some(p.kind) } else { None };
        let list = |k: Option<Kind>| matches!(k, Some(Kind::Bullet | Kind::Number | Kind::Todo(_)));
        // Una línea en blanco entre bloques, salvo dentro de una lista, una cita o el código.
        let joined = (list(prev) && list(kind)) || (prev == Some(Kind::Quote) && kind == Some(Kind::Quote)) || (prev == Some(Kind::Code) && kind == Some(Kind::Code));
        if prev == Some(Kind::Code) && kind != Some(Kind::Code) {
            out.push_str("```\n");
        }
        if !out.is_empty() && !joined {
            out.push('\n');
        }
        if kind != Some(Kind::Number) {
            number = 0;
        }
        match b {
            Block::Text(p) => {
                let pad = "  ".repeat(p.indent as usize);
                let body = runs_markdown(&p.runs);
                match p.kind {
                    Kind::Title => out.push_str(&format!("# {}\n", body.trim())),
                    Kind::H1 => out.push_str(&format!("## {}\n", body.trim())),
                    Kind::H2 => out.push_str(&format!("### {}\n", body.trim())),
                    Kind::H3 => out.push_str(&format!("#### {}\n", body.trim())),
                    Kind::P => out.push_str(&format!("{body}\n")),
                    Kind::Bullet => out.push_str(&format!("{pad}- {body}\n")),
                    Kind::Number => {
                        number += 1;
                        out.push_str(&format!("{pad}{number}. {body}\n"));
                    }
                    Kind::Todo(done) => out.push_str(&format!("{pad}- [{}] {body}\n", if done { "x" } else { " " })),
                    Kind::Quote => out.push_str(&format!("> {body}\n")),
                    Kind::Code => {
                        if prev != Some(Kind::Code) {
                            out.push_str("```\n");
                        }
                        out.push_str(&p.text());
                        out.push('\n');
                    }
                }
            }
            Block::Rule => out.push_str("---\n"),
            Block::Image(i) => out.push_str(&format!("![]({})\n", i.src)),
            Block::Table(t) => {
                let cell = |p: &super::model::Para| runs_markdown(&p.runs).replace('|', "\\|").replace('\n', " ");
                for (r, row) in t.rows.iter().enumerate() {
                    out.push_str(&format!("| {} |\n", row.iter().map(cell).collect::<Vec<_>>().join(" | ")));
                    if r == 0 {
                        out.push_str(&format!("|{}\n", " --- |".repeat(row.len())));
                    }
                }
            }
        }
        prev = kind;
    }
    if prev == Some(Kind::Code) {
        out.push_str("```\n");
    }
    out
}

pub fn page_html(page: &Page) -> String {
    let title = page.title();
    let mut out = format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"generator\" content=\"Cid\">\n<meta name=\"created\" content=\"{}\">\n<title>{}</title>\n<style>{CSS}</style>\n</head>\n<body>\n",
        esc(&page.created),
        esc(&title)
    );
    if let Some(first) = page.blocks.first() {
        out.push_str(&blocks_html(std::slice::from_ref(first)));
    }
    if !page.created.is_empty() {
        out.push_str(&format!("<div class=\"created\">{}</div>\n", esc(&page.created)));
    }
    out.push_str(&blocks_html(&page.blocks[1.min(page.blocks.len())..]));
    out.push_str("</body>\n</html>\n");
    out
}

// --- La lectura ---

#[derive(Debug, PartialEq)]
enum Tok {
    Text(String),
    Open(String, Vec<(String, String)>, bool),
    Close(String),
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // En bytes: cortar la cadena a los 12 podía caer en mitad de una letra con tilde.
        let end = rest.as_bytes().iter().take(12).position(|b| *b == b';');
        let Some(end) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn tokens(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if text_start < i {
            out.push(Tok::Text(unescape(&s[text_start..i])));
        }
        if s[i..].starts_with("<!--") {
            i = s[i..].find("-->").map(|e| i + e + 3).unwrap_or(b.len());
            text_start = i;
            continue;
        }
        if s[i..].starts_with("<!") || s[i..].starts_with("<?") {
            i = s[i..].find('>').map(|e| i + e + 1).unwrap_or(b.len());
            text_start = i;
            continue;
        }
        // La etiqueta, respetando las comillas.
        let mut j = i + 1;
        let mut q = 0u8;
        while j < b.len() {
            let c = b[j];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                q = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &s[i + 1..j.min(b.len())];
        i = (j + 1).min(b.len());
        text_start = i;
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Tok::Close(name.trim().to_lowercase()));
            continue;
        }
        let self_close = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let name = inner[..name_end].to_lowercase();
        if name.is_empty() || !name.chars().next().unwrap().is_ascii_alphabetic() {
            out.push(Tok::Text(format!("<{inner}>")));
            continue;
        }
        let mut attrs = Vec::new();
        let a = &inner[name_end..];
        let ab = a.as_bytes();
        let mut k = 0;
        while k < ab.len() {
            while k < ab.len() && ab[k].is_ascii_whitespace() {
                k += 1;
            }
            let ks = k;
            while k < ab.len() && !ab[k].is_ascii_whitespace() && ab[k] != b'=' {
                k += 1;
            }
            let key = a[ks..k].to_lowercase();
            while k < ab.len() && ab[k].is_ascii_whitespace() {
                k += 1;
            }
            let mut val = String::new();
            if k < ab.len() && ab[k] == b'=' {
                k += 1;
                while k < ab.len() && ab[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < ab.len() && (ab[k] == b'"' || ab[k] == b'\'') {
                    let qc = ab[k];
                    let vs = k + 1;
                    k = vs;
                    while k < ab.len() && ab[k] != qc {
                        k += 1;
                    }
                    val = unescape(&a[vs..k.min(ab.len())]);
                    k += 1;
                } else {
                    let vs = k;
                    while k < ab.len() && !ab[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    val = unescape(&a[vs..k]);
                }
            }
            if !key.is_empty() {
                attrs.push((key, val));
            }
        }
        out.push(Tok::Open(name, attrs, self_close));
    }
    if text_start < b.len() {
        out.push(Tok::Text(unescape(&s[text_start..])));
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

fn css<'a>(attrs: &'a [(String, String)]) -> Vec<(String, &'a str)> {
    attr(attrs, "style")
        .map(|s| s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim())).collect())
        .unwrap_or_default()
}

pub fn parse_color(v: &str) -> Option<Color32> {
    let v = v.trim().trim_end_matches("!important").trim().to_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        let n = u32::from_str_radix(h.get(..6)?, 16).ok()?;
        return Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8));
    }
    if let Some(inner) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")) {
        let n: Vec<f32> = inner.trim_end_matches(')').split([',', ' ', '/']).filter_map(|x| x.trim().parse().ok()).collect();
        if n.len() >= 4 && n[3] == 0.0 {
            return None;
        }
        if n.len() >= 3 {
            return Some(Color32::from_rgb(n[0] as u8, n[1] as u8, n[2] as u8));
        }
    }
    let named = match v.as_str() {
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "gray" | "grey" => 0x808080,
        "white" => 0xffffff,
        "black" => 0x000000,
        _ => return None,
    };
    Some(Color32::from_rgb((named >> 16) as u8, (named >> 8) as u8, named as u8))
}

fn px(v: &str) -> Option<f32> {
    let v = v.trim().to_lowercase();
    let num: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let n: f32 = num.parse().ok()?;
    Some(if v.ends_with("pt") {
        n * 4.0 / 3.0
    } else if v.ends_with("em") || v.ends_with("rem") {
        n * 15.0
    } else {
        n
    })
}

struct Parser {
    blocks: Vec<Block>,
    cur: Option<Para>,
    /// (etiqueta, estilo) por cada elemento en línea abierto.
    styles: Vec<(String, Style)>,
    /// El tipo de párrafo que dan los elementos de bloque abiertos.
    kinds: Vec<(String, Kind, u8, Align)>,
    lists: Vec<bool>,
    table: Option<Table>,
    cell: bool,
    skip: Vec<String>,
    keep_space: bool,
    created: String,
    title: String,
    own: bool,
}

impl Parser {
    fn style(&self) -> Style {
        self.styles.last().map(|s| s.1.clone()).unwrap_or_default()
    }

    fn context(&self) -> (Kind, u8, Align) {
        let mut kind = Kind::P;
        let mut indent = 0u8;
        let mut align = Align::Left;
        for (_, k, i, a) in &self.kinds {
            if *k != Kind::P {
                kind = *k;
            }
            indent = indent.saturating_add(*i);
            if *a != Align::Left {
                align = *a;
            }
        }
        if !self.own && self.lists.len() > 1 {
            indent = indent.saturating_add(self.lists.len() as u8 - 1);
        }
        (kind, indent, align)
    }

    fn flush(&mut self) {
        if let Some(mut p) = self.cur.take() {
            // Los espacios del principio y del final de un párrafo de una web no cuentan.
            if !self.keep_space && p.kind != Kind::Code {
                if let Some(r) = p.runs.first_mut() {
                    r.text = r.text.trim_start_matches(|c: char| c.is_ascii_whitespace()).to_string();
                }
                if let Some(r) = p.runs.last_mut() {
                    r.text = r.text.trim_end_matches(|c: char| c.is_ascii_whitespace()).to_string();
                }
            }
            p.normalize();
            if self.table.is_some() && self.cell {
                if let Some(t) = self.table.as_mut() {
                    if let Some(row) = t.rows.last_mut() {
                        match row.last_mut() {
                            Some(c) if !c.is_empty() => {
                                c.runs.push(Run { text: " ".into(), st: Style::default() });
                                c.append(p);
                            }
                            Some(c) => *c = p,
                            None => row.push(p),
                        }
                    }
                }
                return;
            }
            let empty = p.is_empty();
            // Los párrafos vacíos de una web sobran; los de una nota, no.
            if !empty || self.own || p.kind.is_list() {
                self.blocks.push(Block::Text(p));
            }
        }
    }

    fn start_para(&mut self) {
        self.flush();
        let (kind, indent, align) = self.context();
        let mut p = Para::new(kind);
        p.indent = indent;
        p.align = align;
        self.cur = Some(p);
    }

    fn text(&mut self, t: &str) {
        if !self.skip.is_empty() {
            return;
        }
        let pre = self.keep_space || self.kinds.iter().any(|k| k.1 == Kind::Code);
        let ws = |c: char| c.is_ascii_whitespace();
        let t = if pre {
            t.replace("\r\n", "\n")
        } else {
            let words: Vec<&str> = t.split(ws).filter(|w| !w.is_empty()).collect();
            if words.is_empty() {
                if t.is_empty() { String::new() } else { " ".to_string() }
            } else {
                format!("{}{}{}", if t.starts_with(ws) { " " } else { "" }, words.join(" "), if t.ends_with(ws) { " " } else { "" })
            }
        };
        // En un pre de una web, cada línea es un párrafo de código.
        if pre && !self.own && t.contains('\n') {
            let parts: Vec<String> = t.split('\n').map(str::to_string).collect();
            for (k, part) in parts.iter().enumerate() {
                if k > 0 {
                    self.start_para();
                }
                self.text_piece(part);
            }
            return;
        }
        self.text_piece(&t);
    }

    fn text_piece(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        if self.cur.is_none() {
            // Fuera de un párrafo, los espacios sueltos sobran.
            if t.trim().is_empty() || self.table.is_some() && !self.cell {
                return;
            }
            self.start_para();
        }
        let mut st = self.style();
        if let Some(p) = &self.cur {
            if p.kind == Kind::Code {
                st.code = false;
            }
            // No dos espacios seguidos entre elementos de una web.
            if !self.keep_space && t.starts_with(' ') && (p.is_empty() || p.text().ends_with(' ')) {
                let t2 = t.trim_start_matches(' ');
                if t2.is_empty() {
                    return;
                }
                let n = p.len();
                self.cur.as_mut().unwrap().insert(n, t2, &st);
                return;
            }
        }
        let p = self.cur.as_mut().unwrap();
        let n = p.len();
        p.insert(n, t, &st);
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)], self_close: bool) {
        if name == "meta" {
            if attr(attrs, "name") == Some("generator") && attr(attrs, "content") == Some("Cid") {
                self.own = true;
                self.keep_space = true;
            }
            if attr(attrs, "name") == Some("created") {
                self.created = attr(attrs, "content").unwrap_or("").to_string();
            }
            return;
        }
        if !self.skip.is_empty() {
            if !self_close && !matches!(name, "meta" | "link" | "br" | "img" | "input" | "hr") {
                self.skip.push(name.to_string());
            }
            return;
        }
        let c = css(attrs);
        let indent = c.iter().find(|(k, _)| k == "margin-left" || k == "padding-left" && self.own).and_then(|(_, v)| px(v)).map(|n| (n / INDENT_PX as f32).round() as u8).unwrap_or(0);
        let align = match c.iter().find(|(k, _)| k == "text-align").map(|(_, v)| *v).or_else(|| attr(attrs, "align")) {
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            _ => Align::Left,
        };
        match name {
            "head" | "style" | "script" | "noscript" | "template" | "svg" => {
                if !self_close {
                    self.skip.push(name.to_string());
                }
            }
            "title" => {
                if !self_close {
                    self.skip.push(name.to_string());
                }
            }
            "br" => {
                if self.cur.as_ref().is_some_and(|p| p.kind == Kind::Code) || self.cell {
                    let st = self.style();
                    if let Some(p) = self.cur.as_mut() {
                        let n = p.len();
                        p.insert(n, if self.cell { " " } else { "\n" }, &st);
                    }
                } else {
                    let (kind, ind, al) = self.cur.as_ref().map(|p| (p.kind, p.indent, p.align)).unwrap_or((Kind::P, 0, Align::Left));
                    self.flush();
                    let mut p = Para::new(if kind.is_list() { Kind::P } else { kind });
                    p.indent = if kind.is_list() { ind + 1 } else { ind };
                    p.align = al;
                    self.cur = Some(p);
                }
            }
            "hr" => {
                self.flush();
                if self.table.is_none() {
                    self.blocks.push(Block::Rule);
                }
            }
            "img" => {
                let src = attr(attrs, "src").unwrap_or("").to_string();
                if self.table.is_some() || src.is_empty() || src.starts_with("data:") && src.len() > 200_000 {
                    return;
                }
                // El div que la envuelve no es un párrafo.
                if self.cur.as_ref().is_some_and(|p| p.is_empty()) {
                    self.cur = None;
                }
                self.flush();
                let w = attr(attrs, "width").and_then(px).or_else(|| c.iter().find(|(k, _)| k == "width").and_then(|(_, v)| px(v))).unwrap_or(0.0);
                self.blocks.push(Block::Image(Image { src, w }));
            }
            "input" => {
                if attr(attrs, "type") == Some("checkbox") {
                    let done = attrs.iter().any(|(k, _)| k == "checked");
                    if self.cur.is_none() {
                        self.start_para();
                    }
                    if let Some(p) = self.cur.as_mut() {
                        p.kind = Kind::Todo(done);
                    }
                }
            }
            "table" => {
                self.flush();
                if self.table.is_none() {
                    self.table = Some(Table { rows: vec![] });
                }
            }
            "tr" => {
                self.flush();
                if let Some(t) = self.table.as_mut() {
                    t.rows.push(vec![]);
                }
            }
            "td" | "th" => {
                self.flush();
                if let Some(t) = self.table.as_mut() {
                    if t.rows.is_empty() {
                        t.rows.push(vec![]);
                    }
                    let mut p = Para::new(Kind::P);
                    p.align = align;
                    t.rows.last_mut().unwrap().push(p);
                    self.cell = true;
                    if name == "th" {
                        let mut st = self.style();
                        st.b = true;
                        self.styles.push((name.to_string(), st));
                    }
                }
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push(name == "ol");
                self.kinds.push((name.to_string(), Kind::P, if self.own { indent } else { 0 }, Align::Left));
            }
            "li" => {
                let ordered = self.lists.last().copied().unwrap_or(false);
                let kind = match attr(attrs, "data-todo") {
                    Some(v) => Kind::Todo(v == "1"),
                    None if ordered => Kind::Number,
                    None => Kind::Bullet,
                };
                self.kinds.push((name.to_string(), kind, indent, align));
                self.start_para();
            }
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "section" | "article" | "header" | "footer" | "main" | "aside" | "figure" | "dd" | "dt" | "center" => {
                let mut kind = match name {
                    "h1" if attr(attrs, "class") == Some("title") => Kind::Title,
                    "h1" => Kind::H1,
                    "h2" => Kind::H2,
                    "h3" | "h4" | "h5" | "h6" => Kind::H3,
                    "blockquote" => Kind::Quote,
                    "pre" => Kind::Code,
                    _ => Kind::P,
                };
                if let Some(v) = attr(attrs, "data-todo") {
                    kind = Kind::Todo(v == "1");
                }
                let align = if name == "center" { Align::Center } else { align };
                if attr(attrs, "class") == Some("created") {
                    self.skip.push(name.to_string());
                    return;
                }
                self.kinds.push((name.to_string(), kind, indent, align));
                if self.table.is_some() && self.cell {
                    return;
                }
                self.start_para();
            }
            _ => {
                // En línea: negrita, cursiva, enlaces, tipografías...
                let mut st = self.style();
                match name {
                    "b" | "strong" => st.b = true,
                    "i" | "em" | "cite" | "var" => st.i = true,
                    "u" | "ins" => st.u = true,
                    "s" | "strike" | "del" => st.s = true,
                    "code" | "kbd" | "samp" | "tt" => st.code = true,
                    "mark" => st.mark = Some(Color32::from_rgb(0xff, 0xf1, 0x76)),
                    "a" => {
                        if let Some(h) = attr(attrs, "href").filter(|h| !h.starts_with('#') && !h.starts_with("javascript:")) {
                            st.link = h.to_string();
                        }
                    }
                    "font" => {
                        if let Some(f) = attr(attrs, "face") {
                            st.font = f.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"']).to_string();
                        }
                        if let Some(c) = attr(attrs, "color").and_then(parse_color) {
                            st.color = Some(c);
                        }
                    }
                    _ => {}
                }
                for (k, v) in &c {
                    match k.as_str() {
                        "font-weight" => st.b = v.starts_with("bold") || v.parse::<u32>().is_ok_and(|n| n >= 600),
                        "font-style" => st.i = v.starts_with("italic") || v.starts_with("oblique"),
                        "text-decoration" | "text-decoration-line" => {
                            if v.contains("underline") {
                                st.u = true;
                            }
                            if v.contains("line-through") {
                                st.s = true;
                            }
                        }
                        "font-family" if self.own => st.font = v.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"']).to_string(),
                        "font-size" if self.own => st.size = px(v).unwrap_or(0.0),
                        "color" if self.own => st.color = parse_color(v),
                        "background-color" | "background" => st.mark = parse_color(v).filter(|c| self.own || (c.r() as u32 + c.g() as u32 + c.b() as u32) < 740),
                        _ => {}
                    }
                }
                if !self_close {
                    self.styles.push((name.to_string(), st));
                }
            }
        }
    }

    fn close(&mut self, name: &str) {
        if let Some(top) = self.skip.last() {
            if top == name {
                self.skip.pop();
            }
            return;
        }
        match name {
            "table" => {
                self.flush();
                self.cell = false;
                if let Some(mut t) = self.table.take() {
                    t.rows.retain(|r| !r.is_empty());
                    if !t.rows.is_empty() {
                        t.fix();
                        self.blocks.push(Block::Table(t));
                    }
                }
            }
            "td" | "th" => {
                self.flush();
                self.cell = false;
                if name == "th" {
                    if let Some(i) = self.styles.iter().rposition(|s| s.0 == "th") {
                        self.styles.truncate(i);
                    }
                }
            }
            "tr" => self.flush(),
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
                if let Some(i) = self.kinds.iter().rposition(|k| k.0 == name) {
                    self.kinds.truncate(i);
                }
            }
            "li" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "section" | "article" | "header" | "footer" | "main" | "aside" | "figure" | "dd" | "dt" | "center" => {
                if let Some(i) = self.kinds.iter().rposition(|k| k.0 == name) {
                    if !(self.table.is_some() && self.cell) {
                        self.flush();
                    }
                    self.kinds.truncate(i);
                }
            }
            _ => {
                if let Some(i) = self.styles.iter().rposition(|s| s.0 == name) {
                    self.styles.truncate(i);
                }
            }
        }
    }
}

fn parse(s: &str) -> Parser {
    let mut p = Parser {
        blocks: vec![],
        cur: None,
        styles: vec![],
        kinds: vec![],
        lists: vec![],
        table: None,
        cell: false,
        skip: vec![],
        keep_space: false,
        created: String::new(),
        title: String::new(),
        own: false,
    };
    let toks = tokens(s);
    let mut in_title = false;
    for t in toks {
        match t {
            Tok::Text(x) => {
                if in_title {
                    p.title.push_str(&x);
                } else {
                    p.text(&x);
                }
            }
            Tok::Open(n, a, sc) => {
                if n == "title" {
                    in_title = true;
                }
                p.open(&n, &a, sc);
            }
            Tok::Close(n) => {
                if n == "title" {
                    in_title = false;
                }
                p.close(&n);
            }
        }
    }
    p.flush();
    if let Some(mut t) = p.table.take() {
        t.rows.retain(|r| !r.is_empty());
        if !t.rows.is_empty() {
            t.fix();
            p.blocks.push(Block::Table(t));
        }
    }
    p
}

/// Una nota guardada (o cualquier HTML abierto como nota).
pub fn page_from_html(s: &str) -> Page {
    let p = parse(s);
    let mut page = Page { created: p.created, blocks: p.blocks };
    if !matches!(page.blocks.first(), Some(Block::Text(x)) if x.kind == Kind::Title) {
        page.blocks.insert(0, Block::Text(Para::with_text(Kind::Title, p.title.trim(), Style::default())));
    }
    page.fix();
    page
}

/// Lo que se pega de una web o de otro programa.
pub fn fragment_from_html(s: &str) -> Vec<Block> {
    let mut blocks = parse(s).blocks;
    for b in &mut blocks {
        if let Block::Text(p) = b {
            if p.kind == Kind::Title {
                p.kind = Kind::H1;
            }
        }
    }
    // Sin párrafos vacíos al principio ni al final.
    while matches!(blocks.first(), Some(Block::Text(p)) if p.is_empty()) {
        blocks.remove(0);
    }
    while matches!(blocks.last(), Some(Block::Text(p)) if p.is_empty()) {
        blocks.pop();
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_to_markdown() {
        let html = page_html(&page_from_html("<h1 class=\"title\">Lista de la compra</h1><p>Hay <b>que</b> ir <a href=\"https://x.org\">hoy</a></p><ul><li>pan</li><li>leche</li></ul><p><input type=\"checkbox\" checked>hecho</p><p><input type=\"checkbox\">pendiente</p><pre>a = 1</pre><pre>b = 2</pre><table><tr><td>A</td><td>B</td></tr><tr><td>1</td><td>2</td></tr></table>"));
        let md = page_markdown(&page_from_html(&html));
        assert!(md.starts_with("# Lista de la compra\n"), "{md}");
        assert!(md.contains("Hay **que** ir [hoy](https://x.org)"), "{md}");
        assert!(md.contains("- pan\n- leche\n- [x] hecho\n- [ ] pendiente\n"), "{md}");
        assert!(md.contains("```\na = 1\nb = 2\n```\n"), "{md}");
        assert!(md.contains("| A | B |\n| --- | --- |\n| 1 | 2 |\n"), "{md}");
    }

    #[test]
    fn entities_next_to_accents() {
        // «&amp;» seguido de una letra con tilde justo en el byte 12.
        let pg = page_from_html("<p>Q&amp;A sesión</p>");
        assert!(page_html(&pg).contains("Q&amp;A sesión"));
        assert_eq!(unescape("&amp;A sesión"), "&A sesión");
        assert_eq!(unescape("a & b ñandú"), "a & b ñandú");
        assert_eq!(unescape("&lt;ñ&gt; &#241; &#xF1;"), "<ñ> ñ ñ");
    }

    #[test]
    fn attributes_with_non_ascii() {
        // 0x85 y 0xA0 son bytes de continuación de «à», el espacio duro, «Р»...
        for h in ["<font face=voilà>x</font>", "<td a=\"1\"\u{a0}b=\"2\">x</td>", "<a title=Россия href=x>y</a>"] {
            assert!(!tokens(h).is_empty());
        }
    }

    #[test]
    fn round_trip() {
        let mut pg = Page::new("Mi <nota>", "2026-12-08 10:30");
        let mut p = Para::with_text(Kind::P, "hola ", Style::default());
        p.insert(5, "mundo", &Style { b: true, font: "DejaVu Serif".into(), size: 20.0, color: Some(Color32::from_rgb(200, 0, 0)), link: "https://x.org/?a=1&b=2".into(), ..Default::default() });
        p.indent = 2;
        p.align = Align::Center;
        pg.blocks[1] = Block::Text(p);
        pg.blocks.push(Block::Text(Para::with_text(Kind::Bullet, "uno", Style::default())));
        pg.blocks.push(Block::Text(Para::with_text(Kind::Todo(true), "hecho", Style::default())));
        pg.blocks.push(Block::Text(Para::new(Kind::P)));
        let mut t = Table::new(2, 2);
        t.rows[1][1] = Para::with_text(Kind::P, "a & b", Style { i: true, ..Default::default() });
        pg.blocks.push(Block::Table(t));
        pg.blocks.push(Block::Image(Image { src: "imagenes/a b.png".into(), w: 320.0 }));
        pg.blocks.push(Block::Rule);
        pg.blocks.push(Block::Text(Para::with_text(Kind::Code, "  fn x() {}", Style::default())));
        pg.fix();
        let html = page_html(&pg);
        let back = page_from_html(&html);
        assert_eq!(back, pg, "\n{html}");
    }

    #[test]
    fn foreign_html() {
        let h = "<meta charset='utf-8'><h2>Lista</h2><ul><li>Uno <b>dos</b></li><li>tres<ul><li>dentro</li></ul></li></ul>\
                 <p>Ver <a href=\"https://x.org\">la web</a>&nbsp;ya</p><table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>";
        let f = fragment_from_html(h);
        let texts: Vec<String> = f.iter().map(Block::plain).collect();
        assert_eq!(texts, vec!["Lista", "Uno dos", "tres", "dentro", "Ver la web\u{a0}ya", "A\tB\n1\t2"]);
        match &f[3] {
            Block::Text(p) => assert_eq!((p.kind, p.indent), (Kind::Bullet, 1)),
            _ => panic!(),
        }
        match &f[4] {
            Block::Text(p) => assert_eq!(p.runs[1].st.link, "https://x.org"),
            _ => panic!(),
        }
    }
}
