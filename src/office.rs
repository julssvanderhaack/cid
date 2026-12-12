//! Los documentos de Word (`.docx`), para leerlos: se pasan a HTML (títulos,
//! párrafos con negrita, cursiva y tachado, listas, tablas, imágenes y
//! enlaces) y se ven con la vista previa, de solo lectura. No se maquetan
//! como en Word (páginas, encabezados y pies, cuadros de texto…): se lee el
//! contenido.
//!
//! Un `.docx` es un zip con XML: `word/document.xml` (el texto),
//! `word/styles.xml` (qué estilo es un título), `word/numbering.xml` (qué
//! lista lleva números y cuál viñetas) y `word/_rels/document.xml.rels`
//! (adónde apuntan las imágenes y los enlaces).

use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// Un documento de texto con formato que Cid sabe leer: Word (`.docx`, y el
/// antiguo `.doc`), OpenDocument (`.odt`, de LibreOffice) y RTF.
pub fn is_word(path: &Path) -> bool {
    path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "docx" | "docm" | "dotx" | "dotm" | "doc" | "dot" | "odt" | "ott" | "fodt" | "rtf"))
}

/// Un `.docx` de verdad (los demás formatos se pasan antes a `.docx`).
fn is_docx(path: &Path) -> bool {
    path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "docx" | "docm" | "dotx" | "dotm"))
}

/// El documento como `.docx`: el mismo o, si es de otro formato, pasado a
/// `.docx` con el motor de WordCraft (`ravenrs-word`).
fn docx_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if is_docx(path) {
        return Ok(bytes);
    }
    let unreadable = || crate::i18n::tr("no es un documento que se pueda leer").into_owned();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let doc = std::panic::catch_unwind(|| match ext.as_str() {
        "doc" | "dot" => ravenrs_word::docbin::read(&bytes).map_err(|e| e.to_string()),
        _ => ravenrs_word::formats::import(&ext, &bytes).unwrap_or_else(|| Err(String::new())),
    })
    .map_err(|_| unreadable())?
    .map_err(|e| if e.is_empty() { unreadable() } else { format!("{}: {e}", unreadable()) })?;
    std::panic::catch_unwind(|| ravenrs_word::docx::write(&doc)).map_err(|_| unreadable())?.map_err(|e| e.to_string())
}

/// El documento como fichero `.docx` (los que no lo son, en la caché).
fn as_docx(path: &Path) -> Result<PathBuf, String> {
    if is_docx(path) {
        return Ok(path.to_path_buf());
    }
    let bytes = docx_bytes(path)?;
    let dir = media_dir(path);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join("documento.docx");
    std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
    Ok(out)
}

/// El documento maquetado en páginas, como un PDF en la caché (con
/// `docxide-pdf`, que reparte el texto en páginas como Word). Si el
/// documento no ha cambiado, se usa el de la otra vez.
pub fn to_pdf(path: &Path) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (meta.len(), meta.modified().ok(), env!("CARGO_PKG_VERSION")).hash(&mut h);
    let dir = media_dir(path).join("paginas");
    let out = dir.join(format!("{:016x}.pdf", h.finish()));
    if out.exists() {
        return Ok(out);
    }
    let docx = docx_bytes(path)?;
    let opts = docxide_pdf::ConvertOptions::new().compression(docxide_pdf::Compression::Fast);
    let conv = std::panic::catch_unwind(|| docxide_pdf::convert(&docx, &opts))
        .map_err(|_| crate::i18n::tr("no se pudo repartir en páginas").into_owned())?
        .map_err(|e| format!("{}: {e}", crate::i18n::tr("no se pudo repartir en páginas")))?;
    // Las de antes de este documento ya no sirven.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = out.with_extension("tmp");
    std::fs::write(&tmp, conv.pdf).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// [`to_pdf`] en otro hilo.
pub fn start_pages(path: &Path, ctx: &egui::Context) -> std::sync::mpsc::Receiver<Result<PathBuf, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (p, c) = (path.to_path_buf(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(to_pdf(&p));
        c.request_repaint();
    });
    rx
}

/// Lo que se ha leído de un `.docx`: el HTML (con su título, si lo tiene).
pub struct Word {
    pub html: String,
}

