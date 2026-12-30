//! Un fichero abierto: su texto, de dónde vino, el cursor y la selección, y
//! las órdenes de edición.

use crate::buffer::Buffer;
use crate::fault::{SaveError, SaveWhy};
use crate::syntax::{DocSyntax, Syntaxes};
use std::path::{Path, PathBuf};

pub const TAB_W: usize = 4;
/// Lo más grande que se abre: hasta donde se ha medido (docs/rendimiento-0.9.8.md).
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Desde aquí un documento es «grande»: se edita, se busca y se guarda, pero
/// sin lo que cuesta según su tamaño (el coloreado, git, el corrector…).
const BIG_BYTES: usize = 8 * 1024 * 1024;
const BIG_LINES: usize = 300_000;
const BIG_LINE: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    None,
    Type,
    Del,
    Other,
}

pub struct Doc {
    pub id: u64,
    pub buf: Buffer,
    pub path: Option<PathBuf>,
    pub name: String,
    pub crlf: bool,
    /// Solo «\r» (los Mac antiguos): se guarda igual.
    pub cr_only: bool,
    pub bom: bool,
    pub latin1: bool,
    /// UTF-16 con su marca: 0 no, 1 little endian, 2 big endian.
    pub utf16: u8,
    /// Un aviso sobre la codificación, para la barra de abajo (al abrir o guardar).
    pub enc_note: Option<String>,
    pub indent: String,
    pub caret: usize,
    pub anchor: usize,
    pub want_col: Option<usize>, // la columna (de pantalla) que ↑ ↓ mantienen
    /// Con el ajuste de línea, las columnas de cada fila de pantalla (lo pone
    /// el editor al dibujar): ↑ ↓ van por filas, no por líneas enteras.
    pub wrap_cols: Option<usize>,
    /// La etiqueta HTML que se está renombrando junto con su pareja.
    pub tag_link: Option<crate::tags::Link>,
    /// Desplazamiento, en píxeles (con millones de líneas no cabe en un f32).
    pub top: f64,
    pub left: f32,
    pub max_w: f32,
    pub syn: DocSyntax,
    pub reveal: bool, // llevar el cursor a la vista al dibujar
    pub blink: f64,   // cuándo se movió el cursor por última vez
    pub mtime: Option<std::time::SystemTime>,
    /// Los demás cursores (cursor, ancla) de la edición en varias líneas.
    pub extra: Vec<(usize, usize)>,
    /// Dónde empezó una selección en columna (línea, columna de pantalla).
    pub col_anchor: Option<(usize, usize)>,
    /// Dejar la línea del cursor en el centro de la vista (al saltar a ella).
    pub center: bool,
    /// Con el ajuste de línea: en qué fila de pantalla empieza cada línea.
    pub wrap: crate::editor::WrapMap,
    /// Las columnas que caben a lo ancho (lo pone el editor al dibujar): en
    /// ellas se parten las líneas largas, también sin el ajuste de línea.
    pub view_cols: usize,
    /// Lo que tardó la última vez en leerse o guardarse: lo que se hace solo
    /// (releer, autoguardar, la copia de la sesión) se espacia según eso.
    pub io_time: std::time::Duration,
    pub io_at: std::time::Instant,
    /// Lo que no es texto: una imagen o un PDF, que se ven en lugar del editor.
    pub image: Option<Box<crate::media::ImageView>>,
    pub pdf: Option<Box<crate::media::PdfView>>,
    /// Una hoja de cálculo (o un CSV visto como tabla con el ojo).
    pub sheet: Option<Box<crate::sheet::SheetView>>,
    /// Un documento (Word, OpenDocument…) repartido en páginas: se prepara en
    /// otro hilo y se ve con el visor de PDF (en `pdf`).
    pub pages_rx: Option<crate::job::Job<Result<PathBuf, String>>>,
    /// Las páginas apartadas mientras se lee de corrido (con el ojo, o al buscar).
    pub pages_off: Option<Box<crate::media::PdfView>>,
    /// El documento se lee de corrido, sin páginas.
    pub reading: bool,
    /// Una nota (con formato), que se edita en lugar del texto.
    pub note: Option<Box<crate::rich::NoteView>>,
    /// La vista previa de un Markdown o un HTML, si está puesta.
    pub preview: Option<Box<crate::preview::PreviewState>>,
    /// Una comparación de dos textos, que se ve en lugar del editor.
    pub diff: Option<Box<crate::diff::DiffView>>,
    /// Una pestaña de paso (una versión antigua de git...): no se guarda ni se recuerda.
    pub temp: bool,
    /// Un documento de Word, pasado a HTML: se ve siempre con la vista
    /// previa y no se guarda (sería escribir HTML encima del .docx).
    pub office: bool,
    /// Cerrar solos los paréntesis y las comillas (lo dicen los ajustes).
    pub auto_pairs: bool,
    /// Los pliegues y los marcadores.
    pub folds: crate::fold::Folds,
    /// La primera línea que tocó la última edición (para desplazar pliegues y marcadores).
    pub edit_line: usize,
    /// Zonas pulsables del editor, del último fotograma.
    pub hot: Vec<(egui::Rect, crate::decor::Hot)>,
    /// Lo de git: la versión de HEAD, los cambios y los conflictos.
    pub git: crate::gitline::DocGit,
    /// Si es la copia local de un fichero remoto: de dónde viene.
    pub remote: Option<crate::remote::RemoteFile>,
    /// La respuesta viaja con la pestaña si cambia de ventana.
    pub upload: Option<crate::remote::Upload>,
    pub format: Option<crate::tasks::FormatJob>,
    /// Por qué no se guardó, o no se subió, la última vez (si fue mal).
    pub fault: Option<Box<crate::fault::Fault>>,
    /// Ampliar la selección: de dónde se venía (cursor, ancla) y a qué se llegó.
    pub grow: Vec<((usize, usize), (usize, usize))>,
    last: Kind,
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn class(c: char) -> u8 {
    if c == '\n' {
        3
    } else if c.is_whitespace() {
        0
    } else if is_word(c) {
        1
    } else {
        2
    }
}

/// La columna de pantalla del carácter `col` de la línea (los tabuladores, a la siguiente de 4).
pub fn disp_col(text: &str, col: usize) -> usize {
    let mut d = 0;
    for (i, c) in text.chars().enumerate() {
        if i >= col {
            break;
        }
        d += if c == '\t' { TAB_W - d % TAB_W } else { 1 };
    }
    d
}

/// El carácter de la línea que está en la columna de pantalla `dcol` (el más cercano).
pub fn src_col(text: &str, dcol: usize) -> usize {
    let mut d = 0;
    for (i, c) in text.chars().enumerate() {
        let w = if c == '\t' { TAB_W - d % TAB_W } else { 1 };
        if d + w > dcol {
            return if dcol - d > w / 2 { i + 1 } else { i };
        }
        d += w;
    }
    text.chars().count()
}

fn detect_indent(rope: &ropey::Rope) -> String {
    let (mut tabs, mut two, mut four) = (0, 0, 0);
    for line in rope.lines().take(400) {
        // Solo cómo empieza: una línea puede ser larguísima.
        let line: String = line.chars().take(5).collect();
        if line.starts_with('\t') {
            tabs += 1;
        } else if line.starts_with("    ") {
            four += 1;
        } else if line.starts_with("  ") && !line.starts_with("   ") {
            two += 1;
        }
    }
    if tabs > two + four {
        "\t".into()
    } else if two > four {
        "  ".into()
    } else {
        "    ".into()
    }
}

impl Doc {
    pub fn untitled(id: u64, n: usize, syn: &Syntaxes) -> Self {
        Self::from_text(id, "", None, crate::i18n::tr(&format!("sin título {n}")).into_owned(), syn)
    }

