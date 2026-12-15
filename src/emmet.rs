//! Un Emmet pequeño: `ul>li.item*3>a`, `div#id.clase[attr=v]{texto}`, `+`,
//! `^`, grupos `( )`, numeración con `$`, `!` para un HTML5 entero, y unas
//! cuantas abreviaturas de CSS (`m10`, `p10-20`, `df`, `c#f00`…). Devuelve el
//! texto para `Doc::insert_snippet`, con `$0` donde queda el cursor.

const TAGS: &[&str] = &[
    "a", "abbr", "address", "article", "aside", "audio", "b", "blockquote", "body", "br", "button", "canvas", "caption", "code", "col", "dd", "details", "dialog",
    "div", "dl", "dt", "em", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hr", "html", "i", "iframe", "img",
    "input", "label", "legend", "li", "link", "main", "meta", "nav", "ol", "option", "p", "pre", "script", "section", "select", "small", "span", "strong", "style",
    "sub", "summary", "sup", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "title", "tr", "u", "ul", "video",
];
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
const INLINE: &[&str] = &["a", "abbr", "b", "button", "code", "em", "i", "img", "input", "label", "small", "span", "strong", "sub", "sup", "u", "br", "option", "td", "th", "title", "li", "h1", "h2", "h3", "h4", "h5", "h6", "p", "dt", "dd", "caption", "legend", "summary", "figcaption"];
const SPOT: char = '\u{1}';

#[derive(Clone, Default, Debug)]
struct Node {
    tag: String,
    id: String,
    classes: Vec<String>,
    attrs: Vec<(String, Option<String>)>,
    text: Option<String>,
    children: Vec<Node>,
    index: Option<usize>,
}

struct P<'a> {
    s: &'a [char],
    i: usize,
    depth: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn number(&mut self) -> Option<usize> {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        self.s[st..self.i].iter().collect::<String>().parse().ok()
    }

    fn name(&mut self) -> String {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '$' | '@')) {
            self.i += 1;
        }
        self.s[st..self.i].iter().collect()
    }

    fn element(&mut self) -> Option<Node> {
        let mut n = Node { tag: self.name(), ..Default::default() };
        loop {
            match self.peek() {
                Some('#') => {
                    self.i += 1;
                    n.id = self.name();
                }
                Some('.') => {
                    self.i += 1;
                    let c = self.name();
                    if c.is_empty() {
                        return None;
                    }
                    n.classes.push(c);
                }
                Some('[') => {
                    self.i += 1;
                    loop {
                        while self.peek() == Some(' ') {
                            self.i += 1;
                        }
                        match self.peek() {
                            Some(']') => {
                                self.i += 1;
                                break;
                            }
                            None => return None,
                            _ => {}
                        }
                        let k = self.name();
                        if k.is_empty() {
                            return None;
                        }
                        let v = if self.peek() == Some('=') {
                            self.i += 1;
                            let q = self.peek().filter(|c| *c == '"' || *c == '\'');
                            if q.is_some() {
                                self.i += 1;
                            }
                            let st = self.i;
                            while let Some(c) = self.peek() {
                                if Some(c) == q || (q.is_none() && (c == ' ' || c == ']')) {
                                    break;
                                }
                                self.i += 1;
                            }
                            let v: String = self.s[st..self.i].iter().collect();
                            if q.is_some() {
                                self.i += 1;
                            }
                            Some(v)
                        } else {
                            None
                        };
                        n.attrs.push((k, v));
                    }
                }
                Some('{') => {
                    self.i += 1;
                    let st = self.i;
                    let mut depth = 1;
                    while let Some(c) = self.peek() {
                        if c == '{' {
                            depth += 1;
                        } else if c == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        self.i += 1;
                    }
                    self.peek()?;
                    n.text = Some(self.s[st..self.i].iter().collect());
                    self.i += 1;
                }
                _ => break,
            }
        }
        if n.tag.is_empty() && n.id.is_empty() && n.classes.is_empty() && n.attrs.is_empty() && n.text.is_none() {
            return None;
        }
        Some(n)
    }

    fn item(&mut self) -> Option<Vec<Node>> {
        let nodes = if self.peek() == Some('(') {
            self.i += 1;
            let (v, _) = self.seq()?;
            if self.peek() != Some(')') {
                return None;
            }
            self.i += 1;
            v
        } else {
            vec![self.element()?]
        };
        if self.peek() == Some('*') {
            self.i += 1;
            let k = self.number()?.clamp(1, 500);
            if k * nodes.iter().map(size).sum::<usize>() > MAX_NODES {
                return None;
            }
            let mut out = Vec::new();
            for i in 0..k {
                for n in &nodes {
                    let mut n = n.clone();
                    n.index = Some(i + 1);
                    out.push(n);
                }
            }
            return Some(out);
        }
        Some(nodes)
    }

    /// Una fila de hermanos; devuelve cuántos `^` quedan por subir.
    fn seq(&mut self) -> Option<(Vec<Node>, usize)> {
        // Con «((((…» muy anidado, no se sigue (se desbordaría la pila).
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let r = self.seq_in();
        self.depth -= 1;
        r
    }

    fn seq_in(&mut self) -> Option<(Vec<Node>, usize)> {
        let mut nodes: Vec<Node> = Vec::new();
        loop {
            let item = self.item()?;
            let at = nodes.len();
            nodes.extend(item);
            match self.peek() {
                Some('>') => {
                    self.i += 1;
                    let (kids, climb) = self.seq()?;
                    if (nodes.len() - at) * kids.iter().map(size).sum::<usize>() > MAX_NODES {
                        return None;
                    }
                    for n in &mut nodes[at..] {
                        n.children.extend(kids.iter().cloned());
                    }
                    if climb > 1 {
                        return Some((nodes, climb - 1));
                    }
                    if climb == 0 {
                        return Some((nodes, 0));
                    }
                }
                Some('+') => self.i += 1,
                Some('^') => {
                    let mut k = 0;
                    while self.peek() == Some('^') {
                        self.i += 1;
                        k += 1;
                    }
                    return Some((nodes, k));
                }
                _ => return Some((nodes, 0)),
            }
        }
    }
}

