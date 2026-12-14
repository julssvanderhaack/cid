//! Imprimir y exportar. Todo pasa por un PDF: los que ya vienen en páginas
//! (un PDF, un Word, un LaTeX compilado) tal cual; lo demás lo pinta Cid en
//! HTML con el tema de impresión (el código con los números de línea y las
//! líneas largas ajustadas; Markdown, HTML, las notas y las tablas como en
//! su vista previa) y Chromium lo pasa a PDF, ya en el papel elegido. Ese
//! PDF se ve en la ventana de imprimir, va a la impresora con `lp` o se
//! guarda como PDF. La ventana está en `printdlg.rs`.

use crate::app::App;
use crate::i18n::tr;
use crate::syntax::Span;
use crate::theme::{mix, Theme};
use egui::Color32;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Export {
    Html,
    Pdf,
    Print,
    /// Solo para las notas.
    Markdown,
    /// Un PDF a otro formato (ver `pdfexport.rs`).
    FromPdf(crate::pdfexport::PdfTo),
}

impl Export {
    pub fn ext(self) -> &'static str {
        match self {
            Export::Html => "html",
            Export::Markdown => "md",
            Export::FromPdf(to) => to.ext(),
            _ => "pdf",
        }
    }
}

/// Un papel: su nombre, cómo se llama en CSS y en CUPS, y su tamaño en mm.
pub struct Paper {
    pub name: &'static str,
    css: &'static str,
    cups: &'static str,
    pub w: f32,
    pub h: f32,
}

pub const PAPERS: [Paper; 5] = [
    Paper { name: "A4", css: "A4", cups: "A4", w: 210.0, h: 297.0 },
    Paper { name: "A3", css: "A3", cups: "A3", w: 297.0, h: 420.0 },
    Paper { name: "A5", css: "A5", cups: "A5", w: 148.0, h: 210.0 },
    Paper { name: "Carta", css: "letter", cups: "Letter", w: 215.9, h: 279.4 },
    Paper { name: "Legal", css: "legal", cups: "Legal", w: 215.9, h: 355.6 },
];

pub fn paper_index(name: &str) -> usize {
    PAPERS.iter().position(|p| p.name == name).unwrap_or(0)
}

/// El tamaño de la hoja en puntos (ancho, alto), girada si es apaisada.
pub fn sheet_pt(paper: usize, landscape: bool) -> (f32, f32) {
    let p = &PAPERS[paper.min(PAPERS.len() - 1)];
    let (w, h) = (p.w / 25.4 * 72.0, p.h / 25.4 * 72.0);
    if landscape {
        (h, w)
    } else {
        (w, h)
    }
}

/// Lo que se imprime.
pub enum Content {
    /// Un PDF ya en páginas: se ajusta a la hoja.
    Fixed(PathBuf),
    /// Un Word: sus páginas (se hacen al imprimir, si no estaban).
    Word(PathBuf),
    /// Código o texto: con su coloreado, línea a línea.
    Code { text: String, spans: Vec<Vec<Span>> },
    /// Markdown o HTML, como en la vista previa.
    Blocks { blocks: Vec<crate::preview::Block>, base: PathBuf },
    /// Una nota (su HTML) y la carpeta de sus imágenes.
    Note { html: String, base: PathBuf },
    /// Una tabla: un CSV o la hoja de cálculo que se ve.
    Table { rows: Vec<Vec<crate::sheet::Cell>> },
    Image(PathBuf),
}

impl Content {
    /// Ya viene en páginas: el papel, la orientación y el tema no lo cambian.
    pub fn fixed(&self) -> bool {
        matches!(self, Content::Fixed(_) | Content::Word(_))
    }
}

/// Cómo se pinta lo que no viene en páginas.
#[derive(Clone)]
pub struct Style {
    pub paper: usize,
    pub landscape: bool,
    pub color: bool,
    pub theme: Theme,
    pub font: String,
    pub ui_font: String,
}

/// El PDF hecho para imprimir: dónde está y el tamaño de cada página (pt).
#[derive(Clone)]
pub struct Built {
    pub pdf: PathBuf,
    pub sizes: Vec<(f32, f32)>,
}

/// Lo que se va a guardar como PDF cuando se elija el nombre.
pub struct PendingPdf {
    pub pdf: PathBuf,
    /// Las páginas (desde 1); vacío, todas.
    pub pages: Vec<usize>,
    /// Hecho imagen sobre la hoja: un PDF en blanco y negro o en otro papel.
    pub raster: Option<((f32, f32), bool)>,
    /// El PDF es de paso (se borra al acabar).
    pub temp: bool,
}

/// Por dónde va un trabajo largo: lo apunta su hilo y lo lee la barra de
/// abajo. Sin apuntar nada, no se sabe (la barra se mueve de lado a lado).
#[derive(Clone, Default)]
pub struct Progress(std::sync::Arc<std::sync::atomic::AtomicU32>);

impl Progress {
    /// Hechas `done` partes de `total`.
    pub fn set(&self, done: usize, total: usize) {
        let v = if total == 0 { 0 } else { 1 + (done.min(total) * 1000 / total) as u32 };
        self.0.store(v, std::sync::atomic::Ordering::Relaxed);
    }

    /// De 0 a 1; None si no se sabe.
    pub fn get(&self) -> Option<f32> {
        match self.0.load(std::sync::atomic::Ordering::Relaxed) {
            0 => None,
            v => Some((v - 1) as f32 / 1000.0),
        }
    }
}