    /// Un texto de paso, de solo lectura: una versión antigua, un parche...
    pub fn scratch(id: u64, name: &str, text: &str, syn: &Syntaxes) -> Self {
        let mut d = Self::from_text(id, text, None, name.to_string(), syn);
        d.temp = true;
        d
    }

    pub(crate) fn from_text(id: u64, text: &str, path: Option<PathBuf>, name: String, syn: &Syntaxes) -> Self {
        Self::from_rope(id, ropey::Rope::from_str(text), path, name, syn)
    }

    fn from_rope(id: u64, rope: ropey::Rope, path: Option<PathBuf>, name: String, syn: &Syntaxes) -> Self {
        let indent = detect_indent(&rope);
        let buf = Buffer::from_rope(rope);
        let syntax = DocSyntax::for_file(syn, &name, &buf.line_head(0, 1000));
        Self {
            id,
            buf,
            path,
            name,
            crlf: false,
            cr_only: false,
            bom: false,
            latin1: false,
            enc_note: None,
            utf16: 0,
            indent,
            caret: 0,
            anchor: 0,
            want_col: None,
            wrap_cols: None,
            tag_link: None,
            top: 0.0,
            left: 0.0,
            max_w: 0.0,
            syn: syntax,
            reveal: false,
            blink: 0.0,
            mtime: None,
            extra: vec![],
            col_anchor: None,
            center: false,
            wrap: Default::default(),
            view_cols: 100,
            io_time: Default::default(),
            io_at: std::time::Instant::now(),
            image: None,
            note: None,
            pdf: None,
            sheet: None,
            pages_rx: None,
            pages_off: None,
            reading: false,
            preview: None,
            diff: None,
            temp: false,
            office: false,
            auto_pairs: false,
            folds: Default::default(),
            edit_line: 0,
            hot: Vec::new(),
            git: Default::default(),
            remote: None,
            upload: None,
            format: None,
            fault: None,
            grow: Vec::new(),
            last: Kind::None,
        }
    }

    /// Una imagen o un PDF: una pestaña que solo se mira.
    pub fn media(id: u64, path: &Path, syn: &Syntaxes) -> Self {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut doc = Self::from_text(id, "", Some(path.to_path_buf()), name, syn);
        doc.syn.set_syntax(syn.plain);
        doc
    }

    pub fn dirty(&self) -> bool {
        self.buf.dirty() || self.needs_explicit_save()
    }

    /// Cambios que la copia de texto de la sesión no puede recuperar.
    pub fn needs_explicit_save(&self) -> bool {
        self.format.as_ref().is_some_and(|j| j.save)
            || self.remote.as_ref().is_some_and(|r| r.unsynced)
            || self.note.as_ref().is_some_and(|n| n.dirty)
            || self.pdf.as_ref().is_some_and(|p| p.editable && p.dirty())
    }

    /// Un documento grande (por lo que ocupa, por sus líneas o por alguna
    /// larguísima): se le quita lo que cuesta según su tamaño.
    pub fn big(&self) -> bool {
        self.buf.rope().len_bytes() > BIG_BYTES || self.buf.len_lines() > BIG_LINES || self.buf.longs().iter().any(|l| l.1 > BIG_LINE)
    }

    /// Si ya toca hacer solo algo que lee o escribe el documento entero: con
    /// uno grande, que no se vaya en eso más de la vigésima parte del tiempo.
    pub fn io_rested(&self) -> bool {
        self.io_at.elapsed() >= self.io_time * 20
    }

    fn io_done(&mut self, start: std::time::Instant) {
        self.io_time = start.elapsed();
        self.io_at = std::time::Instant::now();
    }

    pub fn shape(&self) -> crate::textio::Shape {
        crate::textio::Shape { crlf: self.crlf, cr_only: self.cr_only, bom: self.bom, latin1: self.latin1, utf16: self.utf16 }
    }

    /// Cómo se guardará. Si no es como está en el disco, queda sin guardar.
    pub fn set_shape(&mut self, s: crate::textio::Shape) {
        if s != self.shape() {
            (self.crlf, self.cr_only, self.bom, self.latin1, self.utf16) = (s.crlf, s.cr_only, s.bom, s.latin1, s.utf16);
            self.buf.mark_unsaved();
        }
    }

    /// En qué columnas se parte una línea larga y en cuántas filas; `None` si
    /// no lo es. En ella cada carácter cuenta una columna (también un
    /// tabulador): así no hay que recorrerla.
    pub fn long_rows(&self, line: usize) -> Option<(usize, usize)> {
        crate::editor::long_rows(&self.buf, line, self.view_cols)
    }

    /// La columna de pantalla del carácter `col` de una línea.
    pub fn dcol_of(&self, line: usize, col: usize) -> usize {
        if self.buf.long_len(line).is_some() { col } else { disp_col(&self.buf.line_text(line), col) }
    }

    /// El carácter de la línea que está en la columna de pantalla `dcol`.
    pub fn col_at(&self, line: usize, dcol: usize) -> usize {
        match self.buf.long_len(line) {
            Some(n) => dcol.min(n),
            None => src_col(&self.buf.line_text(line), dcol),
        }
    }

    pub fn is_media(&self) -> bool {
        self.image.is_some() || self.pdf.is_some() || self.diff.is_some() || self.note.is_some() || self.sheet.as_ref().is_some_and(|s| !s.csv)
    }

    /// El color de su pestaña: 0 código, 1 cabecera, 2 documento (PDF, HTML, Markdown, nota).
    pub fn tab_kind(&self) -> usize {
        if self.is_header() {
            return 1;
        }
        let ext = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        // Un volcado de visor_pv (.fp) tampoco es código.
        if self.pdf.is_some() || self.note.is_some() || self.office || self.sheet.is_some() || self.syn.fp || matches!(ext.as_str(), "pdf" | "html" | "htm" | "xhtml" | "md" | "markdown" | "mdown" | "mkd") {
            2
        } else {
            0
        }
    }