fn number(s: &str, idx: Option<usize>) -> String {
    match idx {
        Some(i) if s.contains('$') => {
            // `$$` rellena con ceros.
            let mut out = String::new();
            let mut chars = s.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '$' {
                    let mut w = 1;
                    while chars.peek() == Some(&'$') {
                        chars.next();
                        w += 1;
                    }
                    out.push_str(&format!("{i:0w$}"));
                } else {
                    out.push(c);
                }
            }
            out
        }
        _ => s.to_string(),
    }
}

fn implicit(parent: &str) -> &'static str {
    match parent {
        "ul" | "ol" => "li",
        "table" | "tbody" | "thead" | "tfoot" => "tr",
        "tr" => "td",
        "select" => "option",
        "em" | "span" | "a" | "b" | "i" | "strong" | "p" => "span",
        _ => "div",
    }
}

fn one_line(n: &Node, tag: &str) -> bool {
    n.children.is_empty() || (INLINE.contains(&tag) && n.children.iter().all(|c| c.children.is_empty() && INLINE.contains(&(if c.tag.is_empty() { "span" } else { c.tag.as_str() }))))
}

fn render(n: &Node, parent: &str, idx: Option<usize>, depth: usize, out: &mut String) {
    let idx = n.index.or(idx);
    let tag = if n.tag.is_empty() { implicit(parent).to_string() } else { number(&n.tag, idx) };
    let pad = "\t".repeat(depth);
    let mut open = format!("<{tag}");
    if !n.id.is_empty() {
        open += &format!(" id=\"{}\"", number(&n.id, idx));
    }
    if !n.classes.is_empty() {
        let c: Vec<String> = n.classes.iter().map(|c| number(c, idx)).collect();
        open += &format!(" class=\"{}\"", c.join(" "));
    }
    let mut attrs = n.attrs.clone();
    let defaults: &[&str] = match tag.as_str() {
        "a" => &["href"],
        "img" => &["src", "alt"],
        "link" => &["rel=stylesheet", "href"],
        "script" if attrs.is_empty() => &[],
        "input" => &["type=text"],
        "form" => &["action"],
        "label" => &["for"],
        "iframe" | "audio" | "video" => &["src"],
        _ => &[],
    };
    for d in defaults {
        let (k, v) = d.split_once('=').map(|(k, v)| (k, Some(v.to_string()))).unwrap_or((d, None));
        if !attrs.iter().any(|(a, _)| a == k) {
            attrs.push((k.to_string(), v.or(Some(String::new()))));
        }
    }
    for (k, v) in &attrs {
        match v {
            Some(v) if v.is_empty() => open += &format!(" {k}=\"{SPOT}\""),
            Some(v) => open += &format!(" {k}=\"{}\"", number(v, idx)),
            None => open += &format!(" {k}=\"{SPOT}\""),
        }
    }
    open.push('>');
    out.push_str(&pad);
    out.push_str(&open);
    if VOID.contains(&tag.as_str()) {
        out.push('\n');
        return;
    }
    let text = n.text.as_ref().map(|t| number(t, idx));
    if one_line(n, &tag) {
        match &text {
            Some(t) => out.push_str(t),
            None if n.children.is_empty() => out.push(SPOT),
            None => {}
        }
        for c in &n.children {
            let mut s = String::new();
            render(c, &tag, idx, 0, &mut s);
            out.push_str(s.trim_end_matches('\n'));
        }
        out.push_str(&format!("</{tag}>\n"));
    } else {
        out.push('\n');
        if let Some(t) = &text {
            out.push_str(&format!("{pad}\t{t}\n"));
        }
        for c in &n.children {
            render(c, &tag, idx, depth + 1, out);
        }
        out.push_str(&format!("{pad}</{tag}>\n"));
    }
}