/// Un trabajo largo en otro hilo (exportar, imprimir): se ve en la barra de
/// abajo con su barra de progreso, y al acabar se avisa.
pub struct Work {
    pub label: String,
    pub progress: Progress,
    pub t0: std::time::Instant,
}

impl Work {
    pub fn new(label: &str) -> Self {
        Work { label: tr(label).into_owned(), progress: Progress::default(), t0: std::time::Instant::now() }
    }
}

#[derive(Default)]
pub struct Printing {
    rx: Vec<(Work, Receiver<Result<String, String>>)>,
    pub pending: Option<PendingPdf>,
    /// Los PDF que se están exportando a otro formato: lo que decir y, si
    /// es un documento, el fichero para abrirlo.
    pub exports: Vec<(Work, Receiver<Result<(String, Option<PathBuf>), String>>)>,
}

impl Printing {
    /// Lo que se está haciendo, para la barra de abajo: qué, por dónde va
    /// (None: no se sabe) y cuántos trabajos más hay.
    pub fn working(&self) -> Option<(&str, Option<f32>, usize)> {
        let mut all = self.rx.iter().map(|(w, _)| w).chain(self.exports.iter().map(|(w, _)| w));
        let first = all.next()?;
        Some((first.label.as_str(), first.progress.get(), all.count()))
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Un nombre que no pise nada: «x.pdf», «x-1.pdf»…
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let p = dir.join(format!("{stem}.{ext}"));
    if !p.exists() {
        return p;
    }
    (1..).map(|i| dir.join(format!("{stem}-{i}.{ext}"))).find(|p| !p.exists()).unwrap()
}

/// La carpeta de paso de esta ventana de Cid para imprimir.
pub fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("cid-print-{}", std::process::id()))
}

/// Markdown → HTML (para pasar las notas viejas al formato nuevo).
pub fn md_to_html(text: &str) -> String {
    let mut out = String::new();
    let opts = pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH | pulldown_cmark::Options::ENABLE_TASKLISTS;
    md_html(&mut out, pulldown_cmark::Parser::new_ext(text, opts));
    out
}