    /// Un documento LaTeX (su vista previa se compila).
    pub fn is_tex(&self) -> bool {
        let ext = match self.path.as_ref().and_then(|p| p.extension()) {
            Some(e) => e.to_string_lossy().to_lowercase(),
            None => self.name.rsplit('.').next().unwrap_or("").to_lowercase(),
        };
        !self.is_media() && matches!(ext.as_str(), "tex" | "ltx" | "latex")
    }

    /// Se puede ver además de leer: Markdown, HTML o LaTeX.
    pub fn can_preview(&self) -> bool {
        self.previewable().is_some() || self.is_tex() || self.is_csv()
    }

    /// Un CSV o un TSV: con el ojo se ve como tabla.
    pub fn is_csv(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.csv) || (!self.is_media() && crate::sheet::is_csv(&self.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| self.name.clone())))
    }

    /// Un fichero de cabecera (su pestaña es amarilla).
    pub fn is_header(&self) -> bool {
        // Por la ruta (las notas llevan su título como nombre) o, sin ella, por el nombre.
        let ext = match self.path.as_ref().and_then(|p| p.extension()) {
            Some(e) => e.to_string_lossy().to_lowercase(),
            None => self.name.rsplit('.').next().unwrap_or("").to_lowercase(),
        };
        self.name.contains('.') && matches!(ext.as_str(), "h" | "hh" | "hpp" | "hxx" | "h++" | "inl")
    }

    /// Markdown o HTML: se puede ver además de leer.
    pub fn previewable(&self) -> Option<bool> {
        // Un documento: en páginas o de corrido.
        if self.office {
            return Some(true);
        }
        if self.is_media() {
            return None;
        }
        // Por la ruta (las notas llevan su título como nombre) o, sin ella, por el nombre.
        let ext = match self.path.as_ref().and_then(|p| p.extension()) {
            Some(e) => e.to_string_lossy().to_lowercase(),
            None => self.name.rsplit('.').next().unwrap_or("").to_lowercase(),
        };
        if self.office {
            return Some(true);
        }
        match ext.as_str() {
            "md" | "markdown" | "mdown" | "mkd" => Some(false),
            "html" | "htm" | "xhtml" => Some(true),
            _ => None,
        }
    }

    pub fn open(id: u64, path: &Path, syn: &Syntaxes) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if crate::office::is_word(path) {
            // Word: se lee (pasado a HTML) y se ve con la vista previa.
            let w = crate::office::word_to_html(path)?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut doc = Self::from_text(id, &w.html, Some(path.to_path_buf()), name, syn);
            doc.office = true;
            doc.syn.set_syntax(syn.plain);
            doc.mtime = meta.modified().ok();
            doc.preview = Some(Box::new(crate::preview::PreviewState::new(true)));
            return Ok(doc);
        }
        if meta.len() > MAX_BYTES {
            return Err("el fichero es demasiado grande (más de 512 MB)".into());
        }
        let start = std::time::Instant::now();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fp = crate::fpdump::is_fp(&name);
        // UTF-16 con su marca (lo que guardan el Bloc de notas «Unicode», los
        // .reg, algunos registros de Windows) también se lee como texto.
        let got = if fp {
            let mut bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            crate::fpdump::clean(&mut bytes);
            crate::textio::load(|| Ok(&bytes[..]), bytes.len() as u64)?
        } else {
            crate::textio::load(|| std::fs::File::open(path), meta.len())?
        };
        let mut doc = Self::from_rope(id, got.rope, Some(path.to_path_buf()), name, syn);
        doc.crlf = got.shape.crlf;
        doc.cr_only = got.shape.cr_only;
        doc.bom = got.shape.bom;
        doc.latin1 = got.shape.latin1;
        doc.utf16 = got.shape.utf16;
        if got.repaired > 0 {
            let n = got.repaired;
            doc.enc_note = Some(crate::i18n::tr(&format!("Tenía {n} bytes que no eran UTF-8: se han leído como Windows-1252 y se guardará en UTF-8")).into_owned());
        }
        doc.indent = crate::edconf::Conf::of(path).indent(&doc.indent);
        doc.io_done(start);
        doc.mtime = meta.modified().ok();
        // Los marcadores de un volcado son sus secciones, las que reconoce fpview.
        if fp {
            doc.folds.marks = crate::fpdump::sections(&doc.buf).into_iter().map(|s| s.line).collect();
        }
        Ok(doc)
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), SaveError> {
        if self.office {
            return Err(SaveError::before(SaveWhy::ReadOnly));
        }
        let start = std::time::Instant::now();
        let mut shape = self.shape();
        // Con letras que no caben en Latin-1, en UTF-8 (UTF-16 manda sobre lo demás).
        let converted = shape.latin1 && shape.utf16 == 0 && !crate::textio::fits_latin1(self.buf.rope());
        shape.latin1 &= !converted;
        let rope = self.buf.rope();
        crate::fsutil::save_file(path, &mut |w| crate::textio::write(rope, &shape, w))?;
        if converted {
            self.enc_note = Some(crate::i18n::tr("Tenía letras que no caben en Latin-1: se ha guardado en UTF-8").into_owned());
            self.latin1 = false;
        }
        self.buf.mark_saved();
        self.buf.break_group();
        self.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        self.io_done(start);
        Ok(())
    }

    pub fn set_path(&mut self, path: PathBuf, syn: &Syntaxes) {
        self.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let first = self.buf.line_head(0, 1000);
        let s = syn.detect(&self.name, &first);
        let fp = crate::fpdump::is_fp(&self.name);
        if fp {
            if !self.syn.fp {
                self.syn.set_fp(syn.plain);
            }
        } else if s != self.syn.syntax || self.syn.fp {
            self.syn.set_syntax(s);
        }
        self.indent = crate::edconf::Conf::of(&path).indent(&self.indent);
        self.path = Some(path);
    }

    // ---- la selección ----------------------------------------------------

    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.caret != self.anchor).then(|| (self.caret.min(self.anchor), self.caret.max(self.anchor)))
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|(a, b)| self.buf.slice(a, b))
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.buf.len_chars();
        self.moved();
    }

    pub fn word_at(&self, pos: usize) -> (usize, usize) {
        let (line, _) = self.buf.line_col(pos);
        let (ls, le) = (self.buf.line_start(line), self.buf.line_end(line));
        let cls = match self.buf.char_at(pos) {
            Some(c) if pos < le => class(c),
            _ => match pos.checked_sub(1).and_then(|p| self.buf.char_at(p)) {
                Some(c) if pos > ls => class(c),
                _ => return (pos, pos),
            },
        };
        let (mut a, mut b) = (pos, pos);
        while a > ls && self.buf.char_at(a - 1).map(class) == Some(cls) {
            a -= 1;
        }
        while b < le && self.buf.char_at(b).map(class) == Some(cls) {
            b += 1;
        }
        (a, b)
    }

    pub fn select_word(&mut self, pos: usize) {
        let (a, b) = self.word_at(pos);
        self.anchor = a;
        self.caret = b;
        self.moved();
    }

    pub fn select_line(&mut self, pos: usize) {
        let line = self.buf.line_of(pos);
        self.anchor = self.buf.line_start(line);
        self.caret = if line + 1 < self.buf.len_lines() { self.buf.line_start(line + 1) } else { self.buf.line_end(line) };
        self.moved();
    }

    /// Lo que hay antes del cursor de la palabra que se está escribiendo.
    pub fn word_prefix(&self) -> (usize, String) {
        let ls = self.buf.line_start(self.buf.line_of(self.caret));
        let mut a = self.caret;
        // (en una línea larguísima, una «palabra» puede no acabar nunca)
        let ls = ls.max(a.saturating_sub(256));
        while a > ls && self.buf.char_at(a - 1).is_some_and(is_word) {
            a -= 1;
        }
        (a, self.buf.slice(a, self.caret))
    }

    // ---- moverse -----------------------------------------------------------

    fn moved(&mut self) {
        self.extra.clear();
        self.want_col = None;
        self.reveal = true;
        self.buf.break_group();
        self.last = Kind::None;
    }

    pub fn set_caret(&mut self, pos: usize, extend: bool) {
        self.caret = pos.min(self.buf.len_chars());
        if !extend {
            self.anchor = self.caret;
        }
        self.moved();
    }

    pub fn goto_line(&mut self, line: usize) {
        let line = line.min(self.buf.len_lines().saturating_sub(1));
        self.set_caret(self.buf.line_start(line), false);
    }

    fn word_left(&self, mut p: usize) -> usize {
        while p > 0 && self.buf.char_at(p - 1).map(class) == Some(0) {
            p -= 1;
        }
        if p > 0 {
            let cls = self.buf.char_at(p - 1).map(class);
            if cls == Some(3) {
                return p - 1;
            }
            while p > 0 && self.buf.char_at(p - 1).map(class) == cls {
                p -= 1;
            }
        }
        p
    }

    fn word_right(&self, mut p: usize) -> usize {
        let n = self.buf.len_chars();
        if p < n {
            let cls = self.buf.char_at(p).map(class);
            if cls == Some(3) {
                return p + 1;
            }
            while p < n && self.buf.char_at(p).map(class) == cls && cls != Some(0) {
                p += 1;
            }
        }
        while p < n && self.buf.char_at(p).map(class) == Some(0) {
            p += 1;
        }
        p
    }

    pub fn move_h(&mut self, right: bool, word: bool, extend: bool) {
        let pos = match self.selection() {
            Some((a, b)) if !extend && !word => {
                if right {
                    b
                } else {
                    a
                }
            }
            _ => {
                if word {
                    if right {
                        self.word_right(self.caret)
                    } else {
                        self.word_left(self.caret)
                    }
                } else if right {
                    (self.caret + 1).min(self.buf.len_chars())
                } else {
                    self.caret.saturating_sub(1)
                }
            }
        };
        self.set_caret(pos, extend);
    }

    pub fn move_v(&mut self, delta: isize, extend: bool) {
        if self.wrap_cols.is_some_and(|w| w > 0) || !self.buf.longs().is_empty() {
            for _ in 0..delta.unsigned_abs() {
                let before = self.caret;
                self.move_row(delta.signum(), extend);
                if self.caret == before {
                    break;
                }
            }
            return;
        }
        let (line, col) = self.buf.line_col(self.caret);
        let want = self.want_col.unwrap_or_else(|| self.dcol_of(line, col));
        let last = self.buf.len_lines() as isize - 1;
        let mut target = (line as isize + delta).clamp(0, last) as usize;
        // Lo plegado se salta.
        if !self.folds.hidden.is_empty() {
            target = self.skip_hidden(target, delta > 0);
            if self.is_hidden(target) {
                target = line;
            }
        }
        let pos = if target == line && delta < 0 && line == 0 {
            0
        } else if target == line && delta > 0 {
            self.buf.line_end(line)
        } else {
            self.buf.line_start(target) + self.col_at(target, want)
        };
        self.set_caret(pos, extend);
        self.want_col = Some(want);
    }

    /// En qué columnas se parte una línea (todas, si no se parte) y en cuántas filas.
    fn rows_of(&self, line: usize) -> (usize, usize) {
        if let Some(r) = self.long_rows(line) {
            return r;
        }
        match self.wrap_cols.filter(|w| *w > 0) {
            Some(wc) => (wc, self.dcol_of(line, self.buf.line_len(line)).div_ceil(wc).max(1)),
            None => (usize::MAX, 1),
        }
    }

    /// ↑ ↓ con el ajuste de línea (o con líneas largas): una fila de pantalla,
    /// que puede ser otro trozo de la misma línea. `want_col` es entonces la
    /// columna dentro de la fila.
    fn move_row(&mut self, delta: isize, extend: bool) {
        let (line, col) = self.buf.line_col(self.caret);
        let (wc, line_rows) = self.rows_of(line);
        let dcol = self.dcol_of(line, col);
        let k = (dcol / wc).min(line_rows - 1);
        let want = self.want_col.unwrap_or(dcol - k * wc);
        let last = self.buf.len_lines() - 1;
        let (target, row) = if delta > 0 {
            if k + 1 < line_rows {
                (line, k + 1)
            } else {
                let mut t = (line + 1).min(last);
                if !self.folds.hidden.is_empty() {
                    t = self.skip_hidden(t, true);
                    if self.is_hidden(t) {
                        t = line;
                    }
                }
                (t, 0)
            }
        } else if k > 0 {
            (line, k - 1)
        } else {
            let mut t = line.saturating_sub(1);
            if !self.folds.hidden.is_empty() {
                t = self.skip_hidden(t, false);
                if self.is_hidden(t) {
                    t = line;
                }
            }
            (t, if t == line { 0 } else { self.rows_of(t).1 - 1 })
        };
        let pos = if target == line && row == k {
            // Arriba del todo o abajo del todo.
            if delta < 0 { self.buf.line_start(line) } else { self.buf.line_end(line) }
        } else {
            // Que no se pase al trozo siguiente: el final de una fila es el
            // principio de la de abajo.
            let (wc, rows) = self.rows_of(target);
            let mut c = self.col_at(target, row * wc + want.min(wc - 1));
            if row + 1 < rows && self.dcol_of(target, c) >= (row + 1) * wc {
                c = self.col_at(target, (row + 1) * wc - 1);
            }
            self.buf.line_start(target) + c
        };
        self.set_caret(pos, extend);
        self.want_col = Some(want);
    }

    /// Inicio: primero a lo que no es espacio, y luego al principio.
    pub fn home(&mut self, extend: bool) {
        let (line, col) = self.buf.line_col(self.caret);
        let first = self.buf.line_chars(line).take_while(|c| c.is_whitespace()).count();
        let to = if col == first { 0 } else { first };
        self.set_caret(self.buf.line_start(line) + to, extend);
    }

    pub fn end(&mut self, extend: bool) {
        let line = self.buf.line_of(self.caret);
        self.set_caret(self.buf.line_end(line), extend);
    }

    // ---- editar ------------------------------------------------------------

    fn edited(&mut self) {
        self.extra.clear();
        self.want_col = None;
        self.reveal = true;
        if self.buf.touched != usize::MAX {
            self.edit_line = self.buf.touched;
            self.syn.invalidate(self.buf.touched);
            self.buf.touched = usize::MAX;
        }
    }

    fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.buf.delete(a, b);
                self.caret = a;
                self.anchor = a;
                true
            }
            None => false,
        }
    }

    /// Lo que se teclea: seguido, es un solo paso de deshacer (hasta el espacio).
    pub fn type_text(&mut self, text: &str) {
        let space = text.chars().all(|c| c.is_whitespace());
        if self.last != Kind::Type || self.selection().is_some() || space {
            self.buf.break_group();
        }
        self.delete_selection();
        self.caret = self.buf.insert(self.caret, text);
        self.anchor = self.caret;
        self.last = if space { Kind::Other } else { Kind::Type };
        self.edited();
    }

    /// Pegar u otro texto de una vez: un paso propio.
    pub fn insert_text(&mut self, text: &str) {
        self.buf.break_group();
        self.delete_selection();
        self.caret = self.buf.insert(self.caret, text);
        self.anchor = self.caret;
        self.buf.break_group();
        self.last = Kind::Other;
        self.edited();
    }

    /// Cambia [start, end) por `text`, dentro del paso de deshacer abierto.
    pub fn replace_range(&mut self, start: usize, end: usize, text: &str) {
        self.buf.delete(start, end);
        self.caret = self.buf.insert(start, text);
        self.anchor = self.caret;
        self.last = Kind::Other;
        self.edited();
    }

    pub fn backspace(&mut self, word: bool) {
        if self.last != Kind::Del {
            self.buf.break_group();
        }
        if !self.delete_selection() {
            if self.caret == 0 {
                return;
            }
            let mut from = if word { self.word_left(self.caret) } else { self.caret - 1 };
            // Una sangría de espacios se quita entera.
            if !word && self.indent != "\t" {
                let (line, col) = self.buf.line_col(self.caret);
                let n = self.indent.len();
                if col > 0 && col % n == 0 && self.buf.line_chars(line).take(col).all(|c| c == ' ') {
                    from = self.caret - n;
                }
            }
            self.buf.delete(from, self.caret);
            self.caret = from;
            self.anchor = from;
        }
        self.last = Kind::Del;
        self.edited();
    }

    pub fn delete_forward(&mut self, word: bool) {
        if self.last != Kind::Del {
            self.buf.break_group();
        }
        if !self.delete_selection() {
            let to = if word { self.word_right(self.caret) } else { (self.caret + 1).min(self.buf.len_chars()) };
            self.buf.delete(self.caret, to);
        }
        self.last = Kind::Del;
        self.edited();
    }

    /// Intro, con la sangría de la línea (y una más tras lo que abre un bloque).
    pub fn newline(&mut self) {
        self.buf.break_group();
        self.delete_selection();
        let (line, col) = self.buf.line_col(self.caret);
        let mut ins = String::from("\n");
        ins.extend(self.buf.line_chars(line).take(col).take_while(|c| *c == ' ' || *c == '\t'));
        // Lo último que hay antes del cursor, sin contar los espacios.
        let last = self.buf.rope().chars_at(self.caret).reversed().take(col).find(|c| !c.is_whitespace());
        if matches!(last, Some('{' | '[' | '(' | ':')) {
            ins.push_str(&self.indent);
        }
        self.caret = self.buf.insert(self.caret, &ins);
        self.anchor = self.caret;
        self.buf.break_group();
        self.last = Kind::Other;
        self.edited();
    }

    /// Tab y Mayús+Tab: con varias líneas elegidas las sangra o les quita una sangría.
    pub fn tab(&mut self, shift: bool) {
        let (a, b) = self.selection().unwrap_or((self.caret, self.caret));
        let (la, lb) = (self.buf.line_of(a), self.buf.line_of(b));
        if la == lb && !shift {
            let ind = if self.indent == "\t" {
                "\t".to_string()
            } else {
                let (line, col) = self.buf.line_col(a);
                let d = self.dcol_of(line, col);
                let n = self.indent.len();
                " ".repeat(n - d % n)
            };
            self.insert_text(&ind);
            return;
        }
        self.buf.break_group();
        // No cuenta la última línea si la selección acaba en su principio.
        let lb = if lb > la && b == self.buf.line_start(lb) { lb - 1 } else { lb };
        let (mut caret, mut anchor) = (self.caret, self.anchor);
        for line in (la..=lb).rev() {
            let ls = self.buf.line_start(line);
            if shift {
                let text = self.buf.line_text(line);
                let n = if text.starts_with('\t') {
                    1
                } else {
                    text.chars().take(self.indent.len().max(1)).take_while(|c| *c == ' ').count()
                };
                if n > 0 {
                    self.buf.delete(ls, ls + n);
                    let fix = |p: usize| if p > ls { p - n.min(p - ls) } else { p };
                    caret = fix(caret);
                    anchor = fix(anchor);
                }
            } else if self.buf.line_len(line) > 0 {
                let n = self.indent.chars().count();
                self.buf.insert(ls, &self.indent.clone());
                let fix = |p: usize| if p >= ls && !(p == ls && la != lb && p == a) { p + n } else { p };
                caret = fix(caret);
                anchor = fix(anchor);
            }
        }
        self.caret = caret.min(self.buf.len_chars());
        self.anchor = anchor.min(self.buf.len_chars());
        self.buf.break_group();
        self.last = Kind::Other;
        self.edited();
    }

    pub fn undo(&mut self) {
        if let Some(p) = self.buf.undo() {
            self.caret = p;
            self.anchor = p;
            self.last = Kind::None;
            self.edited();
        }
    }

    pub fn redo(&mut self) {
        if let Some(p) = self.buf.redo() {
            self.caret = p;
            self.anchor = p;
            self.last = Kind::None;
            self.edited();
        }
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor || self.extra.iter().any(|(c, a)| c != a)
    }

    /// El clic secundario dentro de cualquier fila conserva el bloque entero.
    pub fn context_caret(&mut self, pos: usize) {
        if !self.cursors().iter().any(|&(c, a)| (c.min(a)..=c.max(a)).contains(&pos)) {
            self.set_caret(pos, false);
        }
    }

    pub fn delete_selected(&mut self) {
        if !self.has_selection() {
            return;
        }
        let delete = |d: &mut Doc| {
            if d.delete_selection() {
                d.last = Kind::Other;
                d.edited();
            }
        };
        if self.multi() {
            self.each(delete);
        } else {
            self.buf.break_group();
            delete(self);
            self.buf.break_group();
        }
    }

    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_all()?;
        self.delete_selected();
        Some(text)
    }

    // ---- varios cursores ----------------------------------------------------

    pub fn multi(&self) -> bool {
        !self.extra.is_empty()
    }

    /// Todos los cursores (cursor, ancla); el primero es el principal.
    pub fn cursors(&self) -> Vec<(usize, usize)> {
        let n = self.buf.len_chars();
        let mut v = vec![(self.caret.min(n), self.anchor.min(n))];
        v.extend(self.extra.iter().map(|(c, a)| ((*c).min(n), (*a).min(n))));
        v
    }

    pub fn single_cursor(&mut self) {
        self.extra.clear();
        self.col_anchor = None;
    }

    // ---- partes de palabra y ampliar la selección ---------------------------

    /// Si entre `k - 1` y `k` empieza una parte de palabra (camelCase, snake_case).
    fn part_edge(&self, k: usize) -> bool {
        let (Some(p), Some(c)) = (k.checked_sub(1).and_then(|i| self.buf.char_at(i)), self.buf.char_at(k)) else {
            return false;
        };
        let low = |c: char| c.is_lowercase() || c.is_numeric();
        (low(p) && c.is_uppercase())
            || (p == '_' && c != '_')
            || (p.is_uppercase() && c.is_uppercase() && self.buf.char_at(k + 1).is_some_and(|n| n.is_lowercase()))
    }

    /// A dónde lleva Ctrl+Alt+← →: a la siguiente parte de la palabra.
    pub fn part_target(&self, p: usize, right: bool) -> usize {
        let n = self.buf.len_chars();
        if right {
            if !self.buf.char_at(p).is_some_and(is_word) {
                return self.word_right(p);
            }
            let mut k = p + 1;
            while k < n && self.buf.char_at(k).is_some_and(is_word) && !self.part_edge(k) {
                k += 1;
            }
            k
        } else {
            if !p.checked_sub(1).and_then(|i| self.buf.char_at(i)).is_some_and(is_word) {
                return self.word_left(p);
            }
            let mut k = p - 1;
            while k > 0 && self.buf.char_at(k - 1).is_some_and(is_word) && !self.part_edge(k) {
                k -= 1;
            }
            k
        }
    }

    pub fn move_part(&mut self, right: bool, extend: bool) {
        let pos = self.part_target(self.caret, right);
        self.set_caret(pos, extend);
        self.col_anchor = None;
    }

    /// Los trozos con sentido que contienen `a..b`: la palabra, lo de dentro de
    /// unas comillas o de unos paréntesis, la línea, el párrafo, todo.
    fn grow_candidates(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let n = self.buf.len_chars();
        let mut out = Vec::new();
        // La palabra.
        let (wa, wb) = self.word_at(a);
        if wa < wb && self.buf.char_at(wa).is_some_and(is_word) {
            out.push((wa, wb));
        }
        // Las comillas de la línea.
        let line = self.buf.line_of(a);
        let ls = self.buf.line_start(line);
        let chars: Vec<char> = self.buf.line_text(line).chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let q = chars[i];
            if q == '"' || q == '\'' || q == '`' {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != q {
                    j += if chars[j] == '\\' { 2 } else { 1 };
                }
                if j < chars.len() {
                    let (o, c) = (ls + i, ls + j);
                    out.push((o + 1, c));
                    out.push((o, c + 1));
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
        // Los paréntesis que lo rodean.
        let lo = a.saturating_sub(200_000);
        let hi = (b + 200_000).min(n);
        let closer = |o: char| match o {
            '(' => ')',
            '[' => ']',
            _ => '}',
        };
        let mut depth = 0usize;
        let mut k = a;
        while k > lo {
            k -= 1;
            match self.buf.char_at(k) {
                Some(')' | ']' | '}') => depth += 1,
                Some(o @ ('(' | '[' | '{')) => {
                    if depth > 0 {
                        depth -= 1;
                        continue;
                    }
                    // Su pareja.
                    let (mut d, mut m) = (0usize, k + 1);
                    let cl = closer(o);
                    let mut found = None;
                    while m < hi {
                        match self.buf.char_at(m) {
                            Some(c) if c == o => d += 1,
                            Some(c) if c == cl => {
                                if d == 0 {
                                    found = Some(m);
                                    break;
                                }
                                d -= 1;
                            }
                            _ => {}
                        }
                        m += 1;
                    }
                    if let Some(m) = found.filter(|&m| m >= b) {
                        let (mut x, mut y) = (k + 1, m);
                        out.push((x, y));
                        while x < y && self.buf.char_at(x).is_some_and(char::is_whitespace) {
                            x += 1;
                        }
                        while y > x && self.buf.char_at(y - 1).is_some_and(char::is_whitespace) {
                            y -= 1;
                        }
                        out.push((x, y));
                        out.push((k, m + 1));
                        break;
                    }
                }
                _ => {}
            }
        }
        // La línea (sin la sangría), las líneas enteras, el párrafo y todo.
        let (la, lb) = (self.buf.line_of(a), self.buf.line_of(b.saturating_sub(1).max(a)));
        let (s, e) = (self.buf.line_start(la), self.buf.line_end(lb));
        let (mut x, mut y) = (s, e);
        while x < y && self.buf.char_at(x).is_some_and(char::is_whitespace) {
            x += 1;
        }
        while y > x && self.buf.char_at(y - 1).is_some_and(char::is_whitespace) {
            y -= 1;
        }
        out.push((x, y));
        out.push((s, if lb + 1 < self.buf.len_lines() { self.buf.line_start(lb + 1) } else { e }));
        let blank = |l: usize| self.buf.line_text(l).trim().is_empty();
        let (mut pa, mut pb) = (la, lb);
        while pa > 0 && !blank(pa - 1) {
            pa -= 1;
        }
        while pb + 1 < self.buf.len_lines() && !blank(pb + 1) {
            pb += 1;
        }
        out.push((self.buf.line_start(pa), self.buf.line_end(pb)));
        out.push((0, n));
        out
    }

    /// Shift+Alt+→: amplía la selección al siguiente trozo con sentido.
    pub fn expand_selection(&mut self) {
        let (a, b) = self.selection().unwrap_or((self.caret, self.caret));
        if self.grow.last().is_some_and(|g| g.1 != (a, b)) {
            self.grow.clear();
        }
        let best = self
            .grow_candidates(a, b)
            .into_iter()
            .filter(|&(x, y)| x <= a && y >= b && y - x > b - a)
            .min_by_key(|&(x, y)| y - x);
        if let Some((x, y)) = best {
            let prev = (self.caret, self.anchor);
            self.anchor = x;
            self.caret = y;
            self.moved();
            self.grow.push((prev, (x, y)));
        }
    }

    /// Shift+Alt+←: vuelve a la selección de antes de ampliarla.
    pub fn shrink_selection(&mut self) {
        let now = self.selection().unwrap_or((self.caret, self.caret));
        match self.grow.pop() {
            Some((prev, got)) if got == now => {
                self.caret = prev.0;
                self.anchor = prev.1;
                self.moved();
            }
            _ => {
                self.grow.clear();
                if let Some((a, b)) = self.selection() {
                    // Sin historia: se queda en la palabra del cursor, o en nada.
                    let (wa, wb) = self.word_at(self.caret);
                    if wa < wb && (wa, wb) != (a, b) && a <= wa && wb <= b {
                        self.anchor = wa;
                        self.caret = wb;
                    } else {
                        self.anchor = self.caret;
                    }
                    self.moved();
                }
            }
        }
    }

    /// Hace `f` en cada cursor, de abajo arriba, como un solo paso de deshacer.
    pub fn each(&mut self, mut f: impl FnMut(&mut Doc)) {
        let mut cs: Vec<(usize, usize, bool)> = self.cursors().into_iter().enumerate().map(|(i, (c, a))| (c, a, i == 0)).collect();
        cs.sort_by_key(|c| std::cmp::Reverse(c.0.min(c.1)));
        self.buf.break_group();
        self.buf.hold = true;
        let mut done: Vec<(usize, usize, bool)> = Vec::with_capacity(cs.len());
        for (c, a, primary) in cs {
            let before = self.buf.len_chars() as isize;
            self.caret = c;
            self.anchor = a;
            f(self);
            let d = self.buf.len_chars() as isize - before;
            if d != 0 {
                for x in done.iter_mut() {
                    x.0 = (x.0 as isize + d).max(0) as usize;
                    x.1 = (x.1 as isize + d).max(0) as usize;
                }
            }
            done.push((self.caret, self.anchor, primary));
        }
        self.buf.hold = false;
        self.buf.break_group();
        self.set_cursors(done);
    }

    /// Pone los cursores, sin repetir los que caen en el mismo sitio y
    /// juntando las selecciones que se pisan (una dentro de otra o solapadas):
    /// si no, al escribir o borrar, lo que hace una movería el texto de la
    /// otra y se borraría lo que no estaba elegido.
    fn set_cursors(&mut self, cs: Vec<(usize, usize, bool)>) {
        // (desde, hasta, el cursor al final, el principal)
        let mut v: Vec<(usize, usize, bool, bool)> = cs.iter().map(|&(c, a, p)| (c.min(a), c.max(a), c >= a, p)).collect();
        v.sort_by_key(|x| (x.0, std::cmp::Reverse(x.1), !x.3));
        let mut out: Vec<(usize, usize, bool, bool)> = Vec::with_capacity(v.len());
        for x in v {
            if let Some(l) = out.last_mut() {
                let empty = x.0 == x.1 || l.0 == l.1;
                if x.0 < l.1 || x.0 == l.0 || (empty && x.0 == l.1) {
                    if x.1 > l.1 {
                        l.1 = x.1;
                        l.2 = x.2;
                    }
                    l.3 |= x.3;
                    continue;
                }
            }
            out.push(x);
        }
        let mut cs: Vec<(usize, usize, bool)> = out.into_iter().map(|(a, b, fwd, p)| if fwd { (b, a, p) } else { (a, b, p) }).collect();
        let pi = cs.iter().position(|c| c.2).unwrap_or(0);
        let p = cs.remove(pi);
        self.caret = p.0;
        self.anchor = p.1;
        self.extra = cs.into_iter().map(|c| (c.0, c.1)).collect();
        self.reveal = true;
    }

    /// Otro cursor en la línea de abajo (o de arriba), en la misma columna.
    pub fn add_cursor_v(&mut self, down: bool) {
        let (line, col) = self.buf.line_col(self.caret);
        let last = self.buf.len_lines() - 1;
        if (down && line >= last) || (!down && line == 0) {
            return;
        }
        let dcol = self.want_col.unwrap_or_else(|| self.dcol_of(line, col));
        let target = if down { line + 1 } else { line - 1 };
        let pos = self.buf.line_start(target) + self.col_at(target, dcol);
        let mut cs: Vec<(usize, usize, bool)> = self.cursors().into_iter().map(|(c, a)| (c, a, false)).collect();
        // Volver sobre el anterior lo quita.
        if let Some(i) = cs.iter().skip(1).position(|c| c.0 == pos) {
            cs.remove(0);
            cs[i].2 = true;
        } else {
            cs.push((pos, pos, true));
        }
        self.set_cursors(cs);
        self.want_col = Some(dcol);
    }

    /// Otro cursor donde se ha hecho Alt+clic.
    pub fn add_cursor_at(&mut self, pos: usize) {
        let mut cs: Vec<(usize, usize, bool)> = self.cursors().into_iter().map(|(c, a)| (c, a, false)).collect();
        cs.push((pos, pos, true));
        self.set_cursors(cs);
        let (line, col) = self.buf.line_col(pos);
        self.col_anchor = Some((line, self.dcol_of(line, col)));
    }

    /// La selección en columna, de donde empezó a (línea, columna de pantalla).
    pub fn column_select(&mut self, line: usize, dcol: usize) {
        let Some((l0, d0)) = self.col_anchor else { return };
        let (from, to) = (l0.min(line), l0.max(line).min(self.buf.len_lines() - 1));
        let mut cs = Vec::new();
        for l in from..=to {
            let ls = self.buf.line_start(l);
            let (a, c) = (ls + self.col_at(l, d0), ls + self.col_at(l, dcol));
            cs.push((c, a, l == line));
        }
        if !cs.iter().any(|c| c.2) {
            if let Some(c) = cs.last_mut() {
                c.2 = true;
            }
        }
        self.set_cursors(cs);
    }

    /// Lo elegido por todos los cursores, una línea por cada uno.
    pub fn selected_all(&self) -> Option<String> {
        if !self.multi() {
            return self.selected_text();
        }
        if !self.has_selection() {
            return None;
        }
        let mut cs = self.cursors();
        cs.sort_by_key(|c| c.0.min(c.1));
        // Las filas cortas de una columna también ocupan su sitio al pegar.
        let parts: Vec<_> = cs.into_iter().map(|(c, a)| self.buf.slice(c.min(a), c.max(a))).collect();
        Some(parts.join("\n"))
    }

    pub fn paste(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let text = crate::cliphist::line_endings(text);
        if !self.multi() {
            self.insert_text(&text);
            return;
        }
        // Un único salto final puede ser el terminador de la última fila.
        // Si hay exactamente una fila por cursor, respetar la última vacía.
        let n = 1 + self.extra.len();
        let mut lines: Vec<_> = text.split('\n').collect();
        if lines.len() == n + 1 && lines.last() == Some(&"") {
            lines.pop();
        }
        if lines.len() == n {
            self.each(|d| d.insert_text(lines.pop().unwrap()));
        } else {
            self.each(|d| d.insert_text(&text));
        }
    }

    /// Inserta un esqueleto de código con la sangría de la línea; `$0` marca
    /// dónde queda el cursor.
    pub fn insert_snippet(&mut self, body: &str) {
        self.single_cursor();
        let (line, col) = self.buf.line_col(self.caret.min(self.anchor));
        let lead: String = self.buf.line_text(line).chars().take(col).take_while(|c| *c == ' ' || *c == '\t').collect();
        let text = body.replace('\t', &self.indent).replace('\n', &format!("\n{lead}"));
        let mark = text.find("$0");
        let clean = text.replacen("$0", "", 1);
        let start = self.caret.min(self.anchor);
        self.insert_text(&clean);
        if let Some(b) = mark {
            let pos = start + clean[..b].chars().count();
            self.set_caret(pos, false);
        }
    }

    pub fn encoding(&self) -> &'static str {
        if self.utf16 == 1 {
            "UTF-16 LE"
        } else if self.utf16 == 2 {
            "UTF-16 BE"
        } else if self.latin1 {
            "Latin-1"
        } else if self.bom {
            "UTF-8 BOM"
        } else {
            "UTF-8"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursores_que_se_pisan_se_juntan() {
        let syn = Syntaxes::new();
        // Elegido 2..12 y otro cursor dentro (en 7): Retroceso borra solo lo elegido.
        let mut d = Doc::from_text(1, "0123456789ABCDEF", None, "t.txt".into(), &syn);
        d.set_caret(2, false);
        d.set_caret(12, true);
        d.add_cursor_at(7);
        d.each(|d| d.backspace(false));
        assert_eq!(d.buf.text(), "01CDEF");
        // Dos cursores en el mismo sitio son uno.
        let mut d = Doc::from_text(1, "abc", None, "t.txt".into(), &syn);
        d.set_caret(1, false);
        d.add_cursor_at(1);
        assert!(!d.multi());
    }

    #[test]
    fn up_down_by_rows_when_wrapped() {
        let syn = Syntaxes::new();
        // La primera línea, de 25 letras, ocupa tres filas de 10.
        let mut d = Doc::from_text(1, "abcdefghijklmnopqrstuvwxy\ncorta\n", None, "t.txt".into(), &syn);
        d.wrap_cols = Some(10);
        d.set_caret(3, false);
        d.move_v(1, false);
        assert_eq!(d.caret, 13); // la fila de abajo, misma columna
        d.move_v(1, false);
        assert_eq!(d.caret, 23);
        d.move_v(1, false);
        assert_eq!(d.caret, 26 + 3); // «corta», columna 3
        d.move_v(-1, false);
        assert_eq!(d.caret, 23); // vuelve a la última fila de la larga
        d.move_v(-1, false);
        d.move_v(-1, false);
        assert_eq!(d.caret, 3);
        d.move_v(-1, false);
        assert_eq!(d.caret, 0);
        // Desde el final de una fila corta, sin pasarse a la siguiente.
        d.want_col = None;
        d.set_caret(9, false);
        d.move_v(1, false);
        assert_eq!(d.caret, 19);
    }

    #[test]
    fn several_cursors() {
        let syn = Syntaxes::new();
        let mut d = Doc::from_text(1, "uno\ndos\ntres\n", None, "t.txt".into(), &syn);
        d.set_caret(1, false);
        d.add_cursor_v(true);
        d.add_cursor_v(true);
        assert_eq!(d.cursors().len(), 3);
        d.each(|d| d.type_text("X"));
        assert_eq!(d.buf.text(), "uXno\ndXos\ntXres\n");
        assert_eq!(d.cursors().len(), 3);
        d.each(|d| d.backspace(false));
        assert_eq!(d.buf.text(), "uno\ndos\ntres\n");
        // Todo lo anterior son dos pasos de deshacer.
        d.each(|d| d.type_text("ab"));
        d.undo();
        assert_eq!(d.buf.text(), "uno\ndos\ntres\n");
        // Una selección en columna.
        d.set_caret(0, false);
        d.add_cursor_at(1);
        d.column_select(2, 3);
        assert_eq!(d.selected_all().as_deref(), Some("no\nos\nre"));
        d.paste("1\n2\n3");
        assert_eq!(d.buf.text(), "u1\nd2\nt3s\n");
    }

    #[test]
    fn columna_con_filas_vacias_y_saltos_mixtos() {
        let syn = Syntaxes::new();
        let original = "aÑb\nx\ncéd\nz";
        let mut d = Doc::from_text(1, original, None, "t.txt".into(), &syn);
        d.add_cursor_at(1);
        d.column_select(3, 3);
        assert_eq!(d.selected_all().as_deref(), Some("Ñb\n\néd\n"));
        d.cut();
        assert_eq!(d.buf.text(), "a\nx\nc\nz");
        d.paste("Ñb\r\n\r\néd\r");
        assert_eq!(d.buf.text(), original);
        d.undo();
        assert_eq!(d.buf.text(), "a\nx\nc\nz");
        d.set_caret(0, false);
        d.paste("uno\r\n\r\ndos\rtres\n");
        assert_eq!(d.buf.text(), "uno\n\ndos\ntres\na\nx\nc\nz");
    }

    #[test]
    fn snippet_keeps_indent() {
        let syn = Syntaxes::new();
        let mut d = Doc::from_text(1, "    ", None, "t.c".into(), &syn);
        d.set_caret(4, false);
        d.insert_snippet("if ($0) {\n\t\n}");
        assert_eq!(d.buf.text(), "    if () {\n        \n    }");
        assert_eq!(d.caret, 8);
    }

    #[test]
    fn partes_de_palabra() {
        let syn = Syntaxes::new();
        let mut d = Doc::from_text(1, "parseHTTPResponse mi_var_larga x", None, "t.txt".into(), &syn);
        let mut stops = vec![];
        d.set_caret(0, false);
        for _ in 0..6 {
            d.move_part(true, false);
            stops.push(d.caret);
        }
        assert_eq!(stops, vec![5, 9, 17, 18, 21, 25]);
        d.set_caret(17, false);
        d.move_part(false, false);
        assert_eq!(d.caret, 9);
        d.move_part(false, true);
        assert_eq!((d.caret, d.anchor), (5, 9));
    }

    #[test]
    fn ampliar_y_reducir() {
        let syn = Syntaxes::new();
        let text = "fn f() {\n    let x = g(\"hola mundo\", 2);\n}\n";
        let mut d = Doc::from_text(1, text, None, "t.rs".into(), &syn);
        let at = text.find("mundo").unwrap() + 1;
        d.set_caret(at, false);
        let mut seen = vec![];
        for _ in 0..7 {
            d.expand_selection();
            seen.push(d.selected_text().unwrap());
        }
        assert_eq!(seen[0], "mundo");
        assert_eq!(seen[1], "hola mundo");
        assert_eq!(seen[2], "\"hola mundo\"");
        assert_eq!(seen[3], "\"hola mundo\", 2");
        assert_eq!(seen[4], "(\"hola mundo\", 2)");
        assert_eq!(seen[5], "let x = g(\"hola mundo\", 2);");
        d.shrink_selection();
        d.shrink_selection();
        assert_eq!(d.selected_text().unwrap(), "(\"hola mundo\", 2)");
        for _ in 0..5 {
            d.shrink_selection();
        }
        assert_eq!(d.selection(), None);
        assert_eq!(d.caret, at);
    }
}