const HTML5: &str = "<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n\t<meta charset=\"UTF-8\">\n\t<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n\t<title>$0</title>\n</head>\n<body>\n\t\n</body>\n</html>";

/// Lo más que se despliega de una abreviatura (`a*500>b*500>c*500` serían
/// 125 millones de etiquetas: se quedaría sin memoria).
const MAX_NODES: usize = 5000;

fn size(n: &Node) -> usize {
    1 + n.children.iter().map(size).sum::<usize>()
}

pub fn expand_html(abbr: &str) -> Option<String> {
    if abbr == "!" || abbr == "html:5" {
        return Some(HTML5.to_string());
    }
    let chars: Vec<char> = abbr.chars().collect();
    let first = *chars.first()?;
    if !(first.is_ascii_alphabetic() || matches!(first, '.' | '#' | '(' | '[' | '{')) {
        return None;
    }
    // Una palabra sola solo si es una etiqueta de HTML.
    let simple = chars.iter().all(|c| c.is_ascii_alphanumeric());
    if simple && !TAGS.contains(&abbr) {
        return None;
    }
    let mut p = P { s: &chars, i: 0, depth: 0 };
    let (nodes, _) = p.seq()?;
    if p.i != chars.len() {
        return None;
    }
    let mut out = String::new();
    for n in &nodes {
        render(n, "", None, 0, &mut out);
    }
    let out = out.trim_end_matches('\n');
    // El cursor, en el primer hueco; los demás se quitan.
    let out = out.replacen(SPOT, "$0", 1).replace(SPOT, "");
    Some(out)
}