/// Dónde se dejan las imágenes de un documento (las lee la vista previa del disco).
fn media_dir(path: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    let base = crate::sys::cache_base().unwrap_or_else(std::env::temp_dir);
    base.join("cid").join("word").join(format!("{:016x}", h.finish()))
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// Lee un `.docx` y lo pasa a HTML.
pub fn word_to_html(path: &Path) -> Result<Word, String> {
    let file = std::fs::File::open(as_docx(path)?).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| crate::i18n::tr("no es un documento de Word (.docx) que se pueda leer").into_owned())?;
    let doc = read_entry(&mut zip, "word/document.xml").ok_or_else(|| crate::i18n::tr("no es un documento de Word (.docx) que se pueda leer").into_owned())?;
    let styles = read_entry(&mut zip, "word/styles.xml").unwrap_or_default();
    let numbering = read_entry(&mut zip, "word/numbering.xml").unwrap_or_default();
    let rels = read_entry(&mut zip, "word/_rels/document.xml.rels").unwrap_or_default();
    let title = read_entry(&mut zip, "docProps/core.xml").and_then(|c| {
        let d = Document::parse(&c).ok()?;
        let t = d.descendants().find(|n| n.tag_name().name() == "title")?.text()?.trim().to_string();
        (!t.is_empty()).then_some(t)
    });
    let mut cv = Conv::new(&styles, &numbering, &rels);
    let d = Document::parse(&doc).map_err(|e| e.to_string())?;
    if let Some(body) = d.descendants().find(|n| is(n, W, "body")) {
        cv.blocks(body);
    }
    cv.close_lists(0);
    // Las imágenes, al disco (solo las que se usan).
    if !cv.images.is_empty() {
        let dir = media_dir(path);
        let _ = std::fs::create_dir_all(&dir);
        for (inside, out) in &cv.images {
            if let Ok(mut f) = zip.by_name(inside) {
                let mut bytes = Vec::new();
                if f.read_to_end(&mut bytes).is_ok() {
                    let _ = std::fs::write(dir.join(out), bytes);
                }
            }
        }
        cv.html = cv.html.replace("cid-word-media:", &format!("{}/", dir.to_string_lossy().replace('\\', "/")));
    }
    let head = title.map(|t| format!("<head><title>{}</title></head>", esc(&t))).unwrap_or_default();
    Ok(Word { html: format!("<html>{head}<body>\n{}</body></html>\n", cv.html) })
}

fn is(n: &Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}

fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(c, ns, name))
}

fn wval(n: Node) -> Option<String> {
    n.attribute((W, "val")).map(str::to_string)
}

