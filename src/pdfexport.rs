//! Exportar un PDF a otros formatos, sin subirlo a ninguna web: Word (con
//! el diseño de la página, o en texto corrido), OpenDocument, PowerPoint,
//! texto, HTML e imágenes. Lo que conserva el diseño lo hace LibreOffice
//! (su filtro de importar PDF); lo demás, Cid: lee las palabras de cada
//! página con su sitio y las junta en líneas, párrafos y títulos.

use crate::app::App;
use crate::i18n::tr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::channel;

/// A qué se exporta el PDF.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PdfTo {
    /// Word con el diseño de cada página (LibreOffice).
    WordLayout,
    /// Word con el texto corrido: párrafos y títulos que se editan bien.
    WordText,
    Odt,
    Pptx,
    Text,
    Html,
    Png,
    Jpg,
}

/// (formato, lo que dice el menú)
pub const FORMATS: &[(PdfTo, &str)] = &[
    (PdfTo::WordLayout, "Word (.docx), con el diseño de la página"),
    (PdfTo::WordText, "Word (.docx), solo el texto, corrido"),
    (PdfTo::Odt, "OpenDocument (.odt)"),
    (PdfTo::Pptx, "PowerPoint (.pptx), una diapositiva por página"),
    (PdfTo::Text, "Texto (.txt)"),
    (PdfTo::Html, "Página web (.html)"),
    (PdfTo::Png, "Imágenes PNG, una por página"),
    (PdfTo::Jpg, "Imágenes JPG, una por página"),
];

impl PdfTo {
    pub fn ext(self) -> &'static str {
        match self {
            PdfTo::WordLayout | PdfTo::WordText => "docx",
            PdfTo::Odt => "odt",
            PdfTo::Pptx => "pptx",
            PdfTo::Text => "txt",
            PdfTo::Html => "html",
            PdfTo::Png => "png",
            PdfTo::Jpg => "jpg",
        }
    }

    /// Lo hace LibreOffice.
    pub fn office(self) -> bool {
        matches!(self, PdfTo::WordLayout | PdfTo::Odt | PdfTo::Pptx)
    }

    /// Lo exportado se abre luego en Cid.
    fn opens(self) -> bool {
        matches!(self, PdfTo::WordLayout | PdfTo::WordText | PdfTo::Odt | PdfTo::Text | PdfTo::Html)
    }
}

/// Un párrafo del PDF: 0 texto, 1 y 2 títulos.
#[derive(Debug, PartialEq, Clone)]
pub struct Para {
    pub level: u8,
    pub text: String,
    /// Es lo primero de una página que no es la primera.
    pub new_page: bool,
}

/// Una línea de texto: dónde está, lo alta que es su letra y lo que dice.
#[derive(Debug, Clone)]
struct Line {
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    size: f32,
    text: String,
}

/// Las palabras de una página (en orden de lectura) → sus líneas.
fn lines(words: &[(egui::Rect, String)]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut prev: Option<egui::Rect> = None;
    for (r, s) in words {
        let same = prev.is_some_and(|p| (p.center().y - r.center().y).abs() < p.height().min(r.height()).max(1.0) * 0.6 && r.left() > p.left());
        match out.last_mut() {
            Some(l) if same => {
                l.text.push(' ');
                l.text.push_str(s);
                l.top = l.top.min(r.top());
                l.bottom = l.bottom.max(r.bottom());
                l.right = l.right.max(r.right());
                l.size = l.size.max(r.height());
            }
            _ => out.push(Line { top: r.top(), bottom: r.bottom(), left: r.left(), right: r.right(), size: r.height(), text: s.clone() }),
        }
        prev = Some(*r);
    }
    out
}