pub fn expand_css(abbr: &str) -> Option<String> {
    const PROPS: &[(&str, &str)] = &[
        ("m", "margin"), ("mt", "margin-top"), ("mr", "margin-right"), ("mb", "margin-bottom"), ("ml", "margin-left"),
        ("p", "padding"), ("pt", "padding-top"), ("pr", "padding-right"), ("pb", "padding-bottom"), ("pl", "padding-left"),
        ("w", "width"), ("h", "height"), ("maw", "max-width"), ("mah", "max-height"), ("miw", "min-width"), ("mih", "min-height"),
        ("t", "top"), ("r", "right"), ("b", "bottom"), ("l", "left"), ("fz", "font-size"), ("lh", "line-height"), ("bdrs", "border-radius"),
        ("g", "gap"), ("z", "z-index"), ("op", "opacity"), ("fw", "font-weight"),
    ];
    const FIXED: &[(&str, &str)] = &[
        ("df", "display: flex;"), ("dg", "display: grid;"), ("db", "display: block;"), ("dib", "display: inline-block;"), ("di", "display: inline;"), ("dn", "display: none;"),
        ("posa", "position: absolute;"), ("posr", "position: relative;"), ("posf", "position: fixed;"), ("poss", "position: sticky;"),
        ("tac", "text-align: center;"), ("tal", "text-align: left;"), ("tar", "text-align: right;"), ("fwb", "font-weight: bold;"), ("fwn", "font-weight: normal;"),
        ("fdc", "flex-direction: column;"), ("fdr", "flex-direction: row;"), ("jcc", "justify-content: center;"), ("jcsb", "justify-content: space-between;"),
        ("aic", "align-items: center;"), ("fxw", "flex-wrap: wrap;"), ("ovh", "overflow: hidden;"), ("ova", "overflow: auto;"), ("curp", "cursor: pointer;"),
        ("bxzbb", "box-sizing: border-box;"), ("tdn", "text-decoration: none;"), ("bd", "border: 1px solid $0;"), ("bg", "background: $0;"), ("c", "color: $0;"),
    ];
    if let Some((_, v)) = FIXED.iter().find(|(k, _)| *k == abbr) {
        return Some(if v.contains("$0") { v.to_string() } else { format!("{v}$0") });
    }
    // c#f00, bg#fff
    for (k, prop) in [("c", "color"), ("bg", "background"), ("bgc", "background-color")] {
        if let Some(h) = abbr.strip_prefix(k).and_then(|r| r.strip_prefix('#')) {
            if !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(format!("{prop}: #{h};$0"));
            }
        }
    }
    // m10, p10-20, w50p, fz1.5e, z10, op.5
    let split = abbr.find(|c: char| c.is_ascii_digit() || c == '-' || c == '.')?;
    let (k, rest) = abbr.split_at(split);
    let prop = PROPS.iter().find(|(p, _)| *p == k)?.1;
    let unitless = matches!(prop, "z-index" | "opacity" | "font-weight" | "line-height");
    let mut vals = Vec::new();
    for part in rest.split('-').filter(|s| !s.is_empty()) {
        let (num, unit) = match part.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
            Some((i, _)) => (&part[..i], &part[i..]),
            None => (part, ""),
        };
        num.parse::<f32>().ok()?;
        let unit = match unit {
            "" if unitless || num == "0" => "",
            "" => "px",
            "p" => "%",
            "e" => "em",
            "r" => "rem",
            "x" => "ex",
            u => u,
        };
        vals.push(format!("{num}{unit}"));
    }
    if vals.is_empty() || vals.len() > 4 {
        return None;
    }
    Some(format!("{prop}: {};$0", vals.join(" ")))
}