fn md_html<'a>(out: &mut String, parser: impl Iterator<Item = pulldown_cmark::Event<'a>>) {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut in_head = false;
    for ev in parser {
        match ev {
            Event::Start(t) => out.push_str(&match t {
                Tag::Paragraph => "<p>".into(),
                Tag::Heading { level, .. } => format!("<{}>", level),
                Tag::BlockQuote(_) => "<blockquote>".into(),
                Tag::CodeBlock(_) => "<pre><code>".into(),
                Tag::List(Some(n)) => format!("<ol start=\"{n}\">"),
                Tag::List(None) => "<ul>".into(),
                Tag::Item => "<li>".into(),
                Tag::Table(_) => "<table>".into(),
                Tag::TableHead => {
                    in_head = true;
                    "<thead><tr>".into()
                }
                Tag::TableRow => "<tr>".into(),
                Tag::TableCell => (if in_head { "<th>" } else { "<td>" }).into(),
                Tag::Emphasis => "<em>".into(),
                Tag::Strong => "<strong>".into(),
                Tag::Strikethrough => "<del>".into(),
                Tag::Link { dest_url, .. } => format!("<a href=\"{}\">", esc(&dest_url)),
                Tag::Image { dest_url, .. } => format!("<img src=\"{}\" alt=\"", esc(&dest_url)),
                _ => String::new(),
            }),
            Event::End(t) => out.push_str(&match t {
                TagEnd::Paragraph => "</p>\n".into(),
                TagEnd::Heading(level) => format!("</{}>\n", level),
                TagEnd::BlockQuote(_) => "</blockquote>\n".into(),
                TagEnd::CodeBlock => "</code></pre>\n".into(),
                TagEnd::List(true) => "</ol>\n".into(),
                TagEnd::List(false) => "</ul>\n".into(),
                TagEnd::Item => "</li>\n".into(),
                TagEnd::Table => "</tbody></table>\n".into(),
                TagEnd::TableHead => {
                    in_head = false;
                    "</tr></thead><tbody>".into()
                }
                TagEnd::TableRow => "</tr>".into(),
                TagEnd::TableCell => (if in_head { "</th>" } else { "</td>" }).into(),
                TagEnd::Emphasis => "</em>".into(),
                TagEnd::Strong => "</strong>".into(),
                TagEnd::Strikethrough => "</del>".into(),
                TagEnd::Link => "</a>".into(),
                TagEnd::Image => "\">".into(),
                _ => String::new(),
            }),
            Event::Text(t) => out.push_str(&esc(&t)),
            Event::Code(t) => out.push_str(&format!("<code>{}</code>", esc(&t))),
            Event::Html(t) | Event::InlineHtml(t) => out.push_str(&t),
            Event::SoftBreak => out.push('\n'),
            Event::HardBreak => out.push_str("<br>"),
            Event::Rule => out.push_str("<hr>"),
            Event::TaskListMarker(done) => out.push_str(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }
}

// ---- El HTML con el tema --------------------------------------------------------

/// Un color en gris (por su luminosidad), para imprimir en blanco y negro.
fn gray(c: Color32) -> Color32 {
    let l = (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32).round() as u8;
    Color32::from_rgb(l, l, l)
}

fn quote_font(name: &str) -> String {
    if name.trim().is_empty() {
        String::new()
    } else {
        format!("'{}',", name.replace('\'', ""))
    }
}

/// La hoja de estilo: el papel y los colores del tema.
fn css(st: &Style) -> String {
    let t = &st.theme;
    let c = |c: Color32| {
        let c = if st.color { c } else { gray(c) };
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    };
    let p = &PAPERS[st.paper.min(PAPERS.len() - 1)];
    let mono = format!("{}'JetBrains Mono','Cascadia Mono','DejaVu Sans Mono',Consolas,monospace", quote_font(&st.font));
    let sans = format!("{}'Ubuntu','Segoe UI','Noto Sans','DejaVu Sans',sans-serif", quote_font(&st.ui_font));
    let (bg, fg, muted, border) = (c(t.surface), c(t.fg), c(t.muted), c(t.border));
    let (raised, code_bg, link) = (c(t.raised), c(mix(t.surface, t.raised, 0.8)), c(t.blue));
    format!(
        "@page{{size:{size} {orient};margin:0}}\
         html{{background:{bg};-webkit-print-color-adjust:exact;print-color-adjust:exact}}\
         body{{margin:0;padding:14mm 13mm;box-decoration-break:clone;-webkit-box-decoration-break:clone;color:{fg};font-family:{sans};font-size:11pt;line-height:1.5}}\
         header{{font:600 8.5pt {sans};color:{muted};border-bottom:1px solid {border};padding-bottom:4pt;margin-bottom:10pt}}\
         a{{color:{link}}}h1,h2,h3,h4,h5,h6{{color:{fg};line-height:1.25;margin:.9em 0 .45em;break-after:avoid}}\
         h1,h2{{border-bottom:1px solid {border};padding-bottom:.25em}}h1{{font-size:2em}}h2{{font-size:1.55em}}h3{{font-size:1.3em}}h4{{font-size:1.12em}}\
         p{{margin:0 0 .7em}}pre{{background:{code_bg};padding:8pt 10pt;border-radius:4pt;font:9pt/1.45 {mono};white-space:pre-wrap;overflow-wrap:anywhere}}\
         code{{font-family:{mono};font-size:.92em;background:{raised};padding:0 2pt;border-radius:2pt}}pre code{{background:none;padding:0}}\
         blockquote{{border-left:3px solid {border};margin:0 0 .7em;padding-left:.8em;color:{muted}}}\
         hr{{border:0;border-top:1.5px solid {border}}}table{{border-collapse:collapse;margin:.4em 0 .8em}}\
         td,th{{border:1px solid {border};padding:3pt 6pt;vertical-align:top}}th{{background:{raised}}}td.num{{text-align:right}}\
         img{{max-width:100%;{img_gray}}}li{{margin:.15em 0}}.created{{color:{muted}}}\
         .code{{font:8.8pt/1.45 {mono}}}.l{{display:flex;break-inside:avoid}}\
         .n{{flex:none;width:3.6em;text-align:right;padding-right:1em;color:{muted}}}\
         .c{{flex:1;min-width:0;white-space:pre-wrap;overflow-wrap:anywhere;word-break:break-all;tab-size:4}}\
         .pic{{display:flex;align-items:center;justify-content:center;height:{pic_h}mm}}.pic img{{max-height:100%}}",
        size = p.css,
        orient = if st.landscape { "landscape" } else { "portrait" },
        img_gray = if st.color { "" } else { "filter:grayscale(1)" },
        pic_h = if st.landscape { p.w } else { p.h } - 30.0,
    )
}

fn page(title: &str, st: &Style, body: &str, base: Option<&Path>) -> String {
    let base = base.map(|b| format!("<base href=\"{}/\">", esc(&crate::sys::file_url(b)))).unwrap_or_default();
    format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\">{base}<title>{t}</title><style>{css}</style></head><body>{body}</body></html>", t = esc(title), css = css(st))
}

/// El código: cada línea con su número, y las largas siguen debajo.
fn code_html(text: &str, spans: &[Vec<Span>], st: &Style) -> String {
    let t = &st.theme;
    let color = |c: Color32| {
        let c = if st.color { c } else { gray(c) };
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    };
    let mut out = String::from("<div class=\"code\">");
    let lines: Vec<&str> = text.split('\n').collect();
    let n = if lines.len() > 1 && lines.last() == Some(&"") { lines.len() - 1 } else { lines.len() };
    for (i, line) in lines.iter().take(n).enumerate() {
        let line = line.trim_end_matches('\r');
        out.push_str(&format!("<div class=\"l\"><span class=\"n\">{}</span><span class=\"c\">", i + 1));
        let mut at = 0;
        for sp in spans.get(i).map(Vec::as_slice).unwrap_or(&[]) {
            let (a, b) = (sp.start as usize, (sp.end as usize).min(line.len()));
            if a < at || a >= b || !line.is_char_boundary(a) || !line.is_char_boundary(b) {
                continue;
            }
            out.push_str(&esc(&line[at..a]));
            let cls = sp.cls;
            let mut style = format!("color:{}", color(cls.color(t)));
            if cls.bold() {
                style.push_str(";font-weight:bold");
            }
            if cls.italic() {
                style.push_str(";font-style:italic");
            }
            out.push_str(&format!("<span style=\"{style}\">{}</span>", esc(&line[a..b])));
            at = b;
        }
        out.push_str(&esc(&line[at.min(line.len())..]));
        if line.is_empty() {
            out.push('\u{200b}');
        }
        out.push_str("</span></div>\n");
    }
    out.push_str("</div>");
    out
}

fn table_html(rows: &[Vec<crate::sheet::Cell>]) -> String {
    let mut out = String::from("<table>");
    for (i, row) in rows.iter().enumerate() {
        out.push_str("<tr>");
        for cell in row {
            let tag = if i == 0 { "th" } else { "td" };
            let class = if cell.num && i > 0 { " class=\"num\"" } else { "" };
            out.push_str(&format!("<{tag}{class}>{}</{tag}>", esc(&cell.text)));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>");
    out
}

/// El HTML de lo que se imprime, con el papel y el tema de `st`.
pub fn content_html(c: &Content, title: &str, st: &Style) -> String {
    let header = format!("<header>{}</header>", esc(title));
    match c {
        Content::Code { text, spans } => page(title, st, &format!("{header}{}", code_html(text, spans, st)), None),
        Content::Blocks { blocks, base } => page(title, st, &crate::preview::blocks_html(blocks, base), Some(base)),
        Content::Table { rows } => page(title, st, &format!("{header}{}", table_html(rows)), None),
        Content::Image(p) => page(title, st, &format!("<div class=\"pic\"><img src=\"{}\"></div>", esc(&crate::sys::file_url(p))), None),
        Content::Note { html, base } => {
            // La nota con su estilo, y el del tema encima.
            let base_tag = format!("<base href=\"{}/\">", esc(&crate::sys::file_url(base)));
            let extra = format!("<style>{}body{{max-width:none;margin:0}}h1.title{{border-color:inherit}}blockquote{{color:inherit;opacity:.75}}</style>", css(st));
            match html.find("</head>") {
                Some(i) => format!("{}{base_tag}{extra}{}", &html[..i], &html[i..]),
                None => page(title, st, html, Some(base)),
            }
        }
        Content::Fixed(_) | Content::Word(_) => String::new(),
    }
}

// ---- Chromium -------------------------------------------------------------------

/// Un navegador de la familia de Chromium: en Windows, Edge (que viene con
/// el sistema), Chrome o Brave, estén o no en el `PATH`.
fn chromium() -> Option<PathBuf> {
    if let Some(p) = ["chromium", "chromium-browser", "google-chrome-stable", "google-chrome", "brave", "chrome", "msedge"].into_iter().find_map(crate::sys::which) {
        return Some(p);
    }
    if cfg!(windows) {
        let rel = [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe", r"Chromium\Application\chrome.exe"];
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            let Some(base) = std::env::var_os(var).map(PathBuf::from) else { continue };
            if let Some(p) = rel.iter().map(|r| base.join(r)).find(|p| p.is_file()) {
                return Some(p);
            }
        }
    }
    None
}

fn html_to_pdf(html: &Path, pdf: &Path) -> Result<(), String> {
    let Some(bin) = chromium() else { return Err(tr("Hace falta Chromium (o Chrome) para hacer el PDF").into_owned()) };
    let tmp = std::env::temp_dir().join(format!("cid-print-profile-{}-{}", std::process::id(), pdf.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
    let _ = std::fs::remove_file(pdf);
    let out = crate::sys::command(&bin)
        .args(["--headless", "--disable-gpu", "--no-pdf-header-footer", "--no-first-run", "--allow-file-access-from-files"])
        .arg(format!("--user-data-dir={}", tmp.display()))
        .arg(format!("--print-to-pdf={}", pdf.display()))
        .arg(crate::sys::file_url(html))
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let _ = std::fs::remove_dir_all(&tmp);
    if pdf.exists() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("chromium").to_string())
    }
}

/// Hace el PDF de `c` (en otro hilo: Chromium tarda un poco). `n` distingue
/// los ficheros de paso de cada vez.
pub fn build(c: &Content, title: &str, st: &Style, n: u64) -> Result<Built, String> {
    let pdf = match c {
        Content::Fixed(p) => p.clone(),
        Content::Word(p) => crate::office::to_pdf(p)?,
        _ => {
            let dir = work_dir();
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let html = dir.join(format!("hoja-{n}.html"));
            let pdf = dir.join(format!("hoja-{n}.pdf"));
            std::fs::write(&html, content_html(c, title, st)).map_err(|e| e.to_string())?;
            let r = html_to_pdf(&html, &pdf);
            let _ = std::fs::remove_file(&html);
            r?;
            pdf
        }
    };
    let sizes = crate::pdf::page_transforms(&pdf)?.into_iter().map(|(w, h, _)| (w, h)).collect();
    Ok(Built { pdf, sizes })
}

// ---- Las páginas, la impresora y el PDF -----------------------------------------------

/// «1-3, 5, 8-» → las páginas (desde 1, en orden y sin repetir). Vacío: todas.
pub fn parse_range(s: &str, total: usize) -> Result<Vec<usize>, String> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case(&tr("todas")) {
        return Ok((1..=total).collect());
    }
    let bad = || format!("{} «{s}»", tr("No se entienden las páginas"));
    let mut out = Vec::new();
    for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once(['-', '–']) {
            Some((a, b)) => {
                let a = if a.trim().is_empty() { 1 } else { a.trim().parse().map_err(|_| bad())? };
                let b = if b.trim().is_empty() { total } else { b.trim().parse().map_err(|_| bad())? };
                (a, b)
            }
            None => {
                let n: usize = part.parse().map_err(|_| bad())?;
                (n, n)
            }
        };
        if a == 0 || a > b {
            return Err(bad());
        }
        out.extend((a..=b).filter(|p| *p <= total));
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        return Err(tr("Esas páginas no están en el documento").into_owned());
    }
    Ok(out)
}

/// Solo esas páginas del PDF (todas: tal cual).
fn subset(pdf: &Path, pages: &[usize]) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(pdf).map_err(|e| e.to_string())?;
    let total = crate::pdf::info(pdf).map(|(n, _)| n).unwrap_or(0);
    if pages.is_empty() || pages.len() == total && pages.iter().enumerate().all(|(i, p)| *p == i + 1) {
        return Ok(bytes);
    }
    let mut doc = lopdf::Document::load_mem(&bytes).map_err(|e| e.to_string())?;
    let drop: Vec<u32> = doc.get_pages().keys().copied().filter(|k| !pages.contains(&(*k as usize))).collect();
    doc.delete_pages(&drop);
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Las páginas hechas imagen sobre la hoja (ajustadas y centradas), en gris
/// si `gray`: lo que saldría impreso.
fn raster(pdf: &Path, pages: &[usize], sheet: (f32, f32), gray: bool) -> Result<Vec<u8>, String> {
    use lopdf::{Dictionary, Document, Object, Stream};
    const DPI: f32 = 200.0;
    let sizes = crate::pdf::page_transforms(pdf)?;
    let all: Vec<usize> = if pages.is_empty() { (1..=sizes.len()).collect() } else { pages.to_vec() };
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for n in all {
        let Some(&(pw, ph, _)) = sizes.get(n - 1) else { continue };
        let k = (sheet.0 / pw.max(1.0)).min(sheet.1 / ph.max(1.0));
        let (w, h) = (pw * k, ph * k);
        let img = crate::pdf::render_page(pdf, n, (w / 72.0 * DPI).round().max(1.0) as u32)?;
        let [iw, ih] = img.resolution();
        let mut data = Vec::with_capacity(iw * ih * 3);
        for p in img.pixels() {
            if gray {
                data.push(gray_of(*p));
            } else {
                data.extend_from_slice(&[p.r(), p.g(), p.b()]);
            }
        }
        let mut jpg = Vec::new();
        let kind = if gray { image::ExtendedColorType::L8 } else { image::ExtendedColorType::Rgb8 };
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 88).encode(&data, iw as u32, ih as u32, kind).map_err(|e| e.to_string())?;
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"XObject".to_vec()));
        d.set("Subtype", Object::Name(b"Image".to_vec()));
        d.set("Width", Object::Integer(iw as i64));
        d.set("Height", Object::Integer(ih as i64));
        d.set("ColorSpace", Object::Name(if gray { b"DeviceGray".to_vec() } else { b"DeviceRGB".to_vec() }));
        d.set("BitsPerComponent", Object::Integer(8));
        d.set("Filter", Object::Name(b"DCTDecode".to_vec()));
        let im = doc.add_object(Object::Stream(Stream::new(d, jpg)));
        let (x, y) = ((sheet.0 - w) * 0.5, (sheet.1 - h) * 0.5);
        let content = doc.add_object(Object::Stream(Stream::new(Dictionary::new(), format!("q {w:.3} 0 0 {h:.3} {x:.3} {y:.3} cm /Im0 Do Q").into_bytes())));
        let mut xo = Dictionary::new();
        xo.set("Im0", Object::Reference(im));
        let mut res = Dictionary::new();
        res.set("XObject", Object::Dictionary(xo));
        let mut pg = Dictionary::new();
        pg.set("Type", Object::Name(b"Page".to_vec()));
        pg.set("Parent", Object::Reference(pages_id));
        pg.set("MediaBox", Object::Array(vec![0.into(), 0.into(), Object::Real(sheet.0 as f64), Object::Real(sheet.1 as f64)]));
        pg.set("Resources", Object::Dictionary(res));
        pg.set("Contents", Object::Reference(content));
        kids.push(Object::Reference(doc.add_object(Object::Dictionary(pg))));
    }
    let mut pd = Dictionary::new();
    pd.set("Type", Object::Name(b"Pages".to_vec()));
    pd.set("Count", Object::Integer(kids.len() as i64));
    pd.set("Kids", Object::Array(kids));
    doc.objects.insert(pages_id, Object::Dictionary(pd));
    let mut cat = Dictionary::new();
    cat.set("Type", Object::Name(b"Catalog".to_vec()));
    cat.set("Pages", Object::Reference(pages_id));
    let cat = doc.add_object(Object::Dictionary(cat));
    doc.trailer.set("Root", Object::Reference(cat));
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn gray_of(c: Color32) -> u8 {
    gray(c).r()
}