/// Las líneas de cada página → párrafos y títulos. El tamaño de letra más
/// usado es el del texto; lo bastante mayor es un título.
fn paragraphs(pages: &[Vec<Line>]) -> Vec<Para> {
    // El tamaño del texto: el que más letras lleva (en medios puntos).
    let mut count: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for l in pages.iter().flatten() {
        *count.entry((l.size * 2.0).round() as i32).or_default() += l.text.chars().count();
    }
    let body = count.into_iter().max_by_key(|&(k, n)| (n, -k)).map(|(k, _)| k as f32 / 2.0).unwrap_or(10.0).max(1.0);
    let level = |size: f32| {
        if size >= body * 1.55 {
            1
        } else if size >= body * 1.2 {
            2
        } else {
            0
        }
    };
    let mut out: Vec<Para> = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        let mut prev: Option<&Line> = None;
        // De dónde a dónde va el texto de la página: una línea que se queda
        // corta (una viñeta, el final de un párrafo) no sigue en la de abajo.
        let lo = page.iter().map(|l| l.left).fold(f32::MAX, f32::min);
        let hi = page.iter().map(|l| l.right).fold(f32::MIN, f32::max);
        for l in page {
            let text = l.text.trim();
            if text.is_empty() {
                continue;
            }
            let lv = level(l.size);
            let bullet = text.starts_with(['•', '▪', '◦', '–', '‣']) || text.starts_with("- ");
            // Sigue el párrafo de antes: la misma letra, pegada debajo y sin ser otra viñeta.
            let joins = prev.is_some_and(|p| {
                let gap = l.top - p.bottom;
                level(p.size) == lv && (p.size - l.size).abs() < body * 0.12 && gap < p.size * 0.75 && gap > -p.size * 0.5 && !bullet && l.left < p.left + body * 8.0 && p.right >= lo + (hi - lo) * 0.72
            });
            match out.last_mut() {
                Some(last) if joins => {
                    // Una palabra partida al final de la línea se vuelve a juntar.
                    let cut = last.text.ends_with('-') && text.chars().next().is_some_and(char::is_lowercase) && last.text.chars().rev().nth(1).is_some_and(char::is_alphabetic);
                    if cut {
                        last.text.pop();
                    } else {
                        last.text.push(' ');
                    }
                    last.text.push_str(text);
                }
                _ => out.push(Para { level: lv, text: text.to_string(), new_page: pi > 0 && prev.is_none() }),
            }
            prev = Some(l);
        }
    }
    out
}