/// Un interruptor de formato (`<w:b/>`, `<w:b w:val="0"/>`…).
fn on(props: Option<Node>, name: &str) -> bool {
    props.and_then(|p| child(p, W, name)).is_some_and(|b| !matches!(b.attribute((W, "val")), Some("0" | "false" | "off" | "none")))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

struct Conv {
    html: String,
    /// Estilo → nivel de título (1-6; 0, el título del documento).
    heads: HashMap<String, u8>,
    /// Lista (numId) y nivel → con números.
    ordered: HashMap<(String, u32), bool>,
    /// Relación (rId) → destino.
    rels: HashMap<String, String>,
    /// Las listas abiertas: (con números).
    lists: Vec<bool>,
    /// Imágenes: (dentro del zip, nombre en el disco).
    images: Vec<(String, String)>,
}

impl Conv {
    fn new(styles: &str, numbering: &str, rels: &str) -> Self {
        let mut heads = HashMap::new();
        if let Ok(d) = Document::parse(styles) {
            for s in d.descendants().filter(|n| is(n, W, "style")) {
                let Some(id) = s.attribute((W, "styleId")) else { continue };
                let name = child(s, W, "name").and_then(wval).unwrap_or_default().to_lowercase();
                let outline = child(s, W, "pPr").and_then(|p| child(p, W, "outlineLvl")).and_then(wval).and_then(|v| v.parse::<u8>().ok());
                let level = if name == "title" {
                    Some(0)
                } else if let Some(n) = name.strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()) {
                    Some(n)
                } else {
                    outline.filter(|l| *l < 9).map(|l| l + 1)
                };
                if let Some(l) = level {
                    heads.insert(id.to_string(), l.min(6));
                }
            }
        }
        let mut ordered = HashMap::new();
        if let Ok(d) = Document::parse(numbering) {
            let mut abs: HashMap<String, HashMap<u32, bool>> = HashMap::new();
            for a in d.descendants().filter(|n| is(n, W, "abstractNum")) {
                let Some(id) = a.attribute((W, "abstractNumId")) else { continue };
                let mut lv = HashMap::new();
                for l in a.children().filter(|n| is(n, W, "lvl")) {
                    let ilvl = l.attribute((W, "ilvl")).and_then(|v| v.parse().ok()).unwrap_or(0);
                    let fmt = child(l, W, "numFmt").and_then(wval).unwrap_or_default();
                    lv.insert(ilvl, !matches!(fmt.as_str(), "bullet" | "none" | ""));
                }
                abs.insert(id.to_string(), lv);
            }
            for n in d.descendants().filter(|n| is(n, W, "num")) {
                let (Some(id), Some(a)) = (n.attribute((W, "numId")), child(n, W, "abstractNumId").and_then(wval)) else { continue };
                for (ilvl, o) in abs.get(&a).cloned().unwrap_or_default() {
                    ordered.insert((id.to_string(), ilvl), o);
                }
            }
        }
        let mut rel = HashMap::new();
        if let Ok(d) = Document::parse(rels) {
            for r in d.descendants().filter(|n| n.tag_name().name() == "Relationship") {
                if let (Some(id), Some(t)) = (r.attribute("Id"), r.attribute("Target")) {
                    rel.insert(id.to_string(), t.to_string());
                }
            }
        }
        Self { html: String::new(), heads, ordered, rels: rel, lists: vec![], images: vec![] }
    }

    /// Los párrafos, tablas… de un cuerpo (o de una celda).
    fn blocks(&mut self, n: Node) {
        for c in n.children().filter(|c| c.is_element()) {
            if is(&c, W, "p") {
                self.para(c);
            } else if is(&c, W, "tbl") {
                self.close_lists(0);
                self.table(c);
            } else if is(&c, W, "sdt") {
                if let Some(content) = child(c, W, "sdtContent") {
                    self.blocks(content);
                }
            } else if is(&c, W, "customXml") || is(&c, W, "ins") || c.tag_name().name() == "AlternateContent" {
                self.blocks(c);
            }
        }
    }

    fn close_lists(&mut self, keep: usize) {
        while self.lists.len() > keep {
            let o = self.lists.pop().unwrap_or(false);
            self.html.push_str(if o { "</li></ol>\n" } else { "</li></ul>\n" });
        }
    }

    fn para(&mut self, p: Node) {
        let props = child(p, W, "pPr");
        let style = props.and_then(|pp| child(pp, W, "pStyle")).and_then(wval).unwrap_or_default();
        let num = props.and_then(|pp| child(pp, W, "numPr")).and_then(|np| {
            let id = child(np, W, "numId").and_then(wval)?;
            let lvl = child(np, W, "ilvl").and_then(wval).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            (id != "0").then_some((id, lvl))
        });
        let mut extra = String::new();
        let body = self.inline(p, &mut extra);
        match (num, self.heads.get(&style).copied()) {
            (Some((id, lvl)), None) => {
                let ordered = self.ordered.get(&(id, lvl)).copied().unwrap_or(false);
                let depth = lvl as usize + 1;
                if self.lists.len() > depth {
                    self.close_lists(depth);
                }
                if self.lists.len() == depth {
                    if self.lists.last() != Some(&ordered) {
                        self.close_lists(depth - 1);
                    } else {
                        self.html.push_str("</li>\n");
                    }
                }
                while self.lists.len() < depth {
                    self.html.push_str(if ordered { "<ol>\n" } else { "<ul>\n" });
                    self.lists.push(ordered);
                    if self.lists.len() < depth {
                        self.html.push_str("<li>");
                    }
                }
                self.html.push_str(&format!("<li>{body}"));
            }
            (_, level) => {
                self.close_lists(0);
                match level {
                    Some(l) => {
                        let l = l.max(1);
                        self.html.push_str(&format!("<h{l}>{body}</h{l}>\n"));
                    }
                    None if body.trim().is_empty() => {}
                    None => self.html.push_str(&format!("<p>{body}</p>\n")),
                }
            }
        }
        // Lo de los cuadros de texto, detrás del párrafo.
        self.html.push_str(&extra);
    }

    /// El texto de un párrafo, con su formato. Los cuadros de texto van a `extra`.
    fn inline(&mut self, n: Node, extra: &mut String) -> String {
        let mut out = String::new();
        for c in n.children().filter(|c| c.is_element()) {
            if is(&c, W, "r") {
                out.push_str(&self.run(c, extra));
            } else if is(&c, W, "hyperlink") {
                let href = c.attribute((R, "id")).and_then(|id| self.rels.get(id).cloned()).or_else(|| c.attribute((W, "anchor")).map(|a| format!("#{a}")));
                let inner = self.inline(c, extra);
                match href {
                    Some(h) => out.push_str(&format!("<a href=\"{}\">{inner}</a>", esc(&h))),
                    None => out.push_str(&inner),
                }
            } else if is(&c, W, "ins") || is(&c, W, "smartTag") || is(&c, W, "fldSimple") || is(&c, W, "customXml") || is(&c, W, "sdt") || is(&c, W, "sdtContent") {
                out.push_str(&self.inline(c, extra));
            } else if is(&c, W, "bookmarkStart") {
                if let Some(name) = c.attribute((W, "name")).filter(|n| !n.starts_with('_')) {
                    out.push_str(&format!("<a id=\"{}\"></a>", esc(name)));
                }
            }
        }
        out
    }

    fn run(&mut self, r: Node, extra: &mut String) -> String {
        let props = child(r, W, "rPr");
        let mut text = String::new();
        for c in r.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "t" if is(&c, W, "t") => text.push_str(&esc(c.text().unwrap_or(""))),
                "tab" => text.push(' '),
                "br" | "cr" => text.push_str("<br>"),
                "noBreakHyphen" => text.push('-'),
                "sym" => {
                    if let Some(ch) = c.attribute((W, "char")).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
                        // Los de Symbol/Wingdings van en la zona privada: un punto.
                        text.push(if (0xF000..=0xF0FF).contains(&(ch as u32)) { '•' } else { ch });
                    }
                }
                "drawing" | "pict" | "object" => text.push_str(&self.drawing(c, extra)),
                "AlternateContent" => {
                    // La primera opción (la otra repite lo mismo para programas antiguos).
                    if let Some(first) = c.children().find(|x| x.is_element()) {
                        for d in first.children().filter(|x| x.is_element()) {
                            if matches!(d.tag_name().name(), "drawing" | "pict") {
                                text.push_str(&self.drawing(d, extra));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if text.is_empty() || on(props, "vanish") {
            return String::new();
        }
        if on(props, "strike") || on(props, "dstrike") {
            text = format!("<s>{text}</s>");
        }
        if on(props, "i") {
            text = format!("<i>{text}</i>");
        }
        if on(props, "b") {
            text = format!("<b>{text}</b>");
        }
        text
    }

    /// Una imagen (y el texto de los cuadros de texto, que va aparte).
    fn drawing(&mut self, d: Node, extra: &mut String) -> String {
        for tb in d.descendants().filter(|n| is(n, W, "txbxContent")) {
            let saved = std::mem::take(&mut self.html);
            self.blocks(tb);
            self.close_lists(0);
            extra.push_str(&format!("<blockquote>{}</blockquote>\n", std::mem::replace(&mut self.html, saved)));
        }
        let id = d
            .descendants()
            .find(|n| is(n, A, "blip"))
            .and_then(|b| b.attribute((R, "embed")))
            .or_else(|| d.descendants().find(|n| n.tag_name().name() == "imagedata").and_then(|i| i.attribute((R, "id"))));
        let Some(target) = id.and_then(|id| self.rels.get(id)) else { return String::new() };
        let inside = if let Some(abs) = target.strip_prefix('/') { abs.to_string() } else { format!("word/{target}") };
        let ext = Path::new(&inside).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        // Lo que no sabe pintar la vista previa (EMF, WMF…), fuera.
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp") {
            return String::new();
        }
        let out = format!("imagen-{}.{ext}", self.images.len() + 1);
        let alt = d.descendants().find(|n| n.tag_name().name() == "docPr").and_then(|p| p.attribute("descr").or(p.attribute("name"))).unwrap_or("");
        self.images.push((inside, out.clone()));
        // Detrás del párrafo, como bloque propio (así la ven igual la vista
        // previa y las notas al importar).
        extra.push_str(&format!("<p><img src=\"cid-word-media:{out}\" alt=\"{}\"></p>\n", esc(alt)));
        String::new()
    }

    fn table(&mut self, t: Node) {
        self.html.push_str("<table>\n");
        let mut first = true;
        for tr in t.children().filter(|c| is(c, W, "tr")) {
            let header = first && child(tr, W, "trPr").is_some_and(|p| on(Some(p), "tblHeader"));
            first = false;
            self.html.push_str("<tr>");
            for tc in tr.children().filter(|c| is(c, W, "tc") || is(c, W, "sdt")) {
                let tc = if is(&tc, W, "sdt") { child(tc, W, "sdtContent").and_then(|s| child(s, W, "tc")).unwrap_or(tc) } else { tc };
                // Una celda: sus párrafos, con un salto entre uno y otro.
                let mut parts = Vec::new();
                for p in tc.descendants().filter(|n| is(n, W, "p")) {
                    let mut extra = String::new();
                    let s = self.inline(p, &mut extra);
                    if !s.trim().is_empty() {
                        parts.push(s);
                    }
                }
                let tag = if header { "th" } else { "td" };
                self.html.push_str(&format!("<{tag}>{}</{tag}>", parts.join("<br>")));
            }
            self.html.push_str("</tr>\n");
        }
        self.html.push_str("</table>\n");
    }
}

/// Una línea del HTML de un Word como se lee (sin etiquetas y con `&amp;`
/// hecho `&`), con lo de `a..b` (en caracteres de la línea) en su sitio.
pub fn visible(line: &str, a: usize, b: usize) -> (String, usize, usize) {
    let chars: Vec<char> = line.chars().collect();
    let (mut out, mut na, mut nb) = (String::new(), None, None);
    let mut n = 0;
    let mut i = 0;
    while i <= chars.len() {
        if i == a && na.is_none() {
            na = Some(n);
        }
        if i == b && nb.is_none() {
            nb = Some(n);
        }
        let Some(&c) = chars.get(i) else { break };
        if c == '<' {
            let end = chars[i..].iter().position(|&x| x == '>').map_or(chars.len(), |e| i + e + 1);
            // Un salto o un párrafo nuevo, un espacio.
            if !out.ends_with(' ') && !out.is_empty() {
                let tag: String = chars[i..end].iter().collect::<String>().to_lowercase();
                if tag.starts_with("<br") || tag.starts_with("</p") || tag.starts_with("</t") || tag.starts_with("<li") {
                    out.push(' ');
                    n += 1;
                }
            }
            i = end.max(i + 1);
            continue;
        }
        if c == '&' {
            if let Some(e) = chars[i..].iter().take(10).position(|&x| x == ';') {
                let ent: String = chars[i..=i + e].iter().collect();
                let dec = crate::preview::decode_entities(&ent);
                if dec != ent {
                    out.push_str(&dec);
                    n += dec.chars().count();
                    // Lo que cae dentro de la entidad cuenta como su principio.
                    for k in i + 1..=i + e {
                        if k == a && na.is_none() {
                            na = Some(n);
                        }
                        if k == b && nb.is_none() {
                            nb = Some(n);
                        }
                    }
                    i += e + 1;
                    continue;
                }
            }
        }
        out.push(c);
        n += 1;
        i += 1;
    }
    (out, na.unwrap_or(n), nb.unwrap_or(n))
}

/// Si lo que empieza en `at` (en caracteres) cae dentro de una etiqueta o
/// de una entidad del HTML: no es texto del documento.
pub fn in_markup(line: &str, at: usize) -> bool {
    let before: Vec<char> = line.chars().take(at).collect();
    let lt = before.iter().rposition(|&c| c == '<');
    let gt = before.iter().rposition(|&c| c == '>');
    if lt.is_some() && lt > gt {
        return true;
    }
    let amp = before.iter().rposition(|&c| c == '&');
    let semi = before.iter().rposition(|&c| c == ';' || c.is_whitespace());
    amp.is_some() && amp > semi && at - amp.unwrap_or(0) < 10
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Un `.docx` mínimo, hecho a mano.
    pub fn sample(path: &Path) {
        let doc = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
<w:p><w:pPr><w:pStyle w:val="Ttulo1"/></w:pPr><w:r><w:t>Informe &amp; resumen</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Texto con </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>negrita</w:t></w:r><w:r><w:t xml:space="preserve"> y </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>cursiva</w:t></w:r><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>.</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>uno</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>dentro</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>dos</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>primero</w:t></w:r></w:p>
<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>Pieza</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Precio</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>Tornillo</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>0,05</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:hyperlink r:id="rId9"><w:r><w:t>la web</w:t></w:r></w:hyperlink><w:del><w:r><w:delText>borrado</w:delText></w:r></w:del></w:p>
</w:body></w:document>"#;
        let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Ttulo1"><w:name w:val="heading 1"/></w:style></w:styles>"#;
        let numbering = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#;
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="hyperlink" Target="https://example.com/" TargetMode="External"/></Relationships>"#;
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in [("word/document.xml", doc), ("word/styles.xml", styles), ("word/numbering.xml", numbering), ("word/_rels/document.xml.rels", rels)] {
            z.start_file(n, o).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn lee_un_docx() {
        let dir = std::env::temp_dir().join(format!("cid-docx-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("prueba.docx");
        sample(&p);
        let w = word_to_html(&p).unwrap();
        let h = &w.html;
        // En páginas: un PDF que el visor sabe leer.
        let pdf = to_pdf(&p).unwrap();
        assert!(crate::pdf::info(&pdf).unwrap().0 >= 1);
        // OpenDocument (aquí, en un solo XML): también se lee y se pone en páginas.
        let o = dir.join("prueba.fodt");
        std::fs::write(&o, r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2" office:mimetype="application/vnd.oasis.opendocument.text">
<office:body><office:text><text:h text:outline-level="1">Inventario libre</text:h><text:p>Tornillos y tuercas, en ñandú.</text:p></office:text></office:body></office:document>"#).unwrap();
        assert!(is_word(&o));
        let oh = word_to_html(&o).unwrap().html;
        assert!(oh.contains("Inventario libre") && oh.contains("ñandú"), "{oh}");
        assert!(crate::pdf::plain_text(&to_pdf(&o).unwrap()).is_ok_and(|t| t.contains("Tornillos")));
        assert!(h.contains("<h1>Informe &amp; resumen</h1>"), "{h}");
        assert!(h.contains("<p>Texto con <b>negrita</b> y <i>cursiva</i>.</p>"), "{h}");
        assert!(h.contains("<ul>\n<li>uno<ul>\n<li>dentro</li></ul>\n</li>\n<li>dos</li></ul>\n<ol>\n<li>primero</li></ol>"), "{h}");
        assert!(h.contains("<tr><th>Pieza</th><th>Precio</th></tr>") && h.contains("<td>Tornillo</td>"), "{h}");
        assert!(h.contains("<a href=\"https://example.com/\">la web</a>") && !h.contains("borrado"), "{h}");
        // Y la vista previa lo entiende.
        let blocks = crate::preview::html_blocks(h);
        assert!(matches!(blocks.first(), Some(crate::preview::Block::Heading(1, _))));
        assert!(word_to_html(&dir.join("no.docx")).is_err());
        // Importado a las notas: una página con su texto y su tabla.
        let page = crate::notes::import_page(&p, &dir.join("notas")).unwrap();
        let note = std::fs::read_to_string(page).unwrap();
        assert!(note.contains("negrita") && note.contains("Tornillo") && note.contains("dentro"), "{note}");
        // Buscar en lo que se lee, no en las etiquetas.
        let line = "<td>Tornillo &amp; tuerca</td><td>M4</td>";
        assert!(in_markup(line, 1) && !in_markup(line, 4) && in_markup(line, 14) && !in_markup(line, 19));
        assert_eq!(visible(line, 19, 25), ("Tornillo & tuerca M4 ".to_string(), 11, 17));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