/// Escribe el PDF de `p` en `to`.
pub fn write_pdf(p: &PendingPdf, to: &Path) -> Result<String, String> {
    let bytes = match p.raster {
        Some((sheet, gray)) => raster(&p.pdf, &p.pages, sheet, gray)?,
        None => subset(&p.pdf, &p.pages)?,
    };
    crate::fsutil::write_atomic(to, &bytes).map_err(|e| format!("{}: {e}", to.display()))?;
    if p.temp {
        let _ = std::fs::remove_file(&p.pdf);
        let _ = std::fs::remove_dir(work_dir());
    }
    Ok(format!("{} {}", tr("PDF en"), crate::chrome::short_path(&to.to_string_lossy())))
}

/// Lo elegido en la ventana para la impresora.
pub struct Job {
    pub printer: String,
    pub copies: u32,
    pub pages: Vec<usize>,
    pub paper: usize,
    pub landscape: bool,
    /// 0 una cara, 1 por el borde largo, 2 por el corto.
    pub duplex: u8,
    pub color: bool,
    /// Ya viene en páginas: se ajusta a la hoja.
    pub fit: bool,
}

/// Las impresoras (con `lpstat`, o en Windows las del sistema) y la de por defecto.
pub fn printers() -> (Vec<String>, Option<String>) {
    #[cfg(not(windows))]
    {
        let run = |args: &[&str]| {
            Command::new("lpstat").args(args).env("LC_ALL", "C").output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
        };
        let list: Vec<String> = run(&["-e"]).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        let def = run(&["-d"]).lines().find_map(|l| l.split_once(": ").map(|(_, n)| n.trim().to_string())).filter(|n| list.contains(n));
        (list, def)
    }
    #[cfg(windows)]
    {
        let out = crate::sys::command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", "Get-CimInstance -ClassName Win32_Printer | ForEach-Object { $(if ($_.Default) {'*'} else {''}) + $_.Name }"])
            .stdin(std::process::Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut def = None;
        let list = out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| match l.strip_prefix('*') {
                Some(n) => {
                    def = Some(n.to_string());
                    n.to_string()
                }
                None => l.to_string(),
            })
            .collect();
        (list, def)
    }
}

