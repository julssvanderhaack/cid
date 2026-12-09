//! Imprimir y exportar: el documento a HTML (el código con colores, el
//! Markdown ya formateado) y de ahí a PDF con Chromium sin ventana; para
//! imprimir, ese PDF se manda a `lp`.

use crate::app::App;
use crate::i18n::tr;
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
}

impl Export {
    pub fn ext(self) -> &'static str {
        match self {
            Export::Html => "html",
            Export::Markdown => "md",
            _ => "pdf",
        }
    }
}

#[derive(Default)]
pub struct Printing {
    rx: Vec<Receiver<Result<String, String>>>,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Un nombre que no pise nada: «x.pdf», «x-1.pdf»…
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let p = dir.join(format!("{stem}.{ext}"));
    if !p.exists() {
        return p;
    }
    (1..).map(|i| dir.join(format!("{stem}-{i}.{ext}"))).find(|p| !p.exists()).unwrap()
}

const CSS: &str = "body{font-family:'Ubuntu','DejaVu Sans',sans-serif;margin:0;color:#1d1d1d}\
header{font:600 10pt sans-serif;color:#666;border-bottom:1px solid #ccc;padding-bottom:4pt;margin-bottom:10pt}\
pre.code{font:9pt 'JetBrains Mono','DejaVu Sans Mono',monospace;white-space:pre-wrap;word-break:break-all;margin:0}\
pre.code span.n{color:#999;display:inline-block;width:3.2em;text-align:right;margin-right:1em;user-select:none}\
.md{font-size:11pt;line-height:1.5}.md pre{background:#f4f4f4;padding:8pt;font:9pt monospace;white-space:pre-wrap}\
.md code{background:#f4f4f4;padding:0 2pt}.md table{border-collapse:collapse}.md td,.md th{border:1px solid #ccc;padding:3pt 6pt}\
@page{margin:16mm 14mm}";

/// Markdown → HTML (para pasar las notas viejas al formato nuevo).
pub fn md_to_html(text: &str) -> String {
    let mut out = String::new();
    let opts = pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH | pulldown_cmark::Options::ENABLE_TASKLISTS;
    md_html(&mut out, pulldown_cmark::Parser::new_ext(text, opts));
    out
}

/// Markdown → HTML, lo justo para imprimir.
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

/// El HTML del documento.
pub fn to_html(title: &str, text: &str, syntax: Option<&syntect::parsing::SyntaxReference>, set: &syntect::parsing::SyntaxSet, markdown: bool) -> String {
    let body = if markdown {
        let mut out = String::new();
        let opts = pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH | pulldown_cmark::Options::ENABLE_TASKLISTS;
        md_html(&mut out, pulldown_cmark::Parser::new_ext(text, opts));
        format!("<div class=\"md\">{out}</div>")
    } else {
        let themes = syntect::highlighting::ThemeSet::load_defaults();
        let theme = &themes.themes["InspiredGitHub"];
        let syn = syntax.unwrap_or_else(|| set.find_syntax_plain_text());
        let mut h = syntect::easy::HighlightLines::new(syn, theme);
        let mut out = String::from("<pre class=\"code\">");
        for (i, line) in syntect::util::LinesWithEndings::from(text).enumerate() {
            out.push_str(&format!("<span class=\"n\">{}</span>", i + 1));
            match h.highlight_line(line, set) {
                Ok(ranges) => {
                    for (style, piece) in ranges {
                        let c = style.foreground;
                        let bold = style.font_style.contains(syntect::highlighting::FontStyle::BOLD);
                        let it = style.font_style.contains(syntect::highlighting::FontStyle::ITALIC);
                        out.push_str(&format!(
                            "<span style=\"color:#{:02x}{:02x}{:02x}{}{}\">{}</span>",
                            c.r,
                            c.g,
                            c.b,
                            if bold { ";font-weight:bold" } else { "" },
                            if it { ";font-style:italic" } else { "" },
                            esc(piece)
                        ));
                    }
                }
                Err(_) => out.push_str(&esc(line)),
            }
            if !line.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str("</pre>");
        out
    };
    format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{t}</title><style>{CSS}</style></head><body><header>{t}</header>{body}</body></html>", t = esc(title))
}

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
    let tmp = std::env::temp_dir().join(format!("cid-print-profile-{}", std::process::id()));
    let out = crate::sys::command(&bin)
        .args(["--headless", "--disable-gpu", "--no-pdf-header-footer", "--no-first-run"])
        .arg(format!("--user-data-dir={}", tmp.display()))
        .arg(format!("--print-to-pdf={}", pdf.display()))
        .arg(crate::sys::file_url(html))
        .output()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let _ = std::fs::remove_dir_all(&tmp);
    if pdf.exists() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("chromium").to_string())
    }
}