/// La abreviatura que hay justo antes del cursor, en ese trozo de línea.
pub fn abbreviation(before: &str) -> &str {
    let tok = before.rsplit(char::is_whitespace).next().unwrap_or("");
    // Si va pegada a una etiqueta (`<p>ul>li`), lo de después de ella.
    match tok.rfind('<') {
        Some(lt) => match tok[lt..].find('>') {
            Some(gt) => &tok[lt + gt + 1..],
            None => "",
        },
        None => tok,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html() {
        assert_eq!(expand_html("ul>li.item$*2").unwrap(), "<ul>\n\t<li class=\"item1\">$0</li>\n\t<li class=\"item2\"></li>\n</ul>");
        assert_eq!(expand_html("a").unwrap(), "<a href=\"$0\"></a>");
        assert_eq!(expand_html("div#x>p{hola}+img").unwrap(), "<div id=\"x\">\n\t<p>hola</p>\n\t<img src=\"$0\" alt=\"\">\n</div>");
        assert_eq!(expand_html("div>p^span").unwrap(), "<div>\n\t<p>$0</p>\n</div>\n<span></span>");
        assert_eq!(expand_html(".box").unwrap(), "<div class=\"box\">$0</div>");
        assert!(expand_html("ul>li.item$*2>a").is_some());
        assert!(expand_html("hola").is_none());
        assert!(expand_html("ul>").is_none());
        assert_eq!(abbreviation("  <p>ul>li"), "ul>li");
        assert_eq!(abbreviation("x = div.a"), "div.a");
    }

    #[test]
    fn css() {
        assert_eq!(expand_css("m10").unwrap(), "margin: 10px;$0");
        assert_eq!(expand_css("p10-20").unwrap(), "padding: 10px 20px;$0");
        assert_eq!(expand_css("w50p").unwrap(), "width: 50%;$0");
        assert_eq!(expand_css("df").unwrap(), "display: flex;$0");
        assert_eq!(expand_css("c#f00").unwrap(), "color: #f00;$0");
        assert!(expand_css("hola").is_none());
    }
}

impl crate::app::App {
    /// Tab tras una abreviatura de Emmet: la expande. Devuelve si lo ha hecho.
    pub fn try_emmet(&mut self, popup: bool) -> bool {
        if !self.settings.emmet {
            return false;
        }
        let Some(doc) = self.docs.get_mut(self.active) else { return false };
        if doc.multi() || doc.selection().is_some() || doc.is_media() || doc.temp {
            return false;
        }
        let lang = self.syn.name(doc.syn.syntax).to_lowercase();
        let html = ["html", "xml", "php", "vue", "svelte", "jsx", "tsx", "astro"].iter().any(|l| lang.contains(l)) || doc.name.ends_with(".html") || doc.name.ends_with(".htm");
        let css = ["css", "scss", "sass", "less"].iter().any(|l| lang.contains(l));
        if !html && !css {
            return false;
        }
        let (line, col) = doc.buf.line_col(doc.caret);
        let text = doc.buf.line_text(line);
        let before: String = text.chars().take(col).collect();
        let abbr = abbreviation(&before).to_string();
        if abbr.is_empty() {
            return false;
        }
        // Con la lista del autocompletado abierta, una palabra sola es suya.
        if popup && !abbr.contains(['>', '+', '*', '.', '#', '[', '{', '^', '!']) {
            return false;
        }
        let out = if css { expand_css(&abbr) } else { expand_html(&abbr) };
        let Some(out) = out else { return false };
        let n = abbr.chars().count();
        let start = doc.caret - n;
        doc.set_caret(start, false);
        doc.set_caret(start + n, true);
        doc.insert_snippet(&out);
        true
    }

    /// Repite la última macro grabada sobre el documento activo.
    pub fn play_macro(&mut self, ctx: &egui::Context) {
        if self.macro_rec.is_some() {
            self.say("Primero para la grabación (Ctrl+Shift+R)", true);
            return;
        }
        if self.macro_last.is_empty() {
            self.say("No hay ninguna macro grabada (Ctrl+Shift+R graba)", true);
            return;
        }
        let page = self.page;
        let evs = self.macro_last.clone();
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        if doc.is_media() || doc.temp {
            return;
        }
        for ev in &evs {
            if let egui::Event::Key { key: egui::Key::Tab, modifiers, .. } = ev {
                let shift = modifiers.shift;
                doc.each(|d| d.tab(shift));
            } else {
                crate::editor::handle_event(doc, ev, ctx, page);
            }
        }
    }

    /// El selector de un color pulsado en el texto.
    pub fn color_picker_ui(&mut self, ctx: &egui::Context) {
        let Some((doc_id, a, b, mut color, orig, at)) = self.color_edit.clone() else { return };
        let Some(di) = self.docs.iter().position(|d| d.id == doc_id) else {
            self.color_edit = None;
            return;
        };
        let t = self.theme.clone();
        let before = color;
        let resp = egui::Area::new(egui::Id::unique("cid-color-picker")).order(egui::Order::Foreground).fixed_pos(at + egui::vec2(0.0, 12.0)).show(ctx, |ui| {
            egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(t.fg);
                ui.spacing_mut().slider_width = 240.0;
                egui::widgets::color_picker::color_picker_color32(ui, &mut color, egui::widgets::color_picker::Alpha::OnlyBlend);
            });
        });
        if color != before {
            let new = crate::decor::format_color(&orig, color);
            let d = &mut self.docs[di];
            d.replace_range(a, b, &new);
            let nb = a + new.chars().count();
            self.color_edit = Some((doc_id, a, nb, color, new, at));
        }
        let (pressed, esc, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
        let outside = pressed && pos.is_some_and(|p| !resp.response.rect.contains(p));
        if esc || (outside && pos != Some(at)) {
            self.color_edit = None;
        }
    }
}