/// Manda el PDF a la impresora con `lp` y las opciones elegidas.
#[cfg(not(windows))]
pub fn send(pdf: &Path, job: &Job) -> Result<String, String> {
    let p = &PAPERS[job.paper.min(PAPERS.len() - 1)];
    let mut lp = Command::new("lp");
    if !job.printer.is_empty() {
        lp.args(["-d", &job.printer]);
    }
    lp.args(["-n", &job.copies.max(1).to_string(), "-o", &format!("media={}", p.cups)]);
    lp.args(["-o", ["sides=one-sided", "sides=two-sided-long-edge", "sides=two-sided-short-edge"][job.duplex.min(2) as usize]]);
    if job.copies > 1 {
        lp.args(["-o", "collate=true"]);
    }
    if !job.color {
        lp.args(["-o", "print-color-mode=monochrome", "-o", "ColorModel=Gray"]);
    }
    if job.fit {
        lp.args(["-o", "fit-to-page"]);
        if job.landscape {
            lp.args(["-o", "orientation-requested=4"]);
        }
    }
    let tmp = work_dir().join(format!("imprimir-{}.pdf", crate::sys::date("%H%M%S", None)));
    std::fs::write(&tmp, subset(pdf, &job.pages)?).map_err(|e| e.to_string())?;
    let out = lp.arg("--").arg(&tmp).output().map_err(|e| format!("lp: {e}"));
    let _ = std::fs::remove_file(&tmp);
    let out = out?;
    if out.status.success() {
        Ok(format!("{} {}", tr("Enviado a la impresora:"), String::from_utf8_lossy(&out.stdout).trim()))
    } else {
        Err(format!("lp: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// En Windows no hay `lp`: se le pide imprimir al programa que tenga los
/// PDF (a la impresora elegida); si no sabe, se abre el PDF para imprimirlo
/// desde ahí. Las opciones de la hoja las pone la impresora.
#[cfg(windows)]
pub fn send(pdf: &Path, job: &Job) -> Result<String, String> {
    // El PDF se queda en la carpeta temporal: quien lo imprime lo lee después.
    let keep = std::env::temp_dir().join(format!("cid-imprimir-{}.pdf", crate::sys::date("%Y%m%d-%H%M%S", None)));
    std::fs::write(&keep, subset(pdf, &job.pages)?).map_err(|e| e.to_string())?;
    let printer = job.printer.as_str();
    let script = if printer.is_empty() { "Start-Process -FilePath $env:CID_PDF -Verb Print -ErrorAction Stop" } else { "Start-Process -FilePath $env:CID_PDF -Verb PrintTo -ArgumentList ('\"' + $env:CID_PRINTER + '\"') -ErrorAction Stop" };
    let ok = crate::sys::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CID_PDF", &keep)
        .env("CID_PRINTER", printer)
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    if ok {
        Ok(format!("{} {}", tr("Enviado a la impresora:"), if printer.is_empty() { tr("la predeterminada").into_owned() } else { printer.to_string() }))
    } else if crate::sys::open(&keep) {
        Ok(tr("PDF abierto: imprímelo desde ahí").into_owned())
    } else {
        Err(format!("{} {}", tr("No se pudo imprimir"), keep.display()))
    }
}

impl App {
    /// La ventanita para elegir la carpeta y el nombre del fichero exportado.
    pub fn export_dialog(&mut self, what: Export) {
        if matches!(what, Export::Pdf | Export::Print) {
            self.open_print(what == Export::Pdf);
            return;
        }
        if let Export::FromPdf(to) = what {
            self.pdf_export_ask(to);
            return;
        }
        let Some(d) = self.doc() else { return };
        if d.is_media() && d.note.is_none() {
            return;
        }
        let stem = d.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        // Una nota: a la carpeta del proyecto, no a la de las notas.
        let dir = d.path.as_ref().and_then(|p| p.parent()).filter(|_| d.remote.is_none() && d.note.is_none()).map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
        let ext = what.ext();
        let name = free_name(&dir, &stem, ext).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.dialog = Some(crate::dialogs::Dialog::file(crate::dialogs::FileMode::Export(what), dir, name));
    }

    /// Pedir dónde guardar el PDF preparado en la ventana de imprimir.
    pub fn ask_pdf_name(&mut self, p: PendingPdf, dir: PathBuf, stem: &str) {
        self.print.pending = Some(p);
        let name = free_name(&dir, stem, "pdf").file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.dialog = Some(crate::dialogs::Dialog::file(crate::dialogs::FileMode::Export(Export::Pdf), dir, name));
    }

    /// Imprimir en otro hilo.
    pub fn print_job(&mut self, pdf: PathBuf, temp: bool, job: Job) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = send(&pdf, &job);
            if temp {
                let _ = std::fs::remove_file(&pdf);
                let _ = std::fs::remove_dir(work_dir());
            }
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.print.rx.push((Work::new("Imprimiendo…"), rx));
        self.say("", false);
    }

    pub fn export_doc(&mut self, what: Export, to: Option<PathBuf>) {
        if let Export::FromPdf(kind) = what {
            if let Some(to) = to {
                self.pdf_export_to(kind, to);
            }
            return;
        }
        if what == Export::Pdf {
            // El PDF preparado en la ventana de imprimir.
            let (Some(p), Some(to)) = (self.print.pending.take(), to) else { return };
            let (tx, rx) = channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(write_pdf(&p, &to));
                ctx.request_repaint();
            });
            self.print.rx.push((Work::new("Haciendo el PDF…"), rx));
            self.say("", false);
            return;
        }
        if what == Export::Print {
            self.open_print(false);
            return;
        }
        let Some(d) = self.doc() else { return };
        if d.note.is_some() {
            self.export_note(what, to);
            return;
        }
        if d.is_media() {
            return;
        }
        // HTML: el mismo que se imprimiría, con el tema de impresión.
        let stem = d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let dir = d.path.as_ref().and_then(|p| p.parent()).filter(|_| d.remote.is_none()).map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
        let Ok((content, title, _, _)) = self.print_content() else { return };
        let html = content_html(&content, &title, &self.print_style(self.settings.print_paper.clone(), self.settings.print_landscape, true, &self.settings.print_theme.clone()));
        let p = to.unwrap_or_else(|| free_name(&dir, &stem, "html"));
        match std::fs::write(&p, html) {
            Ok(()) => self.say(format!("{} {}", tr("Exportado a"), crate::chrome::short_path(&p.to_string_lossy())), false),
            Err(e) => self.say(format!("{}: {e}", p.display()), true),
        }
    }

    pub fn print_style(&self, paper: String, landscape: bool, color: bool, theme: &str) -> Style {
        Style { paper: paper_index(&paper), landscape, color, theme: crate::theme::find(theme), font: self.settings.font.clone(), ui_font: self.settings.ui_font.clone() }
    }

    /// Qué se imprime de la pestaña activa: lo que es, su título, el nombre
    /// para el PDF y su carpeta.
    pub fn print_content(&mut self) -> Result<(Content, String, String, PathBuf), String> {
        let root = self.root.clone();
        let tex_pdf = self.tex.as_ref().and_then(|t| t.pdf.as_ref().map(|p| (t.src.clone(), p.path.clone())));
        let i = self.active;
        let Some(d) = self.docs.get_mut(i) else { return Err(tr("No hay nada que imprimir").into_owned()) };
        let title = d.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let mut stem = d.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let dir = d.path.as_ref().and_then(|p| p.parent()).filter(|_| d.remote.is_none() && d.note.is_none()).map(Path::to_path_buf).unwrap_or_else(|| root.clone());
        let base = d.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| root.clone());
        if let Some(nv) = &d.note {
            stem = nv.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or(stem);
            let base = nv.path.parent().map(Path::to_path_buf).unwrap_or_default();
            return Ok((Content::Note { html: crate::rich::html::page_html(&nv.page), base }, nv.page.title(), stem, dir));
        }
        if d.diff.is_some() {
            return Err(tr("Esto no se puede imprimir").into_owned());
        }
        if d.office {
            let text = d.buf.text();
            if d.buf.dirty() || d.path.is_none() {
                return Ok((Content::Blocks { blocks: crate::preview::html_blocks(&text), base }, title, stem, dir));
            }
            return Ok((Content::Word(d.path.clone().unwrap_or_default()), title, stem, dir));
        }
        if let Some(pv) = d.pdf.as_mut() {
            if pv.needs_copy() {
                // Con lo rellenado y las firmas dentro.
                let dirw = work_dir();
                std::fs::create_dir_all(&dirw).map_err(|e| e.to_string())?;
                let tmp = dirw.join(format!("rellenado-{}.pdf", d.id));
                pv.save_to(&tmp)?;
                return Ok((Content::Fixed(tmp), title, stem, dir));
            }
            return Ok((Content::Fixed(pv.path.clone()), title, stem, dir));
        }
        if let Some(img) = d.image.as_ref().and(d.path.clone()) {
            return Ok((Content::Image(img), title, stem, dir));
        }
        if let Some((name, rows)) = d.sheet.as_ref().filter(|s| !s.csv).and_then(|s| s.current()) {
            return Ok((Content::Table { rows }, format!("{title} · {name}"), stem, dir));
        }
        let text = d.buf.text();
        if d.is_csv() {
            let tab = title.to_lowercase().ends_with(".tsv") || title.to_lowercase().ends_with(".tab");
            return Ok((Content::Table { rows: crate::sheet::parse_csv(&text, tab) }, title, stem, dir));
        }
        if d.is_tex() {
            if let Some((_, pdf)) = tex_pdf.filter(|(src, pdf)| Some(src) == d.path.as_ref() && pdf.is_file()) {
                return Ok((Content::Fixed(pdf), title, stem, dir));
            }
        }
        if let Some(html) = d.previewable() {
            let blocks = if html { crate::preview::html_blocks(&text) } else { crate::preview::markdown_blocks(&text) };
            return Ok((Content::Blocks { blocks, base }, title, stem, dir));
        }
        // Código: con su coloreado.
        let mut syn = crate::syntax::DocSyntax::new(d.syn.syntax);
        syn.fp = d.syn.fp;
        let last = d.buf.len_lines().saturating_sub(1);
        syn.ensure(&self.syn, &d.buf, last, std::time::Duration::from_secs(8));
        let spans = (0..=last).map(|l| syn.spans(l).map(<[Span]>::to_vec).unwrap_or_default()).collect();
        Ok((Content::Code { text, spans }, title, stem, dir))
    }

    pub fn print_tick(&mut self) {
        let mut done = Vec::new();
        self.print.rx.retain(|(w, rx)| match rx.try_recv() {
            Ok(r) => {
                done.push((w.t0, r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (t0, r) in done {
            match r {
                Ok(m) => self.work_done(t0, m, false),
                Err(e) => self.work_done(t0, e, true),
            }
        }
        // Los PDF exportados a otro formato: el documento se abre en Cid.
        let mut exported = Vec::new();
        self.print.exports.retain(|(w, rx)| match rx.try_recv() {
            Ok(r) => {
                exported.push((w.t0, r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (t0, r) in exported {
            match r {
                Ok((m, open)) => {
                    if let Some(p) = open {
                        // Si ya estaba abierto (se ha vuelto a exportar encima), se vuelve a leer.
                        let real = crate::sys::canon(&p);
                        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(real.as_path()) && !d.dirty()) {
                            self.close_doc_pub(i);
                        }
                        self.open_path(&p);
                    }
                    self.work_done(t0, m, false);
                }
                Err(e) => self.work_done(t0, e, true),
            }
        }
    }

    /// Un trabajo largo ha acabado: se dice en la barra de abajo (un rato
    /// más que los demás avisos) y, si Cid no está delante o ha tardado, con
    /// un aviso del escritorio.
    fn work_done(&mut self, t0: std::time::Instant, msg: String, bad: bool) {
        let took = t0.elapsed().as_secs_f32();
        let focused = self.ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if self.settings.notify_tasks && (!focused || took >= 10.0) {
            let title = if bad { tr("No se ha podido terminar") } else { tr("Terminado") };
            crate::tasks::notify(&format!("Cid · {title}"), &tr(&msg));
        }
        self.say(msg, bad);
        self.note_done = !bad;
    }

    /// Una nota en HTML o en Markdown.
    fn export_note(&mut self, what: Export, to: Option<PathBuf>) {
        let Some(nv) = self.doc().and_then(|d| d.note.as_ref()) else { return };
        let mut page = nv.page.clone();
        let src = nv.path.clone();
        // Las imágenes de la nota están junto a ella: con su ruta entera, para que se vean desde otro sitio.
        let dir = src.parent().map(Path::to_path_buf).unwrap_or_default();
        for b in page.blocks.iter_mut() {
            if let crate::rich::model::Block::Image(i) = b {
                if !i.src.contains("://") && !i.src.starts_with("data:") && Path::new(&i.src).is_relative() {
                    i.src = dir.join(&i.src).to_string_lossy().into_owned();
                }
            }
        }
        let stem = src.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "nota".into());
        let p = to.unwrap_or_else(|| free_name(&self.root, &stem, what.ext()));
        let text = if what == Export::Markdown { crate::rich::html::page_markdown(&page) } else { crate::rich::html::page_html(&page) };
        match std::fs::write(&p, text) {
            Ok(()) => self.say(format!("{} {}", tr("Exportado a"), crate::chrome::short_path(&p.to_string_lossy())), false),
            Err(e) => self.say(format!("{}: {e}", p.display()), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        Style { paper: 0, landscape: false, color: true, theme: crate::theme::find("White"), font: String::new(), ui_font: String::new() }
    }

    #[test]
    fn html() {
        let syn = crate::syntax::Syntaxes::new();
        let text = "fn main() { let x = 1 < 2; }\n\nfin\n";
        let buf = crate::buffer::Buffer::new(text);
        let mut ds = crate::syntax::DocSyntax::new(syn.detect("a.rs", ""));
        ds.ensure(&syn, &buf, 3, std::time::Duration::from_secs(5));
        let spans = (0..3).map(|l| ds.spans(l).map(<[Span]>::to_vec).unwrap_or_default()).collect();
        let h = content_html(&Content::Code { text: text.into(), spans }, "a.rs", &style());
        assert!(h.contains("<span class=\"n\">1</span>") && h.contains("&lt;") && h.contains("color:#"), "{h}");
        assert!(h.contains("<span class=\"n\">3</span>") && !h.contains("<span class=\"n\">4</span>"));
        assert!(h.contains("size:A4 portrait") && h.contains("background:#ffffff"));
        let blocks = crate::preview::markdown_blocks("# Hola\n\n*x* y `c`");
        let m = content_html(&Content::Blocks { blocks, base: PathBuf::from("/tmp") }, "a.md", &Style { landscape: true, color: false, ..style() });
        assert!(m.contains("<h1>Hola</h1>") && m.contains("<em>x</em>") && m.contains("<code>c</code>") && m.contains("landscape"), "{m}");
    }

    #[test]
    fn paginas() {
        assert_eq!(parse_range("", 4).unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(parse_range("3, 1-2, 2", 9).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_range("8-", 9).unwrap(), vec![8, 9]);
        assert_eq!(parse_range("-2", 9).unwrap(), vec![1, 2]);
        assert!(parse_range("x", 9).is_err() && parse_range("5-2", 9).is_err() && parse_range("20", 9).is_err());
    }

    #[test]
    fn gris() {
        assert_eq!(gray(Color32::from_rgb(255, 255, 255)), Color32::from_rgb(255, 255, 255));
        assert!(gray(Color32::from_rgb(255, 0, 0)).r() < 100);
    }
}