/// Los párrafos de un PDF.
pub fn read(pdf: &Path, on: &dyn Fn(usize, usize)) -> Result<Vec<Para>, String> {
    let (n, _) = crate::pdf::info(pdf)?;
    let pages: Vec<Vec<Line>> = (1..=n)
        .map(|k| {
            let l = crate::pdf::page_words(pdf, k).map(|(_, _, w)| lines(&w)).unwrap_or_default();
            on(k, n);
            l
        })
        .collect();
    let paras = paragraphs(&pages);
    if paras.is_empty() {
        return Err(tr("Este PDF no tiene texto (es una imagen escaneada): expórtalo con el diseño de la página o como imágenes").into_owned());
    }
    Ok(paras)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Los párrafos como página web.
pub fn html(title: &str, paras: &[Para]) -> String {
    let mut out = format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>body{{max-width:46em;margin:2em auto;padding:0 1em;font-family:sans-serif;line-height:1.5}}</style>\n</head>\n<body>\n",
        esc(title)
    );
    for p in paras {
        let tag = ["p", "h1", "h2"][p.level.min(2) as usize];
        out.push_str(&format!("<{tag}>{}</{tag}>\n", esc(&p.text)));
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// Los párrafos como `.docx`: un Word mínimo, con sus estilos de título.
pub fn docx(paras: &[Para]) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    for p in paras {
        let style = match p.level {
            1 => "<w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>",
            2 => "<w:pPr><w:pStyle w:val=\"Heading2\"/></w:pPr>",
            _ => "",
        };
        let brk = if p.new_page { "<w:r><w:br w:type=\"page\"/></w:r>" } else { "" };
        body.push_str(&format!("<w:p>{style}{brk}<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(&p.text)));
    }
    const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let document = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1417\" w:right=\"1417\" w:bottom=\"1417\" w:left=\"1417\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>");
    let head = |id: &str, name: &str, size: u32, lvl: u8| {
        format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"320\" w:after=\"120\"/><w:outlineLvl w:val=\"{lvl}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{size}\"/></w:rPr></w:style>")
    };
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:lang w:val=\"es-ES\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}{}</w:styles>",
        head("Heading1", "heading 1", 36, 0),
        head("Heading2", "heading 2", 28, 1)
    );
    let files: [(&str, &str); 5] = [
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>"),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"),
        ("word/_rels/document.xml.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>"),
        ("word/document.xml", &document),
        ("word/styles.xml", &styles),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in files {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// LibreOffice, si está.
pub fn soffice() -> Option<PathBuf> {
    if let Some(p) = crate::sys::which("soffice").or_else(|| crate::sys::which("libreoffice")) {
        return Some(p);
    }
    let fixed: &[&str] = if cfg!(windows) {
        &["C:\\Program Files\\LibreOffice\\program\\soffice.exe", "C:\\Program Files (x86)\\LibreOffice\\program\\soffice.exe"]
    } else {
        &["/usr/bin/soffice", "/usr/local/bin/soffice", "/opt/libreoffice/program/soffice", "/var/lib/flatpak/exports/bin/org.libreoffice.LibreOffice"]
    };
    fixed.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Con LibreOffice: abre el PDF con su filtro de importar y lo guarda en el
/// otro formato. Con su propio perfil, para no chocar con uno abierto.
fn with_office(pdf: &Path, to: &Path, what: PdfTo) -> Result<(), String> {
    let Some(prog) = soffice() else { return Err(tr("Hace falta LibreOffice para conservar el diseño (con «solo el texto» no hace falta)").into_owned()) };
    let (infilter, convert) = match what {
        PdfTo::Odt => ("writer_pdf_import", "odt:writer8"),
        PdfTo::Pptx => ("impress_pdf_import", "pptx:Impress MS PowerPoint 2007 XML"),
        _ => ("writer_pdf_import", "docx:MS Word 2007 XML"),
    };
    let work = std::env::temp_dir().join(format!("cid-pdfexport-{}", std::process::id()));
    let (prof, out) = (work.join("perfil"), work.join("salida"));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // Con un nombre sencillo: el de salida lo pone LibreOffice a partir de él.
    let src = work.join("documento.pdf");
    std::fs::copy(pdf, &src).map_err(|e| e.to_string())?;
    let prof_url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, prof.to_string_lossy().replace('\\', "/"));
    let mut cmd = crate::sys::command(&prog);
    cmd.arg(format!("-env:UserInstallation={prof_url}")).args(["--headless", "--norestore"]).arg(format!("--infilter={infilter}")).args(["--convert-to", convert, "--outdir"]).arg(&out).arg(&src);
    let r = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output();
    let made = out.join(format!("documento.{}", what.ext()));
    let res = match r {
        Err(e) => Err(format!("LibreOffice: {e}")),
        Ok(_) if made.is_file() => std::fs::copy(&made, to).map(|_| ()).map_err(|e| format!("{}: {e}", to.display())),
        Ok(o) => Err(format!("{}: {}", tr("LibreOffice no ha podido convertirlo"), String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or(""))),
    };
    let _ = std::fs::remove_dir_all(&work);
    res
}

/// Cada página como imagen: «nombre-1.png», «nombre-2.png»… (o «nombre.png»
/// si solo hay una). Devuelve cuántas.
fn images(pdf: &Path, to: &Path, jpg: bool, on: &dyn Fn(usize, usize)) -> Result<usize, String> {
    const DPI: f32 = 150.0;
    let sizes = crate::pdf::page_transforms(pdf)?;
    let n = sizes.len();
    let stem = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = if jpg { "jpg" } else { "png" };
    for (k, (pw, _, _)) in sizes.iter().enumerate() {
        let img = crate::pdf::render_page(pdf, k + 1, (pw / 72.0 * DPI).round().max(1.0) as u32)?;
        let [w, h] = img.resolution();
        let file = if n == 1 { to.with_extension(ext) } else { to.with_file_name(format!("{stem}-{}.{ext}", k + 1)) };
        let mut bytes = Vec::new();
        if jpg {
            let rgb: Vec<u8> = img.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
        } else {
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b(), 255]).collect();
            use image::ImageEncoder;
            image::codecs::png::PngEncoder::new(&mut bytes).write_image(&rgba, w as u32, h as u32, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        on(k + 1, n);
    }
    Ok(n)
}

/// Exporta `pdf` a `to`. Devuelve lo que se le dice al usuario.
pub fn export(pdf: &Path, to: &Path, what: PdfTo, on: &dyn Fn(usize, usize)) -> Result<String, String> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = to.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let write = |bytes: &[u8]| std::fs::write(to, bytes).map_err(|e| format!("{}: {e}", to.display()));
    match what {
        PdfTo::WordLayout | PdfTo::Odt | PdfTo::Pptx => with_office(pdf, to, what)?,
        PdfTo::WordText => write(&docx(&read(pdf, on)?)?)?,
        PdfTo::Html => write(html(&title, &read(pdf, on)?).as_bytes())?,
        PdfTo::Text => {
            let text = crate::pdf::plain_text(pdf)?;
            if text.trim_matches(|c: char| c.is_whitespace() || c == '\u{c}').is_empty() {
                return Err(tr("Este PDF no tiene texto (es una imagen escaneada): expórtalo con el diseño de la página o como imágenes").into_owned());
            }
            write(text.replace("\n\u{c}", "\n\n").trim_end().as_bytes())?
        }
        PdfTo::Png | PdfTo::Jpg => {
            let n = images(pdf, to, what == PdfTo::Jpg, on)?;
            let dir = to.parent().map(|d| d.display().to_string()).unwrap_or_default();
            return Ok(if n == 1 { format!("{} {name}", tr("Exportado a")) } else { format!("{n} {} {dir}", tr("imágenes exportadas a")) });
        }
    }
    Ok(format!("{} {name}", tr("Exportado a")))
}

impl App {
    /// El menú de «Exportar» de un PDF.
    pub fn pdf_export_menu(&mut self, at: egui::Pos2) {
        use crate::dialogs::{Menu, MenuItem};
        let office = soffice().is_some();
        let items: Vec<MenuItem> = FORMATS
            .iter()
            .enumerate()
            .map(|(i, (what, label))| {
                let mut it = MenuItem::new(label, "", crate::app::Action::Export(crate::print::Export::FromPdf(*what))).enabled(office || !what.office());
                // Una raya entre los documentos, el texto y las imágenes.
                if i > 0 && (*what == PdfTo::Text || *what == PdfTo::Png) {
                    it = it.sep();
                }
                it
            })
            .collect();
        self.menu = Some(Menu::new(at, items));
        if !office {
            self.say("Sin LibreOffice instalado solo se exporta el texto y las imágenes", false);
        }
    }

    /// Pregunta dónde guardar lo exportado del PDF que se ve.
    pub fn pdf_export_ask(&mut self, what: PdfTo) {
        let Some(d) = self.doc().filter(|d| d.pdf.is_some() && !d.office) else {
            self.say("Abre primero un PDF", true);
            return;
        };
        let stem = d.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let dir = d.path.as_ref().and_then(|p| p.parent()).filter(|_| d.remote.is_none()).map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
        let name = format!("{stem}.{}", what.ext());
        self.dialog = Some(crate::dialogs::Dialog::file(crate::dialogs::FileMode::Export(crate::print::Export::FromPdf(what)), dir, name));
    }

    /// Exporta el PDF que se ve a `to`, en otro hilo (tarda).
    pub fn pdf_export_to(&mut self, what: PdfTo, to: PathBuf) {
        let i = self.active;
        let Some(d) = self.docs.get_mut(i) else { return };
        let id = d.id;
        let Some(pv) = d.pdf.as_mut() else { return };
        // Con lo rellenado y las firmas dentro, aunque no se haya guardado.
        let (src, temp) = if pv.needs_copy() {
            let dir = crate::print::work_dir();
            let tmp = dir.join(format!("exportar-{id}.pdf"));
            if let Err(e) = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| pv.save_to(&tmp)) {
                self.say(e, true);
                return;
            }
            (tmp, true)
        } else {
            (pv.path.clone(), false)
        };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut work = crate::print::Work::new(if what.office() { "Exportando con LibreOffice:" } else { "Exportando:" });
        work.label = format!("{} {name}", work.label);
        let progress = work.progress.clone();
        std::thread::spawn(move || {
            let on = |done: usize, total: usize| {
                progress.set(done, total);
                ctx.request_repaint();
            };
            let r = export(&src, &to, what, &on).map(|msg| (msg, what.opens().then_some(to)));
            if temp {
                let _ = std::fs::remove_file(&src);
                let _ = std::fs::remove_dir(crate::print::work_dir());
            }
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.print.exports.push((work, rx));
        self.say("", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(x: f32, y: f32, h: f32, s: &str) -> (egui::Rect, String) {
        (egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(s.len() as f32 * h * 0.5, h)), s.to_string())
    }

    #[test]
    fn lineas_parrafos_y_titulos() {
        // Un título grande, un párrafo de dos líneas (con una palabra partida) y otro aparte.
        let p1 = lines(&[
            w(50.0, 40.0, 20.0, "El"),
            w(80.0, 40.0, 20.0, "título"),
            w(50.0, 80.0, 10.0, "Primera"),
            w(100.0, 80.0, 10.0, "línea"),
            w(140.0, 80.0, 10.0, "par-"),
            w(50.0, 92.0, 10.0, "tida"),
            w(80.0, 92.0, 10.0, "aquí."),
            w(50.0, 125.0, 10.0, "Otro"),
            w(80.0, 125.0, 10.0, "párrafo."),
            w(50.0, 137.0, 10.0, "•"),
            w(60.0, 137.0, 10.0, "una"),
            w(85.0, 137.0, 10.0, "viñeta"),
        ]);
        assert_eq!(p1.len(), 5);
        assert_eq!(p1[1].text, "Primera línea par-");
        let p2 = lines(&[w(50.0, 40.0, 10.0, "Segunda"), w(100.0, 40.0, 10.0, "página.")]);
        let ps = paragraphs(&[p1, p2]);
        let got: Vec<(u8, &str, bool)> = ps.iter().map(|p| (p.level, p.text.as_str(), p.new_page)).collect();
        assert_eq!(got, [(1, "El título", false), (0, "Primera línea partida aquí.", false), (0, "Otro párrafo.", false), (0, "• una viñeta", false), (0, "Segunda página.", true)]);
    }

    #[test]
    fn word_y_web() {
        let ps = vec![Para { level: 1, text: "Título & <más>".into(), new_page: false }, Para { level: 0, text: "Texto.".into(), new_page: true }];
        let h = html("Doc", &ps);
        assert!(h.contains("<h1>Título &amp; &lt;más&gt;</h1>") && h.contains("<p>Texto.</p>"));
        let bytes = docx(&ps).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut doc = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
        assert!(doc.contains("Heading1") && doc.contains("Título &amp; &lt;más&gt;") && doc.contains("w:br w:type=\"page\""));
        assert!(zip.by_name("word/styles.xml").is_ok() && zip.by_name("[Content_Types].xml").is_ok());
    }
}