/// Manda el PDF a la impresora con `lp`.
#[cfg(not(windows))]
fn send_to_printer(pdf: &Path, printer: &str) -> Result<String, String> {
    let mut lp = Command::new("lp");
    if !printer.is_empty() {
        lp.args(["-d", printer]);
    }
    let out = lp.arg(pdf).output().map_err(|e| format!("lp: {e}"))?;
    let _ = std::fs::remove_file(pdf);
    if out.status.success() {
        Ok(format!("{} {}", tr("Enviado a la impresora:"), String::from_utf8_lossy(&out.stdout).trim()))
    } else {
        Err(format!("lp: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// En Windows no hay `lp`: se le pide imprimir al programa que tenga los
/// PDF (a la impresora de Ajustes, o a la de siempre); si no sabe, se abre
/// el PDF para imprimirlo desde ahí.
#[cfg(windows)]
fn send_to_printer(pdf: &Path, printer: &str) -> Result<String, String> {
    // El PDF se queda en la carpeta temporal: quien lo imprime lo lee después.
    let keep = std::env::temp_dir().join(format!("cid-imprimir-{}.pdf", crate::sys::date("%Y%m%d-%H%M%S", None)));
    let pdf = if std::fs::rename(pdf, &keep).is_ok() { keep } else { pdf.to_path_buf() };
    let script = if printer.is_empty() { "Start-Process -FilePath $env:CID_PDF -Verb Print -ErrorAction Stop" } else { "Start-Process -FilePath $env:CID_PDF -Verb PrintTo -ArgumentList ('\"' + $env:CID_PRINTER + '\"') -ErrorAction Stop" };
    let ok = crate::sys::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CID_PDF", &pdf)
        .env("CID_PRINTER", printer)
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    if ok {
        Ok(format!("{} {}", tr("Enviado a la impresora:"), if printer.is_empty() { tr("la predeterminada").into_owned() } else { printer.to_string() }))
    } else if crate::sys::open(&pdf) {
        Ok(tr("PDF abierto: imprímelo desde ahí").into_owned())
    } else {
        Err(format!("{} {}", tr("No se pudo imprimir"), pdf.display()))
    }
}

impl App {
    /// La ventanita para elegir la carpeta y el nombre del fichero exportado.
    pub fn export_dialog(&mut self, what: Export) {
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

    pub fn export_doc(&mut self, what: Export, to: Option<PathBuf>) {
        let Some(d) = self.doc() else { return };
        if d.note.is_some() {
            self.export_note(what, to);
            return;
        }
        if d.is_media() {
            return;
        }
        let text = d.buf.text();
        let title = d.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let name = self.syntax_name(d);
        let markdown = name == "Markdown" || name == "MultiMarkdown";
        let stem = d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let dir = d.path.as_ref().and_then(|p| p.parent()).filter(|_| d.remote.is_none()).map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
        let syn = self.syn.set.syntaxes().get(d.syn.syntax).cloned();
        let html = to_html(&title, &text, syn.as_ref(), &self.syn.set, markdown);
        if what == Export::Html {
            let p = to.clone().unwrap_or_else(|| free_name(&dir, &stem, "html"));
            match std::fs::write(&p, html) {
                Ok(()) => self.say(format!("{} {}", tr("Exportado a"), crate::chrome::short_path(&p.to_string_lossy())), false),
                Err(e) => self.say(format!("{}: {e}", p.display()), true),
            }
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let printer = self.settings.printer.clone();
        std::thread::spawn(move || {
            let tmp = std::env::temp_dir().join(format!("cid-print-{}-{}.html", std::process::id(), stem));
            let r = (|| {
                std::fs::write(&tmp, html).map_err(|e| e.to_string())?;
                let pdf = if what == Export::Pdf { to.clone().unwrap_or_else(|| free_name(&dir, &stem, "pdf")) } else { tmp.with_extension("pdf") };
                html_to_pdf(&tmp, &pdf)?;
                if what == Export::Pdf {
                    return Ok(format!("{} {}", tr("PDF en"), crate::chrome::short_path(&pdf.to_string_lossy())));
                }
                send_to_printer(&pdf, printer.trim())
            })();
            let _ = std::fs::remove_file(&tmp);
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.print.rx.push(rx);
        self.say(if what == Export::Pdf { "Haciendo el PDF…" } else { "Preparando la impresión…" }, false);
    }

    pub fn print_tick(&mut self) {
        let mut done = Vec::new();
        self.print.rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for r in done {
            match r {
                Ok(m) => self.say(m, false),
                Err(e) => self.say(e, true),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html() {
        let set = two_face::syntax::extra_newlines();
        let syn = set.find_syntax_by_extension("rs");
        let h = to_html("a.rs", "fn main() { let x = 1 < 2; }\n", syn, &set, false);
        assert!(h.contains("<span class=\"n\">1</span>") && h.contains("&lt;") && h.contains("color:#"));
        let m = to_html("a.md", "# Hola\n\n*x*", None, &set, true);
        assert!(m.contains("<h1>Hola</h1>") && m.contains("<em>x</em>"));
    }
}

impl App {
    /// Una nota: tal como se ve (HTML o PDF) o en Markdown.
    fn export_note(&mut self, what: Export, to: Option<PathBuf>) {
        let Some(nv) = self.doc().and_then(|d| d.note.as_ref()) else { return };
        let mut page = nv.page.clone();
        let src = nv.path.clone();
        // Las imágenes de la nota están junto a ella: con su ruta entera, para que se vean desde otro sitio.
        if matches!(what, Export::Html | Export::Markdown) {
            let dir = src.parent().map(Path::to_path_buf).unwrap_or_default();
            for b in page.blocks.iter_mut() {
                if let crate::rich::model::Block::Image(i) = b {
                    if !i.src.contains("://") && !i.src.starts_with("data:") && Path::new(&i.src).is_relative() {
                        i.src = dir.join(&i.src).to_string_lossy().into_owned();
                    }
                }
            }
        }
        let stem = src.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "nota".into());
        let say_done = |app: &mut App, r: std::io::Result<()>, p: &Path| match r {
            Ok(()) => app.say(format!("{} {}", tr("Exportado a"), crate::chrome::short_path(&p.to_string_lossy())), false),
            Err(e) => app.say(format!("{}: {e}", p.display()), true),
        };
        match what {
            Export::Markdown | Export::Html => {
                let p = to.unwrap_or_else(|| free_name(&self.root, &stem, what.ext()));
                let text = if what == Export::Markdown { crate::rich::html::page_markdown(&page) } else { crate::rich::html::page_html(&page) };
                let r = std::fs::write(&p, text);
                say_done(self, r, &p);
            }
            Export::Pdf | Export::Print => {
                let html = crate::rich::html::page_html(&page);
                // Junto a la nota, para que se vean sus imágenes.
                let dir = src.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
                let root = self.root.clone();
                let printer = self.settings.printer.clone();
                let (tx, rx) = channel();
                let ctx = self.ctx.clone();
                std::thread::spawn(move || {
                    let tmp = dir.join(format!(".cid-export-{}.html", std::process::id()));
                    let r = (|| {
                        std::fs::write(&tmp, html).map_err(|e| e.to_string())?;
                        let pdf = match (&to, what) {
                            (Some(p), _) => p.clone(),
                            (None, Export::Pdf) => free_name(&root, &stem, "pdf"),
                            _ => std::env::temp_dir().join(format!("cid-print-{}-{stem}.pdf", std::process::id())),
                        };
                        let r = html_to_pdf(&tmp, &pdf);
                        let _ = std::fs::remove_file(&tmp);
                        r?;
                        if what == Export::Pdf {
                            return Ok(format!("{} {}", tr("PDF en"), crate::chrome::short_path(&pdf.to_string_lossy())));
                        }
                        send_to_printer(&pdf, printer.trim())
                    })();
                    let _ = tx.send(r);
                    ctx.request_repaint();
                });
                self.print.rx.push(rx);
                self.say(if what == Export::Pdf { "Haciendo el PDF…" } else { "Preparando la impresión…" }, false);
            }
        }
    }
}
