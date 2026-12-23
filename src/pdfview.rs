//! El lector de PDF: las páginas (las dibuja hayro, en `pdf.rs`, en otro
//! hilo según se van viendo), elegir y copiar el texto, el índice y las
//! miniaturas, buscar, ir a una página, los enlaces (con «volver»), rellenar
//! los formularios y firmar con una imagen. Lo que hay dentro del PDF
//! (enlaces, índice, campos) lo lee `pdfdoc.rs`, que también lo guarda.

use crate::i18n::tr;
use crate::pdfdoc::{Field, Kind, Link, Mark, Stamp, Target, Widget};
use crate::theme::{alpha, mix};
use crate::viewsel::ViewMenu;
use crate::widgets::{draw_icon, icon_button, text_w, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Color32, ColorImage, FontId, Id, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

#[path = "pdfedit.rs"]
mod edit;
pub use edit::{Mode, Need};
#[path = "pdfmore.rs"]
mod more;
pub use more::human_size;
#[path = "pdfocr.rs"]
mod ocr;
pub use ocr::OcrOpts;

/// Una palabra de una página, con su sitio en puntos de la página.
#[derive(Clone, Debug, PartialEq)]
struct Word {
    r: Rect,
    text: String,
}

/// El texto de una página (para elegirlo y copiarlo): su tamaño en puntos y
/// sus palabras, en el orden en que se leen.
#[derive(Clone, Debug, Default)]
struct PageText {
    w: f32,
    h: f32,
    words: Vec<Word>,
}

/// Un sitio del texto de un PDF: la página (desde 1) y la palabra.
type WPos = (usize, usize);

/// Dos palabras seguidas están en la misma línea.
fn same_line(a: &Word, b: &Word) -> bool {
    (a.r.center().y - b.r.center().y).abs() < a.r.height().min(b.r.height()).max(1.0) * 0.6
}

impl PageText {
    /// La palabra de ese punto de la página o, si no hay ninguna, la más
    /// cercana (antes la de la misma línea que la de otra).
    fn nearest(&self, p: Pos2) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for (i, w) in self.words.iter().enumerate() {
            let dx = (w.r.left() - p.x).max(p.x - w.r.right()).max(0.0);
            let dy = (w.r.top() - p.y).max(p.y - w.r.bottom()).max(0.0);
            let d = dx + dy * 4.0;
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, i));
            }
        }
        best.map(|b| b.1)
    }

    /// El texto de las palabras [lo, hi], con sus saltos de línea.
    fn text(&self, lo: usize, hi: usize) -> String {
        let mut out = String::new();
        for k in lo..self.words.len().min(hi.saturating_add(1)) {
            if k > lo {
                out.push(if same_line(&self.words[k - 1], &self.words[k]) { ' ' } else { '\n' });
            }
            out.push_str(&self.words[k].text);
        }
        out
    }
}

/// El texto de unas páginas (de `first` a `last`, desde 1), leído por Cid.
fn page_texts(path: &Path, first: usize, last: usize, rot: u8) -> Option<Vec<PageText>> {
    let pages: Vec<PageText> = (first..=last)
        .filter_map(|n| crate::pdf::page_words_rot(path, n, rot))
        .map(|(w, h, words)| PageText { w, h, words: words.into_iter().map(|(r, text)| Word { r, text }).collect() })
        .collect();
    (!pages.is_empty()).then_some(pages)
}

/// Dónde están las páginas en la pantalla.
struct Geo {
    left: f32,
    top: f32, // el borde de arriba de la primera página
    page_w: f32,
    page_h: f32,
    gap: f32,
    /// Páginas por fila: 1, o 2 (una al lado de la otra).
    per: usize,
}

impl Geo {
    fn page_rect(&self, i: usize) -> Rect {
        let (row, col) = (i / self.per, i % self.per);
        Rect::from_min_size(pos2(self.left + col as f32 * (self.page_w + self.gap), self.top + row as f32 * (self.page_h + self.gap)), vec2(self.page_w, self.page_h))
    }
}

/// Los límites del tamaño de las páginas.
const ZOOM_MIN: f32 = 0.25;
const ZOOM_MAX: f32 = 5.0;

/// Una goma: dentro de [lo, hi], tal cual; pasado, cede cada vez menos,
/// sin pasar nunca de `band` más allá.
fn rubber(x: f32, lo: f32, hi: f32, band: f32) -> f32 {
    let f = |d: f32| band * (1.0 - 1.0 / (d / band * 0.55 + 1.0));
    if x > hi {
        hi + f(x - hi)
    } else if x < lo {
        lo - f(lo - x)
    } else {
        x
    }
}

/// Dónde empieza la fila de páginas, y cuánto se puede mover a lo ancho:
/// centrada si cabe; si no, desde el borde y movida `sx`.
fn row_x(rect: Rect, page_w: f32, per: usize, gap: f32, sb: f32, sx: f32) -> (f32, f32) {
    let row_w = page_w * per as f32 + gap * (per as f32 - 1.0);
    let room = rect.width() - sb - 20.0;
    if row_w <= room {
        (rect.left() + (rect.width() - sb - row_w) * 0.5, 0.0)
    } else {
        let max = row_w - room;
        (rect.left() + 10.0 - sx.clamp(0.0, max), max)
    }
}

/// Las letras para buscar: en minúscula y sin tildes.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Dónde está `query` en las palabras de una página: (primera, última, caja).
fn find_in(words: &[Word], query: &str) -> Vec<(usize, usize, Rect)> {
    let q = fold(&query.split_whitespace().collect::<Vec<_>>().join(" "));
    if q.is_empty() {
        return Vec::new();
    }
    let mut joined = String::new();
    let mut starts = Vec::with_capacity(words.len());
    for w in words {
        if !joined.is_empty() {
            joined.push(' ');
        }
        starts.push(joined.len());
        joined.push_str(&fold(&w.text));
    }
    let at = |b: usize| starts.partition_point(|s| *s <= b).saturating_sub(1);
    joined
        .match_indices(&q)
        .map(|(b, m)| {
            let (lo, hi) = (at(b), at(b + m.len() - 1));
            let r = words[lo..=hi].iter().fold(words[lo].r, |r, w| r.union(w.r));
            (lo, hi, r)
        })
        .collect()
}

/// La barra de buscar.
struct Find {
    query: String,
    /// Lo encontrado: página, primera y última palabra, y su caja en la página.
    hits: Vec<(usize, usize, usize, Rect)>,
    cur: Option<usize>,
    rx: Option<Receiver<(usize, Vec<(usize, usize, Rect)>)>>,
    /// Lo que se ha buscado (al cambiar el texto se vuelve a buscar).
    searched: String,
    /// Cuántas páginas se han mirado.
    done: usize,
    focus: bool,
}

/// Una imagen (la firma) puesta en una página, aún sin guardar.
struct Placed {
    page: usize,
    /// En puntos de la página tal como se ve (origen arriba a la izquierda).
    r: Rect,
    image: PathBuf,
    tex: TextureHandle,
    clear_white: bool,
}

/// Lo que se hace con una firma puesta al arrastrar.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Move,
    Resize,
}

/// Lo que el lector pide a la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum PdfAsk {
    /// Elegir la imagen de la firma.
    PickSignature,
    /// Elegir los PDF cuyas páginas se meten detrás de la elegida.
    InsertPdf,
    /// Dónde guardar esas páginas (en otro PDF).
    Extract(Vec<usize>),
    /// La escala de las medidas.
    Scale,
    /// Abrir un fichero (un adjunto) en Cid.
    Open(PathBuf),
    /// Elegir el fichero que adjuntar.
    Attach,
    /// Dónde guardar un adjunto.
    SaveAttachment(usize),
    /// Salir del modo lectura (Esc).
    LeaveReadMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Outline,
    Pages,
    Comments,
    Signatures,
    Layers,
    Attachments,
}

/// El tamaño de las miniaturas, en píxeles (no es múltiplo de 64, como los de
/// las páginas: así se distinguen al llegar).
const THUMB_W: u32 = 150;

/// Buscando en el índice: las entradas que coinciden (sin tildes ni
/// mayúsculas) y las que tienen por encima; `None` si no se busca nada.
fn outline_matches(outline: &[Mark], q: &str) -> Option<HashSet<usize>> {
    let q = fold(q.trim());
    if q.is_empty() {
        return None;
    }
    let mut out = HashSet::new();
    for (i, m) in outline.iter().enumerate() {
        if fold(&m.title).contains(&q) {
            out.insert(i);
            // Los padres: el último de cada nivel por encima.
            let mut level = m.level;
            for j in (0..i).rev() {
                if level == 0 {
                    break;
                }
                if outline[j].level < level {
                    out.insert(j);
                    level = outline[j].level;
                }
            }
        }
    }
    Some(out)
}

pub struct PdfView {
    pub path: PathBuf,
    pub pages: usize,
    ratio: f32, // alto / ancho de la página
    textures: HashMap<usize, (TextureHandle, u32)>, // con el ancho en píxeles al que se dibujó
    pending: HashSet<usize>,
    thumbs: HashMap<usize, TextureHandle>,
    thumb_pending: HashSet<usize>,
    tx: Sender<(usize, u32, Result<ColorImage, String>)>,
    rx: Receiver<(usize, u32, Result<ColorImage, String>)>,
    pub scroll: f32,
    pub zoom: f32,
    /// Dos páginas, una al lado de la otra.
    pub two: bool,
    /// Que se vea la página entera (o las dos) en cuanto se dibuje.
    pub fit: bool,
    pub error: Option<String>,
    current: usize,
    /// El tamaño al que se va, poco a poco (los botones y Ctrl++ / Ctrl+-).
    zoom_goal: Option<f32>,
    /// Cuándo cambió el tamaño por última vez: las páginas se vuelven a
    /// dibujar nítidas cuando se queda quieto, no a cada paso.
    zoom_t: f64,
    /// Lo movido a lo ancho, cuando la página no cabe.
    scroll_x: f32,
    /// El pellizco del touchpad que aún no se ha aplicado (1: nada).
    pinch_f: f32,
    pinch_active: bool,
    pinch_ended: bool,
    /// A qué velocidad cambia el tamaño (en logaritmo por segundo): al
    /// soltar el pellizco sigue un poco, frenando (la inercia).
    zoom_vel: f32,
    coast: bool,
    zoom_at: Option<Pos2>,
    /// Lo mismo al desplazar con dos dedos: la velocidad (puntos por
    /// segundo), si sigue deslizándose tras soltarlos, y cuándo se movió.
    scroll_vel: egui::Vec2,
    scroll_coast: bool,
    scroll_t: f64,
    /// Los dedos siguen en el touchpad (para estirar el borde al pasarse).
    scroll_touch: bool,
    /// El tamaño que piden los dedos (en logaritmo), aunque se pase de los
    /// límites: lo que se ve cede con resistencia y luego vuelve.
    pinch_raw: f32,
    /// Dónde se ancla el tamaño al que se va (si no, el centro).
    goal_at: Option<Pos2>,
    /// El texto de las páginas cercanas, que se pide según se van viendo.
    texts: HashMap<usize, PageText>,
    text_pending: HashSet<usize>,
    ttx: Sender<(usize, Option<PageText>)>,
    trx: Receiver<(usize, Option<PageText>)>,
    /// No se puede sacar el texto.
    no_text: bool,
    /// Lo elegido con el ratón, por palabras: de dónde a dónde (las dos incluidas).
    sel: Option<(WPos, WPos)>,
    /// Dónde se pulsó: la selección empieza al arrastrar desde ahí.
    press: Option<(WPos, Pos2)>,
    selecting: bool,
    /// Elegir todo en cuanto se dibuje (lo pide el menú).
    pub want_all: bool,
    /// Se ha pulsado con el botón derecho: el menú que toca.
    pub context: Option<ViewMenu>,
    /// Con la barra de arriba y el panel del índice (no en la vista de LaTeX).
    pub chrome: bool,
    /// Se puede rellenar, firmar y guardar (no en lo que es una copia, como un Word hecho páginas).
    pub editable: bool,
    // Lo que hay dentro del PDF, leído en otro hilo.
    srx: Option<Receiver<Result<Inside, String>>>,
    /// De cada página: tamaño tal como se ve y la transformación de sus coordenadas.
    geom: Vec<(f32, f32, [f64; 6])>,
    links: Vec<Link>,
    outline: Vec<Mark>,
    fields: Vec<Field>,
    widgets: Vec<Widget>,
    xfa: bool,
    /// Los valores con los que se abrió, para saber qué ha cambiado.
    orig: Vec<String>,
    changed: HashSet<usize>,
    /// El campo de texto que se está escribiendo (su hueco) y si acaba de empezar.
    focus: Option<usize>,
    focus_new: bool,
    /// La lista desplegada (su hueco) y en qué fotograma se abrió.
    choice_open: Option<(usize, u64)>,
    /// Qué se ve en su panel de la barra lateral: el índice o las miniaturas.
    pub side: SideTab,
    expanded: HashSet<usize>,
    side_seen: usize,
    /// A dónde volver después de seguir un enlace (en filas de páginas).
    back: Vec<f32>,
    /// Ir a una página (y a una altura en ella, en puntos) en cuanto se dibuje.
    go: Option<(usize, Option<f32>)>,
    /// Con `go`: solo si no se ve ya (al pasar de campo en campo).
    reveal_only: bool,
    find: Option<Find>,
    /// El número de página que se está escribiendo en la barra.
    page_edit: Option<String>,
    page_edit_new: bool,
    stamps: Vec<Placed>,
    stamp_sel: Option<usize>,
    /// La firma que sigue al ratón hasta que se suelta en una página.
    placing: Option<Placed>,
    grab: Option<(usize, Grab)>,
    /// La imagen de firma de la última vez (la pone la ventana, de los ajustes).
    pub sign_image: Option<PathBuf>,
    /// El hueco de firma en el que poner la imagen que se va a elegir.
    sign_target: Option<usize>,
    pub ask: Option<PdfAsk>,
    // ---- cambiar el PDF (ver pdfedit.rs) ----
    /// El fichero de verdad (`path` es lo que se dibuja: él o una copia de trabajo).
    pub file: PathBuf,
    /// De dónde se parte: el fichero o, si tiene contraseña, una copia sin cifrar.
    base: PathBuf,
    /// Las versiones hechas (la última es la de ahora) y las deshechas.
    versions: Vec<PathBuf>,
    redo: Vec<PathBuf>,
    work: PathBuf,
    serial: usize,
    queue: edit::Queue,
    job: Option<edit::Job>,
    /// La contraseña con la que se abrió y el cifrado que tenía.
    password: Option<String>,
    enc: Option<lopdf::EncryptionState>,
    /// Cambiar la protección al guardar: poner una (Some(Some)) o quitarla (Some(None)).
    pub protect: Option<Option<crate::pdfops::Protect>>,
    /// Está cifrado (se dice en el panel de herramientas).
    pub encrypted: bool,
    /// Hace falta la contraseña para verlo.
    locked: bool,
    pw_text: String,
    pw_error: Option<String>,
    pw_tried: bool,
    /// Lo que hace el ratón: elegir, anotar, tachar, medir…
    pub mode: Mode,
    pub color: [f32; 3],
    pub stroke: f32,
    pub text_size: f32,
    /// Se ve la barra de anotar.
    pub tools_bar: bool,
    pub author: String,
    drawing: Option<edit::Drawing>,
    /// Los trazos ya soltados que aún se están guardando.
    ghosts: Vec<edit::Drawing>,
    typing_box: Option<edit::TextBox>,
    redactions: Vec<(usize, Rect)>,
    measures: Vec<(usize, Pos2, Pos2)>,
    measure_from: Option<(usize, Pos2)>,
    /// La escala del plano (1: la de la página).
    pub scale: f32,
    need_scale: bool,
    annots: Vec<crate::pdfops::Annot>,
    annot_sel: Option<usize>,
    annot_text: String,
    page_sel: edit::PageSel,
    /// Arrastrando miniaturas: cuáles y desde qué página.
    thumb_drag: Option<(Vec<usize>, usize)>,
    sigs: Option<Vec<crate::pdfsign::SigInfo>>,
    sig_rx: Option<Receiver<Result<Vec<crate::pdfsign::SigInfo>, String>>>,
    calc_order: Vec<lopdf::ObjectId>,
    /// Lo que se dice al acabar algo (y si es un error): la ventana lo enseña.
    pub notice: Option<(String, bool)>,
    /// Lo que se pide a la ventana (firmar con certificado…).
    pub need: Option<Need>,
    speech: edit::Speech,
    /// Dónde estaba la barra de abajo (para no dibujar al pulsarla).
    hint_r: Option<Rect>,
    delete_annot_later: Option<usize>,
    /// El último guardado se añadió al final del fichero (sin reescribirlo).
    pub last_save_incremental: bool,
    autosave: more::Autosave,
    /// La vista girada (cuartos de vuelta a la derecha; el PDF no cambia).
    pub view_rot: u8,
    /// Cómo llama el PDF a sus páginas (i, ii, 1…).
    labels: Vec<String>,
    layers: Vec<crate::pdfmeta::Layer>,
    /// Las capas apagadas (solo en lo que se ve).
    layers_off: HashSet<lopdf::ObjectId>,
    layer_rx: Option<Receiver<Result<(), String>>>,
    attachments: Vec<crate::pdfmeta::Attachment>,
    /// El PDF que se dibuja sin los campos (para volver a él al cambiar las capas).
    bare: Option<std::sync::Arc<Vec<u8>>>,
    /// Lo que se busca en el índice.
    outline_filter: String,
    /// El tamaño de las miniaturas (1: el normal).
    pub thumb_zoom: f32,
    /// El trozo que se ve, dibujado aparte con todo detalle (con mucho zoom).
    tiles: HashMap<usize, (Rect, u32, TextureHandle)>,
    tile_pending: HashSet<usize>,
    tile_tx: Sender<(usize, u32, Rect, Result<ColorImage, String>)>,
    tile_rx: Receiver<(usize, u32, Rect, Result<ColorImage, String>)>,
    /// La respuesta que se está escribiendo a un comentario.
    reply_text: String,
    /// El modo lectura (a pantalla completa, sin nada más).
    pub read_mode: bool,
    /// Cuándo cambió el fichero (para volver a leerlo si lo cambia otro).
    disk: Option<std::time::SystemTime>,
    disk_t: f64,
    disk_warned: Option<std::time::SystemTime>,
    /// El OCR que se está leyendo para revisarlo, y la revisión en curso.
    ocr_job: Option<ocr::OcrJob>,
    review: Option<ocr::Review>,
}

/// Lee lo de dentro del PDF y deja preparado cómo dibujarlo sin los campos.
#[cfg(test)]
fn read_inside(path: &Path) -> Result<Inside, String> {
    read_inside_with(path, 0, &HashSet::new())
}

/// Lo mismo, con la vista girada `rot` y esas capas apagadas.
fn read_inside_with(path: &Path, rot: u8, off: &HashSet<lopdf::ObjectId>) -> Result<Inside, String> {
    std::panic::catch_unwind(|| {
        let s = crate::pdfdoc::read(path)?;
        if !off.is_empty() && !s.layers.is_empty() {
            let base = match &s.bare {
                Some(b) => b.clone(),
                None => std::fs::read(path).map_err(|e| e.to_string())?,
            };
            crate::pdf::set_bare(path, crate::pdfmeta::with_layers(&base, off)?)?;
        } else if let Some(bare) = &s.bare {
            crate::pdf::set_bare(path, bare.clone())?;
        }
        let geom = crate::pdf::page_transforms_rot(path, rot)?;
        Ok(Inside { s, geom })
    })
    .unwrap_or_else(|_| Err("no se pudo leer".into()))
}

/// Lo leído en otro hilo al abrir el PDF.
struct Inside {
    s: crate::pdfdoc::Structure,
    geom: Vec<(f32, f32, [f64; 6])>,
}

impl PdfView {
    pub fn open(path: &Path) -> Self {
        let (tx, rx) = channel();
        let (ttx, trx) = channel();
        let (tile_tx, tile_rx) = channel();
        let mut v = Self {
            path: path.to_path_buf(),
            pages: 0,
            ratio: 1.414,
            textures: HashMap::new(),
            pending: HashSet::new(),
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            tx,
            rx,
            scroll: 0.0,
            zoom: 1.0,
            two: false,
            fit: false,
            error: None,
            current: 1,
            zoom_goal: None,
            zoom_t: 0.0,
            scroll_x: 0.0,
            pinch_f: 1.0,
            pinch_active: false,
            pinch_ended: false,
            zoom_vel: 0.0,
            coast: false,
            zoom_at: None,
            scroll_vel: egui::Vec2::ZERO,
            scroll_coast: false,
            scroll_t: 0.0,
            scroll_touch: false,
            pinch_raw: 0.0,
            goal_at: None,
            texts: HashMap::new(),
            text_pending: HashSet::new(),
            ttx,
            trx,
            no_text: false,
            sel: None,
            press: None,
            selecting: false,
            want_all: false,
            context: None,
            chrome: true,
            editable: true,
            srx: None,
            geom: Vec::new(),
            links: Vec::new(),
            outline: Vec::new(),
            fields: Vec::new(),
            widgets: Vec::new(),
            xfa: false,
            orig: Vec::new(),
            changed: HashSet::new(),
            focus: None,
            focus_new: false,
            choice_open: None,
            side: SideTab::Outline,
            expanded: HashSet::new(),
            side_seen: 0,
            back: Vec::new(),
            go: None,
            reveal_only: false,
            find: None,
            page_edit: None,
            page_edit_new: false,
            stamps: Vec::new(),
            stamp_sel: None,
            placing: None,
            grab: None,
            sign_image: None,
            sign_target: None,
            ask: None,
            file: path.to_path_buf(),
            base: path.to_path_buf(),
            versions: Vec::new(),
            redo: Vec::new(),
            work: edit::new_work_dir(),
            serial: 0,
            queue: Default::default(),
            job: None,
            password: None,
            enc: None,
            protect: None,
            encrypted: false,
            locked: false,
            pw_text: String::new(),
            pw_error: None,
            pw_tried: false,
            mode: Mode::Select,
            color: edit::COLORS[0],
            stroke: 2.0,
            text_size: 12.0,
            tools_bar: false,
            author: String::new(),
            drawing: None,
            ghosts: Vec::new(),
            typing_box: None,
            redactions: Vec::new(),
            measures: Vec::new(),
            measure_from: None,
            scale: 1.0,
            need_scale: false,
            annots: Vec::new(),
            annot_sel: None,
            annot_text: String::new(),
            page_sel: Default::default(),
            thumb_drag: None,
            sigs: None,
            sig_rx: None,
            calc_order: Vec::new(),
            notice: None,
            need: None,
            speech: Default::default(),
            hint_r: None,
            delete_annot_later: None,
            last_save_incremental: false,
            autosave: Default::default(),
            view_rot: 0,
            labels: Vec::new(),
            layers: Vec::new(),
            layers_off: HashSet::new(),
            layer_rx: None,
            attachments: Vec::new(),
            bare: None,
            outline_filter: String::new(),
            thumb_zoom: 1.0,
            tiles: HashMap::new(),
            tile_pending: HashSet::new(),
            tile_tx,
            tile_rx,
            reply_text: String::new(),
            read_mode: false,
            disk: None,
            disk_t: 0.0,
            disk_warned: None,
            ocr_job: None,
            review: None,
        };
        v.note_disk();
        v.find_recovery();
        if crate::pdfops::needs_password(path) {
            v.locked = true;
            v.pages = 1;
            return v;
        }
        v.remember_encryption();
        match crate::pdf::info(path) {
            Ok((pages, ratio)) => {
                v.pages = pages;
                v.ratio = ratio;
                if v.pages == 0 {
                    v.error = Some("el PDF no tiene páginas".into());
                }
                v.read_inside();
            }
            Err(e) => v.error = Some(e),
        }
        v
    }

    /// Lee en otro hilo los enlaces, el índice y los campos.
    fn read_inside(&mut self) {
        let (tx, rx) = channel();
        let (path, rot, off) = (self.path.clone(), self.view_rot, self.layers_off.clone());
        std::thread::spawn(move || {
            let _ = tx.send(read_inside_with(&path, rot, &off));
        });
        self.srx = Some(rx);
    }

    /// Una caja de texto suya (un campo, buscar, la página) tiene el teclado,
    /// o lo va a tener: no se le debe quitar al pulsar.
    pub fn holds_focus(&self, ctx: &egui::Context) -> bool {
        let (a, b, c) = self.ids();
        self.focus_new || self.page_edit_new || self.locked || self.find.as_ref().is_some_and(|f| f.focus) || self.typing_box.is_some() || ctx.memory(|m| m.focused().is_some_and(|f| f == a || f == b || f == c))
    }

    /// Vuelve a dibujar las páginas desde cero. Con un canal nuevo: lo que
    /// aún se estaba dibujando con el PDF de antes se pierde por el camino.
    fn redraw(&mut self) {
        let (tx, rx) = channel();
        self.tx = tx;
        self.rx = rx;
        self.textures.clear();
        self.thumbs.clear();
        self.pending.clear();
        self.thumb_pending.clear();
        self.tiles.clear();
        self.tile_pending.clear();
        let (tile_tx, tile_rx) = channel();
        self.tile_tx = tile_tx;
        self.tile_rx = tile_rx;
    }

    /// Hay cosas rellenadas o firmas sin guardar.
    /// Para imprimirlo hace falta una copia con lo rellenado y las firmas
    /// dentro (sus campos se ven pintados por Cid, no en el PDF que se dibuja).
    pub fn needs_copy(&self) -> bool {
        self.dirty() || !self.widgets.is_empty() || !self.stamps.is_empty()
    }

    pub fn dirty(&self) -> bool {
        !self.changed.is_empty() || !self.stamps.is_empty() || !self.versions.is_empty() || self.protect.is_some()
    }

    /// Cambia el tamaño sin perder la página por la que se va.
    /// Se llega a él poco a poco, sin saltos (como en Vista Previa).
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom_goal = Some(zoom.clamp(ZOOM_MIN, ZOOM_MAX));
        self.goal_at = None;
    }

    /// El pellizco del touchpad, tal cual llega: continuo, hacia el ratón.
    pub fn pinch(&mut self, factor: f32, began: bool, ended: bool, active: bool) {
        if began || (active && !self.pinch_active) {
            self.coast = false;
            self.zoom_vel = 0.0;
            self.zoom_goal = None;
            self.pinch_raw = self.zoom.ln();
        }
        if factor > 0.0 {
            self.pinch_f *= factor;
        }
        self.pinch_active = active;
        self.pinch_ended |= ended;
    }

    /// Un paso más grande (o más pequeño), contando los que aún no se han dado.
    pub fn step_zoom(&mut self, steps: i32) {
        let from = self.zoom_goal.unwrap_or(self.zoom);
        self.set_zoom(from * 1.15f32.powi(steps));
    }

    /// Cambia el tamaño dejando quieto en la pantalla el punto `a`.
    fn zoom_about(&mut self, z: f32, a: Pos2, rect: Rect, base_w: f32, per: usize, gap: f32, sb: f32) {
        // Un poco más allá de los límites solo mientras se estira con los dedos.
        let z = z.clamp(ZOOM_MIN * 0.6, ZOOM_MAX * 1.5);
        if self.zoom <= 0.0 || (z - self.zoom).abs() < 1e-6 {
            return;
        }
        let k = z / self.zoom;
        let (pw, ph) = (base_w * self.zoom, base_w * self.zoom * self.ratio);
        // De arriba abajo: la fila y lo que queda dentro de ella (los huecos no crecen).
        let y = (self.scroll + a.y - rect.top() - gap).max(0.0);
        let row = (y / (ph + gap)).floor();
        let inside = (y - row * (ph + gap)).min(ph);
        let (x0, _) = row_x(rect, pw, per, gap, sb, self.scroll_x);
        let dx = a.x - x0;
        self.zoom = z;
        let ph2 = base_w * z * self.ratio;
        self.scroll = gap + row * (ph2 + gap) + inside * k - (a.y - rect.top());
        // A lo ancho: que lo que estaba bajo el punto siga ahí.
        self.scroll_x = rect.left() + 10.0 - (a.x - dx * k);
        self.zoom_t = f64::NAN;
    }

    /// Abre la barra de buscar (Ctrl+F), con el texto elegido si lo hay.
    pub fn open_find(&mut self) {
        let sel = self.selected_text().filter(|s| !s.contains('\n') && s.chars().count() < 80);
        let f = self.find.get_or_insert_with(|| Find { query: String::new(), hits: Vec::new(), cur: None, rx: None, searched: String::new(), done: 0, focus: true });
        if let Some(s) = sel {
            f.query = s;
        }
        f.focus = true;
    }

    /// Lo siguiente (o lo anterior) de lo buscado (F3 y Mayús+F3).
    pub fn find_step(&mut self, forward: bool) {
        let Some(f) = self.find.as_mut() else { return self.open_find() };
        if f.hits.is_empty() {
            return;
        }
        let n = f.hits.len();
        let k = match f.cur {
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
            // La primera desde la página por la que se va.
            None => f.hits.iter().position(|h| h.0 >= self.current).unwrap_or(0),
        };
        f.cur = Some(k);
        let (page, _, _, r) = f.hits[k];
        self.go = Some((page, Some(r.top())));
    }

    /// Escribir el número de la página a la que ir (Ctrl+G).
    pub fn ask_page(&mut self) {
        self.page_edit = Some(self.page_label(self.current));
        self.page_edit_new = true;
    }

    /// Pone la firma: sigue al ratón hasta que se pulsa en una página (o, si
    /// se eligió para un hueco de firma, dentro de él).
    pub fn begin_stamp(&mut self, image: &Path, ctx: &egui::Context) -> Result<(), String> {
        let img = image::open(image).map_err(|e| format!("{}: {e}", image.display()))?;
        let img = if img.width() > 1024 || img.height() > 1024 { img.resize(1024, 1024, image::imageops::FilterType::Triangle) } else { img };
        let mut rgba = img.to_rgba8();
        // Sin transparencia (una foto o un escaneo): lo blanco del fondo, fuera.
        let clear_white = rgba.pixels().all(|p| p.0[3] == 255);
        if clear_white {
            crate::pdfdoc::clear_background(&mut rgba);
        }
        let (w, h) = rgba.dimensions();
        let tex = ctx.load_texture(format!("firma:{}", image.display()), ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw()), TextureOptions::LINEAR);
        // Unos 4,5 cm de ancho, que es lo que suele ocupar una firma.
        let size = vec2(130.0, 130.0 * h as f32 / w.max(1) as f32);
        let mut placed = Placed { page: 0, r: Rect::from_min_size(Pos2::ZERO, size), image: image.to_path_buf(), tex, clear_white };
        if let Some(wi) = self.sign_target.take() {
            if let Some(r) = self.widget_page_rect(wi) {
                // Dentro del hueco, tan grande como quepa sin deformarla.
                let k = (r.width() / size.x).min(r.height() / size.y);
                placed.r = Rect::from_center_size(r.center(), size * k);
                placed.page = self.widgets[wi].page;
                self.stamps.push(placed);
                self.stamp_sel = Some(self.stamps.len() - 1);
                return Ok(());
            }
        }
        self.placing = Some(placed);
        Ok(())
    }

    /// Guarda lo rellenado y las firmas en `to` (el mismo PDF u otro).
    pub fn save_to(&mut self, to: &Path) -> Result<(), String> {
        // Si aún se estaba leyendo, se espera (sin eso no se sabe dónde va la firma).
        if let Some(rx) = self.srx.take() {
            if let Ok(Ok(inside)) = rx.recv() {
                let (fields, changed) = (std::mem::take(&mut self.fields), std::mem::take(&mut self.changed));
                self.apply_inside(inside);
                if !changed.is_empty() {
                    self.fields = fields;
                    self.changed = changed;
                }
            }
        }
        if self.job.is_some() || !self.queue.is_empty() {
            return Err(tr("Aún se está cambiando el PDF; espera a que acabe").into_owned());
        }
        let stamps = self.stamp_list();
        // De una copia (de trabajo o sin cifrar): se escribe aparte y se cambia al final.
        let from_work = self.path != self.file;
        // Todo se escribe primero aparte y luego se cambia por el fichero
        // (si algo falla a medias, queda el de antes).
        // Reservar un nombre exclusivo junto al destino. Un fichero del
        // usuario llamado «informe.cid-tmp.pdf» no es un temporal nuestro.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = loop {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = to.with_file_name(format!(".cid-{}-{n}.pdf", std::process::id()));
            if path == to {
                continue;
            }
            match std::fs::File::create_new(&path) {
                Ok(_) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let result = (|| {
            crate::pdfdoc::save(&self.path, &tmp, &self.fields, &self.widgets, &self.changed, &stamps)?;
            if self.protect.is_none() && self.save_incremental(&tmp, to).is_ok() {
                return Ok(true);
            }
            let previous = (self.password.clone(), self.enc.clone(), self.encrypted);
            self.secure(&tmp, from_work)?;
            if let Err(e) = std::fs::rename(&tmp, to) {
                (self.password, self.enc, self.encrypted) = previous;
                return Err(e.to_string());
            }
            Ok(false)
        })();
        if !matches!(result, Ok(false)) {
            let _ = std::fs::remove_file(&tmp);
        }
        let appended = result?;
        self.last_save_incremental = appended;
        self.drop_recovery();
        self.file = to.to_path_buf();
        self.note_disk();
        // Se sigue con lo guardado, tal como ha quedado.
        self.stamps.clear();
        self.stamp_sel = None;
        self.texts.clear();
        self.saved();
        if let Some(pw) = self.password.clone() {
            // Con contraseña: se vuelve a abrir en una copia sin cifrar.
            self.unlock(&pw)?;
        } else {
            self.base = self.file.clone();
            self.enc = None;
            self.remember_encryption();
            self.switch_to(self.file.clone());
        }
        // Ahora, para que no parpadee.
        self.srx = None;
        match read_inside_with(&self.path, self.view_rot, &self.layers_off) {
            Ok(inside) => self.apply_inside(inside),
            Err(_) => {
                self.orig = self.fields.iter().map(|f| f.value.clone()).collect();
                self.changed.clear();
            }
        }
        Ok(())
    }

    fn request(&mut self, page: usize, width: u32, ctx: &egui::Context) {
        let pending = if width % 64 != 0 { &mut self.thumb_pending } else { &mut self.pending };
        if pending.len() >= 3 || !pending.insert(page) {
            return;
        }
        let (tx, path, ctx, rot) = (self.tx.clone(), self.path.clone(), ctx.clone(), self.view_rot);
        std::thread::spawn(move || {
            // Un PDF roto no debe tirar Cid: lo que falle al dibujarlo, como error.
            let res = std::panic::catch_unwind(|| crate::pdf::render_view(&path, page, width, rot, None)).unwrap_or_else(|_| Err("no se pudo dibujar la página".into()));
            let _ = tx.send((page, width, res));
            ctx.request_repaint();
        });
    }

    /// Pide el texto de una página (para poder elegirlo), si no se tiene ya.
    fn request_text(&mut self, page: usize, ctx: &egui::Context) {
        if self.no_text || self.texts.contains_key(&page) || self.text_pending.len() >= 2 || !self.text_pending.insert(page) {
            return;
        }
        let (tx, path, ctx, rot) = (self.ttx.clone(), self.path.clone(), ctx.clone(), self.view_rot);
        std::thread::spawn(move || {
            let _ = tx.send((page, page_texts(&path, page, page, rot).and_then(|mut v| v.pop())));
            ctx.request_repaint();
        });
    }

    /// La palabra más cercana a un punto de la pantalla, si la página de ahí tiene texto.
    fn word_at(&self, pos: Pos2, geo: &Geo) -> Option<WPos> {
        let i = self.page_at(pos, geo);
        let pt = self.texts.get(&(i + 1))?;
        let r = geo.page_rect(i);
        let p = pos2((pos.x - r.left()) * pt.w / geo.page_w.max(1.0), (pos.y - r.top()) * pt.h / geo.page_h.max(1.0));
        pt.nearest(p).map(|k| (i + 1, k))
    }

    /// La página (desde 0) de un punto de la pantalla.
    fn page_at(&self, pos: Pos2, geo: &Geo) -> usize {
        let row = ((pos.y - geo.top) / (geo.page_h + geo.gap)).floor().max(0.0) as usize;
        let col = usize::from(geo.per == 2 && pos.x > geo.left + geo.page_w + geo.gap * 0.5);
        (row * geo.per + col).min(self.pages.saturating_sub(1))
    }

    /// Lo elegido, de menor a mayor.
    fn selection(&self) -> Option<(WPos, WPos)> {
        self.sel.map(|(a, b)| (a.min(b), a.max(b)))
    }

    /// El texto de lo elegido. Las páginas que no se tienen a mano se leen ahora.
    fn selected_text(&mut self) -> Option<String> {
        let (a, b) = self.selection()?;
        let missing: Vec<usize> = (a.0..=b.0).filter(|pg| !self.texts.contains_key(pg)).collect();
        if let (Some(&lo), Some(&hi)) = (missing.first(), missing.last()) {
            for (k, pt) in page_texts(&self.path, lo, hi, self.view_rot)?.into_iter().enumerate() {
                self.texts.entry(lo + k).or_insert(pt);
            }
        }
        let mut parts = Vec::new();
        for pg in a.0..=b.0 {
            let Some(pt) = self.texts.get(&pg) else { continue };
            let lo = if pg == a.0 { a.1 } else { 0 };
            let hi = if pg == b.0 { b.1 } else { usize::MAX };
            let text = pt.text(lo, hi);
            if !text.is_empty() {
                parts.push(text);
            }
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    /// El tamaño (tal como se ve) de la página `page` (desde 1), en puntos.
    fn page_size(&self, page: usize) -> (f32, f32) {
        self.geom.get(page.wrapping_sub(1)).map(|g| (g.0.max(1.0), g.1.max(1.0))).unwrap_or((595.0, 595.0 * self.ratio))
    }

    /// Un rectángulo en puntos de PDF, en puntos de la página tal como se ve.
    fn pdf_rect(&self, page: usize, r: &[f64; 4]) -> Option<Rect> {
        let g = &self.geom.get(page.wrapping_sub(1))?.2;
        let (a, b) = (apply(g, r[0], r[1]), apply(g, r[2], r[3]));
        Some(Rect::from_two_pos(pos2(a.0 as f32, a.1 as f32), pos2(b.0 as f32, b.1 as f32)))
    }

    fn widget_page_rect(&self, wi: usize) -> Option<Rect> {
        let w = self.widgets.get(wi)?;
        self.pdf_rect(w.page, &w.rect)
    }

    /// De puntos de la página a la pantalla.
    fn to_screen(&self, page: usize, r: Rect, geo: &Geo) -> Rect {
        let pr = geo.page_rect(page - 1);
        let (w, h) = self.page_size(page);
        let (sx, sy) = (geo.page_w / w, geo.page_h / h);
        Rect::from_min_max(pos2(pr.left() + r.left() * sx, pr.top() + r.top() * sy), pos2(pr.left() + r.right() * sx, pr.top() + r.bottom() * sy))
    }

    /// Ir a donde lleva un enlace o un marcador (lo de antes queda para volver).
    fn follow(&mut self, to: &Target) {
        match to {
            Target::Page(p, xy) => {
                let y = xy.and_then(|(x, y)| self.geom.get(p - 1).map(|g| apply(&g.2, x, y).1 as f32));
                self.back.push(self.scroll);
                if self.back.len() > 50 {
                    self.back.remove(0);
                }
                self.go = Some(((*p).clamp(1, self.pages.max(1)), y));
            }
            Target::Uri(u) => {
                let url = if u.contains(':') { u.clone() } else { format!("http://{u}") };
                if crate::links::is_web(&url) {
                    let _ = crate::sys::open_url(&url);
                }
            }
        }
    }

    /// Pasa el teclado al hueco siguiente (o al anterior) que se pueda rellenar.
    fn focus_step(&mut self, from: usize, forward: bool) {
        let n = self.widgets.len();
        for k in 1..n {
            let i = if forward { (from + k) % n } else { (from + n - k) % n };
            let f = &self.fields[self.widgets[i].field];
            if !f.readonly && matches!(f.kind, Kind::Text { .. }) {
                self.focus = Some(i);
                self.focus_new = true;
                let w = &self.widgets[i];
                let y = self.pdf_rect(w.page, &w.rect).map(|r| r.top() - 30.0);
                self.go = Some((w.page, y));
                self.reveal_only = true;
                return;
            }
        }
    }

    fn set_value(&mut self, fi: usize, v: String) {
        let v = crate::pdfjs::filter_keys(&self.fields[fi], v);
        self.fields[fi].value = v;
        if self.orig.get(fi) == Some(&self.fields[fi].value) {
            self.changed.remove(&fi);
        } else {
            self.changed.insert(fi);
        }
        self.recalc();
    }
}

/// Aplica una transformación [a b c d e f] a un punto.
fn apply(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn invert(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
}

/// Lo que hay debajo del ratón, encima de la página.
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Stamp(usize, Grab),
    StampClose(usize),
    Widget(usize),
    Link(usize),
}

/// El fondo de los campos que se pueden rellenar (el azul claro de siempre).
const FIELD_BG: Color32 = Color32::from_rgba_premultiplied(40, 75, 160, 52);
const FIELD_HOVER: Color32 = Color32::from_rgba_premultiplied(55, 100, 210, 80);

impl PdfView {
    fn ids(&self) -> (Id, Id, Id) {
        (Id::unique(("pdf-edit", &self.file)), Id::unique(("pdf-find", &self.file)), Id::unique(("pdf-page", &self.file)))
    }

    /// Recoge lo que han hecho los otros hilos.
    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((page, width, res)) = self.rx.try_recv() {
            if width % 64 != 0 {
                self.thumb_pending.remove(&page);
                if let Ok(img) = res {
                    self.thumbs.insert(page, ctx.load_texture(format!("{}#t{page}", self.path.display()), img, TextureOptions::LINEAR));
                }
                continue;
            }
            self.pending.remove(&page);
            match res {
                Ok(img) => {
                    let tex = ctx.load_texture(format!("{}#{page}", self.path.display()), img, TextureOptions::LINEAR);
                    self.textures.insert(page, (tex, width));
                }
                Err(e) => self.error = Some(e),
            }
        }
        while let Ok((page, res)) = self.trx.try_recv() {
            self.text_pending.remove(&page);
            match res {
                Some(pt) => {
                    self.texts.insert(page, pt);
                }
                None => self.no_text = true,
            }
        }
        if let Some(Ok(res)) = self.srx.as_ref().map(|rx| rx.try_recv()) {
            self.srx = None;
            if let Ok(inside) = res {
                self.apply_inside(inside);
            }
        }
        let current = self.current;
        let mut jump = None;
        if let Some(f) = self.find.as_mut() {
            if let Some(rx) = &f.rx {
                let mut finished = false;
                loop {
                    match rx.try_recv() {
                        Ok((page, hits)) => {
                            f.done += 1;
                            f.hits.extend(hits.into_iter().map(|(lo, hi, r)| (page, lo, hi, r)));
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(_) => {
                            finished = true;
                            break;
                        }
                    }
                }
                if finished {
                    f.rx = None;
                }
                // La primera desde la página por la que se va, en cuanto aparece.
                if f.cur.is_none() {
                    if let Some(k) = f.hits.iter().position(|h| h.0 >= current).or_else(|| (f.rx.is_none() && !f.hits.is_empty()).then_some(0)) {
                        f.cur = Some(k);
                        jump = Some((f.hits[k].0, f.hits[k].3.top()));
                    }
                }
            }
        }
        if let Some((page, y)) = jump {
            self.go = Some((page, Some(y)));
            self.reveal_only = true;
        }
    }

    fn apply_inside(&mut self, inside: Inside) {
        let s = inside.s;
        if s.bare.is_some() {
            // Ya sin los campos: se vuelven a dibujar.
            self.redraw();
        }
        self.geom = inside.geom;
        self.links = s.links;
        self.outline = s.outline;
        self.xfa = s.xfa;
        self.orig = s.fields.iter().map(|f| f.value.clone()).collect();
        self.fields = s.fields;
        self.widgets = s.widgets;
        self.changed.clear();
        self.focus = None;
        self.annots = s.annots;
        self.annot_sel = None;
        self.encrypted |= s.encrypted;
        self.calc_order = s.calc_order;
        self.labels = s.labels;
        self.layers_off.retain(|id| s.layers.iter().any(|l| l.id == *id));
        self.layers = s.layers;
        self.attachments = s.attachments;
        self.bare = s.bare.map(std::sync::Arc::new);
    }

    /// Vuelve a buscar (en otro hilo, página a página).
    fn start_find(&mut self, ctx: &egui::Context) {
        let (pages, rot) = (self.pages, self.view_rot);
        let path = self.path.clone();
        let Some(f) = self.find.as_mut() else { return };
        f.searched = f.query.clone();
        f.hits.clear();
        f.cur = None;
        f.done = 0;
        f.rx = None;
        if f.query.trim().is_empty() {
            return;
        }
        let (tx, rx) = channel();
        f.rx = Some(rx);
        let (q, ctx) = (f.query.clone(), ctx.clone());
        std::thread::spawn(move || {
            for n in 1..=pages {
                let hits = page_texts(&path, n, n, rot).and_then(|mut v| v.pop()).map(|pt| find_in(&pt.words, &q)).unwrap_or_default();
                if tx.send((n, hits)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    /// Dibuja el lector: la barra, el índice y las páginas. `keys`: el teclado es suyo.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, keys: bool) -> bool {
        let t = &lk.t;
        let ctx = ui.ctx().clone();
        if self.locked {
            self.locked_ui(ui, rect, lk);
            return false;
        }
        self.receive(&ctx);
        self.tick_jobs(&ctx);
        self.tick_sigs();
        self.tick_autosave(ui.input(|i| i.time), &ctx);
        self.tick_disk(ui.input(|i| i.time));
        self.tick_layers();
        self.tick_tiles(&ctx);
        self.tick_ocr(&ctx);
        // Con la vista girada no se anota ni se cambia (los sitios serían los de la vista).
        if self.view_rot != 0 && self.mode != Mode::Select {
            self.mode = Mode::Select;
            self.notice = Some((tr("Para anotar o cambiar el PDF, pon antes la vista derecha (Girar la vista)").into_owned(), true));
        }
        if self.read_mode && ui.input(|i| i.key_pressed(Key::Escape)) && !self.typing(&ctx) && self.placing.is_none() {
            self.ask = Some(PdfAsk::LeaveReadMode);
        }
        if std::mem::take(&mut self.need_scale) {
            self.ask = Some(PdfAsk::Scale);
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.bg);
        if self.pages == 0 {
            let resp = ui.interact(rect, ui.scope_id().with(("pdf", &self.file)), Sense::click());
            let msg = self.error.clone().unwrap_or_else(|| "PDF vacío".into());
            p.text(rect.center(), Align2::CENTER_CENTER, tr(&format!("No se pudo abrir el PDF: {msg}")), ui_font(lk.size), t.red);
            return resp.clicked();
        }
        let clicked = self.pages_ui(ui, rect, lk, interactive, keys && !self.typing(&ctx));
        self.recover_ui(ui, rect, lk);
        clicked
    }

    /// Se está escribiendo en una caja suya (un campo, buscar, la página).
    fn typing(&self, ctx: &egui::Context) -> bool {
        let (edit_id, find_id, page_id) = self.ids();
        self.box_has_focus(ctx) || ctx.memory(|m| m.focused().is_some_and(|f| f == edit_id || f == find_id || f == page_id))
    }

    /// Las páginas, una debajo de otra (o de dos en dos), con lo que va encima.
    fn pages_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, keys: bool) -> bool {
        let t = &lk.t;
        let ctx = ui.ctx().clone();
        let p = ui.painter_at(rect);
        let resp = ui.interact(rect, ui.scope_id().with(("pdf", &self.file)), Sense::click_and_drag());
        let sb = 10.0;
        let gap = 14.0;
        // Una página por fila, o dos (la 1 y la 2, la 3 y la 4…).
        let per = if self.two && self.pages > 1 { 2 } else { 1 };
        let rows = self.pages.div_ceil(per);
        let base_w = ((rect.width() - sb - 40.0 - gap * (per as f32 - 1.0)) / per as f32).clamp(120.0, 1000.0);
        let view_h = rect.height();
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.05)));
        // Hacia el tamaño pedido, frenando al llegar.
        if let Some(goal) = self.zoom_goal {
            let f = 1.0 - (-dt * 16.0).exp();
            let mut z = self.zoom * (goal / self.zoom).powf(f);
            if (goal / z).ln().abs() < 0.003 {
                z = goal;
                self.zoom_goal = None;
            }
            self.zoom_about(z, self.goal_at.unwrap_or(rect.center()), rect, base_w, per, gap, sb);
            ctx.request_repaint();
        }
        // El pellizco: el tamaño sigue a los dedos y, al soltarlos, sigue un
        // poco por su cuenta, frenando (como en Vista Previa).
        let pf = std::mem::replace(&mut self.pinch_f, 1.0);
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|m| rect.contains(*m));
        if (pf - 1.0).abs() > 1e-4 {
            self.zoom_goal = None;
            self.coast = false;
            let at = pointer.or(self.zoom_at).unwrap_or(rect.center());
            self.zoom_at = Some(at);
            let before = self.zoom;
            // Pasado el límite, cede cada vez menos (como una goma).
            self.pinch_raw += pf.ln();
            let z = rubber(self.pinch_raw, ZOOM_MIN.ln(), ZOOM_MAX.ln(), 0.22).exp();
            self.zoom_about(z, at, rect, base_w, per, gap, sb);
            let v = (self.zoom / before).ln() / dt.max(1.0 / 120.0);
            self.zoom_vel = self.zoom_vel * 0.4 + v * 0.6;
            ctx.request_repaint();
        } else if self.pinch_active {
            // Los dedos quietos: sin inercia al soltarlos.
            self.zoom_vel *= (-dt * 12.0).exp();
        }
        let outside = self.zoom < ZOOM_MIN - 1e-4 || self.zoom > ZOOM_MAX + 1e-4;
        if std::mem::take(&mut self.pinch_ended) {
            self.coast = self.zoom_vel.abs() > 0.35 && !outside;
            if !self.coast {
                self.zoom_vel = 0.0;
            }
            // Soltado más allá del límite: vuelve a él, suave.
            if outside {
                self.zoom_goal = Some(self.zoom.clamp(ZOOM_MIN, ZOOM_MAX));
                self.goal_at = self.zoom_at;
                ctx.request_repaint();
            }
        }
        if self.coast && !self.pinch_active {
            let at = self.zoom_at.unwrap_or(rect.center());
            let z = (self.zoom * (self.zoom_vel * dt).exp()).clamp(ZOOM_MIN, ZOOM_MAX);
            self.zoom_about(z, at, rect, base_w, per, gap, sb);
            self.zoom_vel *= (-dt * 11.0).exp();
            if self.zoom_vel.abs() < 0.05 || z <= ZOOM_MIN || z >= ZOOM_MAX {
                self.coast = false;
                self.zoom_vel = 0.0;
            }
            ctx.request_repaint();
        }
        let mut page_w = base_w * self.zoom;
        let mut page_h = page_w * self.ratio;
        // La página entera (o las dos): que quepa de alto y de ancho, y arriba la fila de la que se ve.
        if std::mem::take(&mut self.fit) {
            let row = (self.current.max(1) - 1) / per;
            self.zoom = ((view_h - gap * 2.0) / (base_w * self.ratio)).min(1.0).clamp(ZOOM_MIN, ZOOM_MAX);
            self.zoom_goal = None;
            self.zoom_t = f64::NAN;
            page_w = base_w * self.zoom;
            page_h = page_w * self.ratio;
            self.scroll = row as f32 * (page_h + gap);
        }
        // Ir a una página (un enlace, el índice, lo buscado…).
        if let Some((page, y)) = self.go.take() {
            let row = (page.clamp(1, self.pages) - 1) / per;
            let (_, ph) = self.page_size(page);
            let top = row as f32 * (page_h + gap);
            let target = top + y.map(|y| (y * page_h / ph - view_h * 0.25).max(0.0)).unwrap_or(0.0);
            let at = top + y.map(|y| y * page_h / ph).unwrap_or(0.0);
            if !std::mem::take(&mut self.reveal_only) || at < self.scroll + 10.0 || at > self.scroll + view_h - 60.0 {
                self.scroll = target;
            }
        }
        let scroll_before = self.scroll;
        let mut grabbing = self.grab.is_some();
        if interactive && ui.rect_contains_pointer(rect) {
            let (delta, zd) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            if (zd - 1.0).abs() > 0.001 {
                // El pellizco y Ctrl+rueda: el tamaño sigue a los dedos, y lo
                // que está bajo el ratón se queda bajo el ratón.
                self.zoom_goal = None;
                let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());
                self.zoom_about((self.zoom * zd).clamp(ZOOM_MIN, ZOOM_MAX), at, rect, base_w, per, gap, sb);
                page_w = base_w * self.zoom;
                page_h = page_w * self.ratio;
            } else {
                self.scroll -= delta.y;
                self.scroll_x -= delta.x;
                // Con dos dedos en el touchpad: la velocidad, para la inercia al soltarlos.
                let (fingers, lifted) = ui.input(|i| {
                    let mut d = egui::Vec2::ZERO;
                    let mut lifted = false;
                    for e in &i.events {
                        if let egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase, modifiers, source } = e {
                            if modifiers.ctrl || modifiers.command || *source == egui::MouseWheelSource::Momentum {
                                continue;
                            }
                            if *phase == egui::TouchPhase::End {
                                lifted = true;
                            } else {
                                d += *delta;
                            }
                        }
                    }
                    (d, lifted)
                });
                if fingers != egui::Vec2::ZERO {
                    self.scroll_coast = false;
                    self.scroll_touch = true;
                    let v = fingers / dt.max(1.0 / 240.0);
                    self.scroll_vel = if now - self.scroll_t > 0.1 { v } else { self.scroll_vel * 0.3 + v * 0.7 };
                    self.scroll_t = now;
                }
                if lifted {
                    self.scroll_touch = false;
                    // Solo si iba moviéndose al soltar (no si los dedos se quedaron quietos).
                    self.scroll_coast = now - self.scroll_t < 0.08 && self.scroll_vel.length() > 120.0;
                }
            }
            // Arrastrar mueve la página, salvo que se esté eligiendo texto o
            // moviendo una firma (con el botón del medio, siempre).
            if resp.dragged_by(PointerButton::Middle) || (resp.dragged_by(PointerButton::Primary) && !self.selecting && !grabbing && (self.mode == Mode::Select || !self.editable)) {
                self.scroll -= resp.drag_delta().y;
                self.scroll_x -= resp.drag_delta().x;
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        // La inercia: sigue deslizándose y frena poco a poco (un clic la para).
        if self.scroll_coast {
            if ui.input(|i| i.pointer.any_pressed()) {
                self.scroll_coast = false;
            } else {
                self.scroll -= self.scroll_vel.y * dt;
                self.scroll_x -= self.scroll_vel.x * dt;
                self.scroll_vel *= (-dt * 3.2).exp();
                if self.scroll_vel.length() < 20.0 {
                    self.scroll_coast = false;
                }
                ctx.request_repaint();
            }
        }
        let (x, max_sx) = row_x(rect, page_w, per, gap, sb, self.scroll_x);
        self.scroll_x = self.scroll_x.clamp(0.0, max_sx);
        if self.zoom_t.is_nan() {
            self.zoom_t = now;
        }
        // Quieto un momento: ya se pueden dibujar las páginas a su tamaño.
        let settled = now - self.zoom_t > 0.15;
        if !settled {
            ctx.request_repaint_after(std::time::Duration::from_millis(160));
        }
        let total = rows as f32 * (page_h + gap) + gap;
        let max_scroll = (total - view_h).max(0.0);
        // Pasado el principio o el final: con los dedos (o la inercia) la
        // página se estira con resistencia; al soltar, vuelve con un muelle.
        let band = (view_h * 0.2).max(60.0);
        let over = |y: f32| if y < 0.0 { y } else if y > max_scroll { y - max_scroll } else { 0.0 };
        let (o_new, o_old) = (over(self.scroll), over(scroll_before));
        // Los dedos quietos no avisan: se espera a que se levanten (y, por si
        // eso no llegara, un segundo).
        let touching = self.scroll_touch && now - self.scroll_t < 1.0;
        let edge = |o: f32| if o < 0.0 { o } else { max_scroll + o };
        if o_new != 0.0 && (touching || self.scroll_coast) {
            let prev = if o_old * o_new > 0.0 { o_old } else { 0.0 };
            let extra = o_new - prev;
            let o = if extra * o_new > 0.0 { prev + extra * 0.5 * (1.0 - prev.abs() / band).clamp(0.0, 1.0).powi(2) } else { o_new };
            self.scroll = edge(o);
            if self.scroll_coast {
                // La inercia choca con el borde: frena en seco y vuelve.
                self.scroll_vel.y *= (-dt * 30.0).exp();
                if self.scroll_vel.y.abs() < 40.0 {
                    self.scroll_coast = false;
                }
            }
            ctx.request_repaint();
        } else if o_new != 0.0 && o_old != 0.0 {
            let o = if o_new.abs() < o_old.abs() { o_new } else { o_old } * (-dt * 14.0).exp();
            self.scroll = if o.abs() < 0.5 { if o_new < 0.0 { 0.0 } else { max_scroll } } else { edge(o) };
            ctx.request_repaint();
        } else {
            self.scroll = self.scroll.clamp(0.0, max_scroll);
        }
        let banded = self.scroll;
        let geo = Geo { left: x, top: rect.top() + gap - self.scroll, page_w, page_h, gap, per };
        let first_row = ((self.scroll - gap) / (page_h + gap)).floor().max(0.0) as usize;
        let last_row = (((self.scroll + view_h) / (page_h + gap)).floor() as usize).min(rows - 1);
        let first = first_row * per;
        let last = ((last_row + 1) * per).min(self.pages) - 1;
        let (pressed, down, shift, mouse) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift, i.pointer.latest_pos()));
        let bar = self.bar_rect(rect, lk);
        let inside = mouse.filter(|m| interactive && rect.contains(*m) && m.x < rect.right() - sb && resp.contains_pointer() && !bar.is_some_and(|b| b.contains(*m)) && !self.hint_r.is_some_and(|b| b.contains(*m)));
        let mut started = false;
        // Con una herramienta (anotar, tachar, medir…), el ratón es suyo.
        let tooled = interactive && self.placing.is_none() && self.grab.is_none() && self.editable && self.tool_input(ui, &geo, inside);
        if tooled {
            grabbing = true;
            started |= pressed && inside.is_some();
        }
        let hot = inside.filter(|_| !tooled).and_then(|m| self.hit(m, &geo, first, last));
        // Mover o agrandar una firma puesta.
        if pressed {
            if let Some(Hit::Stamp(i, g)) = hot.filter(|_| self.placing.is_none()) {
                self.grab = Some((i, g));
                self.stamp_sel = Some(i);
                grabbing = true;
                started = true;
            }
        }
        if let Some((i, g)) = self.grab {
            if down && i < self.stamps.len() {
                let (w, _) = self.page_size(self.stamps[i].page);
                let d = ui.input(|inp| inp.pointer.delta()) * (w / page_w.max(1.0));
                let s = &mut self.stamps[i];
                match g {
                    Grab::Move => s.r = s.r.translate(d),
                    Grab::Resize => {
                        let k = s.r.height() / s.r.width().max(1.0);
                        let nw = (s.r.width() + d.x).max(24.0);
                        s.r = Rect::from_min_size(s.r.min, vec2(nw, nw * k));
                    }
                }
                ctx.set_cursor_icon(if g == Grab::Move { egui::CursorIcon::Grabbing } else { egui::CursorIcon::ResizeNwSe });
            } else {
                self.grab = None;
            }
        }
        // Elegir texto con el ratón: arrastrar, doble clic (la palabra),
        // triple (la línea) y Mayús+clic (hasta ahí). No sobre un campo, un
        // enlace o una firma, ni mientras se pone una.
        let free = hot.is_none() && self.placing.is_none() && !grabbing;
        if let Some(m) = mouse.filter(|_| interactive) {
            if pressed && free && inside.is_some() {
                started = true;
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(m);
                match self.word_at(origin, &geo) {
                    Some(at) => {
                        self.selecting = true;
                        match self.sel.as_mut().filter(|_| shift) {
                            Some(sel) => sel.1 = at,
                            None => {
                                self.sel = None;
                                self.press = Some((at, origin));
                            }
                        }
                    }
                    None => {
                        self.selecting = false;
                        self.sel = None;
                        self.press = None;
                    }
                }
            }
            if self.selecting && (down || ui.input(|i| i.pointer.primary_released())) {
                if let Some((anchor, from)) = self.press {
                    if self.sel.is_none() && (m - from).length() > 3.0 {
                        self.sel = Some((anchor, anchor));
                    }
                }
                if let (Some(at), Some(sel)) = (self.word_at(m, &geo), self.sel.as_mut()) {
                    sel.1 = at;
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                // Arrastrar fuera de la vista la desplaza.
                if m.y < rect.top() {
                    self.scroll -= ((rect.top() - m.y) * 0.3).clamp(4.0, 40.0);
                } else if m.y > rect.bottom() {
                    self.scroll += ((m.y - rect.bottom()) * 0.3).clamp(4.0, 40.0);
                }
                ui.ctx().request_repaint();
            } else if !down && free && inside.is_some() && self.word_at(m, &geo).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if free && (resp.double_clicked() || resp.triple_clicked()) {
                if let Some((pg, k)) = self.word_at(m, &geo) {
                    let (mut a, mut b) = (k, k);
                    if let Some(pt) = self.texts.get(&pg).filter(|_| resp.triple_clicked()) {
                        while a > 0 && same_line(&pt.words[a - 1], &pt.words[a]) {
                            a -= 1;
                        }
                        while b + 1 < pt.words.len() && same_line(&pt.words[b], &pt.words[b + 1]) {
                            b += 1;
                        }
                    }
                    self.sel = Some(((pg, a), (pg, b)));
                }
            }
        }
        if !down {
            // Resaltar (o subrayar, o tachar) con lo elegido al soltar.
            if let (true, Mode::Annot(tool @ (crate::pdfops::Tool::Highlight | crate::pdfops::Tool::Underline | crate::pdfops::Tool::Strike))) = (self.selecting && self.sel.is_some(), self.mode) {
                self.mark_selection(tool);
            }
            self.selecting = false;
        }
        // Lo que hay debajo del ratón: la mano en enlaces y casillas, y su ayuda.
        if !self.selecting && !grabbing {
            match hot {
                Some(Hit::Link(i)) => {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    if let Target::Uri(u) = &self.links[i].to {
                        resp.clone().on_hover_text_at_pointer(u.clone());
                    }
                }
                Some(Hit::Widget(i)) => {
                    let f = &self.fields[self.widgets[i].field];
                    ctx.set_cursor_icon(if matches!(f.kind, Kind::Text { .. }) { egui::CursorIcon::Text } else { egui::CursorIcon::PointingHand });
                    let tip = match (&f.kind, &f.tip) {
                        (Kind::Sig, _) => Some(tr("Pulsa para poner tu firma").into_owned()),
                        (_, Some(t)) if !t.trim().is_empty() => Some(t.clone()),
                        _ => None,
                    };
                    if let Some(tip) = tip {
                        resp.clone().on_hover_text_at_pointer(tip);
                    }
                }
                Some(Hit::Stamp(_, Grab::Move)) => ctx.set_cursor_icon(egui::CursorIcon::Grab),
                Some(Hit::Stamp(_, Grab::Resize)) => ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe),
                Some(Hit::StampClose(_)) => ctx.set_cursor_icon(egui::CursorIcon::PointingHand),
                None => {}
            }
        }
        // Un clic: soltar la firma que se está poniendo, o lo que haya debajo.
        if resp.clicked() {
            if let Some(m) = inside {
                if let Some(mut s) = self.placing.take() {
                    let i = self.page_at(m, &geo);
                    let pr = geo.page_rect(i);
                    let (w, h) = self.page_size(i + 1);
                    let at = pos2((m.x - pr.left()) * w / page_w, (m.y - pr.top()) * h / page_h);
                    let size = s.r.size();
                    let mut r = Rect::from_center_size(at, size);
                    r = r.translate(vec2((-r.left()).max(0.0) + (w - r.right()).min(0.0), (-r.top()).max(0.0) + (h - r.bottom()).min(0.0)));
                    s.page = i + 1;
                    s.r = r;
                    self.stamps.push(s);
                    self.stamp_sel = Some(self.stamps.len() - 1);
                } else {
                    match hot {
                        Some(Hit::Widget(i)) => self.press_widget(i, &ctx),
                        Some(Hit::Link(i)) => {
                            let to = self.links[i].to.clone();
                            self.follow(&to);
                        }
                        Some(Hit::StampClose(i)) => {
                            self.stamps.remove(i);
                            self.stamp_sel = None;
                        }
                        Some(Hit::Stamp(..)) => {}
                        None => {
                            self.stamp_sel = None;
                            // Una anotación: se elige (y se ve su comentario).
                            if self.mode == Mode::Select && !tooled {
                                self.annot_sel = self.annot_at(m, &geo, first, last);
                                if let Some(i) = self.annot_sel {
                                    self.annot_text = self.annots[i].text.clone();
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut want_copy = false;
        if keys {
            let step = page_h + gap;
            ui.input(|i| {
                for ev in &i.events {
                    // Ctrl+C y Ctrl+A: copiar lo elegido y elegirlo todo.
                    if matches!(ev, egui::Event::Copy | egui::Event::Cut) {
                        want_copy = true;
                    }
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                        if *key == Key::A && modifiers.command && !modifiers.shift && !modifiers.alt {
                            self.want_all = true;
                        }
                        // Alt+←: volver de donde llevó un enlace.
                        if *key == Key::ArrowLeft && modifiers.alt && !modifiers.ctrl {
                            if let Some(s) = self.back.pop() {
                                self.scroll = s;
                            }
                        }
                        if modifiers.ctrl || modifiers.alt {
                            continue;
                        }
                        match key {
                            Key::ArrowDown => self.scroll += 60.0,
                            Key::ArrowUp => self.scroll -= 60.0,
                            Key::PageDown | Key::Space | Key::ArrowRight => self.scroll += step.min(view_h * 0.9),
                            Key::PageUp | Key::ArrowLeft => self.scroll -= step.min(view_h * 0.9),
                            Key::Home => self.scroll = 0.0,
                            Key::End => self.scroll = f32::MAX,
                            Key::Escape if self.placing.is_some() => self.placing = None,
                            Key::Escape if self.drawing.is_some() || self.measure_from.is_some() => {
                                self.drawing = None;
                                self.measure_from = None;
                            }
                            Key::Escape if self.mode != Mode::Select => self.mode = Mode::Select,
                            Key::Escape => {
                                self.stamp_sel = None;
                                self.annot_sel = None;
                            }
                            Key::Delete | Key::Backspace => {
                                if let Some(k) = self.stamp_sel.take().filter(|k| *k < self.stamps.len()) {
                                    self.stamps.remove(k);
                                } else if let Some(a) = self.annot_sel.take() {
                                    self.delete_annot_later = Some(a);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            });
        }
        if std::mem::take(&mut self.want_all) {
            self.sel = Some(((1, 0), (self.pages, usize::MAX)));
        }
        if want_copy {
            if let Some(text) = self.selected_text() {
                ctx.copy_text(text);
            }
        }
        if interactive && resp.secondary_clicked() {
            started = true;
            let at = resp.interact_pointer_pos().or(mouse).unwrap_or(rect.center());
            self.context = Some(ViewMenu { at, copy: self.selected_text(), pdf: self.editable, ..Default::default() });
        }
        // Las teclas no estiran el borde.
        if self.scroll != banded {
            self.scroll = self.scroll.clamp(0.0, max_scroll);
        }
        let geo = Geo { left: x, top: rect.top() + gap - self.scroll, page_w, page_h, gap, per };
        let sel = self.selection();
        let sel_col = alpha(t.accent, 0.35);
        self.current = (((self.scroll + view_h * 0.4) / (page_h + gap)).floor() as usize).min(rows - 1) * per + 1;
        let want = ((page_w * ctx.pixels_per_point() / 64.0).ceil() * 64.0).clamp(128.0, 4096.0) as u32;
        let full_w = ((page_w * ctx.pixels_per_point() / 64.0).ceil() * 64.0).min(60_000.0) as u32;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for i in first..=last {
            let page = i + 1;
            let r = geo.page_rect(i);
            p.rect_filled(r.translate(vec2(0.0, 2.0)).expand(1.0), 2.0, Color32::from_black_alpha(60));
            p.rect_filled(r, 0.0, Color32::WHITE);
            match self.textures.get(&page) {
                Some((tex, width)) => {
                    p.image(tex.id(), r, uv, Color32::WHITE);
                    if *width != want && settled {
                        self.request(page, want, &ctx);
                    }
                }
                None => {
                    p.text(r.center(), Align2::CENTER_CENTER, tr(&format!("Página {page}…")), ui_font(lk.size), Color32::from_gray(120));
                    self.request(page, want, &ctx);
                }
            }
            // Con más aumento del que cabe en la imagen de la página, lo que se ve, aparte y nítido.
            if full_w > want {
                if let Some((id, sr)) = self.tile(page, r, rect, full_w, settled, &ctx) {
                    p.image(id, sr, uv, Color32::WHITE);
                }
            }
            // Lo elegido de esta página, palabra a palabra (y los huecos entre ellas).
            self.request_text(page, &ctx);
            if let (Some((a, b)), Some(pt)) = (sel.filter(|(a, b)| page >= a.0 && page <= b.0), self.texts.get(&page)) {
                let (sx, sy) = (page_w / pt.w.max(1.0), page_h / pt.h.max(1.0));
                let lo = if page == a.0 { a.1 } else { 0 };
                let hi = if page == b.0 { b.1 } else { usize::MAX };
                for k in lo..pt.words.len().min(hi.saturating_add(1)) {
                    let w = &pt.words[k];
                    let mut right = w.r.right();
                    if let Some(next) = pt.words.get(k + 1).filter(|n| k < hi && same_line(w, n) && n.r.left() > right) {
                        right = next.r.left();
                    }
                    let wr = Rect::from_min_max(pos2(r.left() + w.r.left() * sx, r.top() + w.r.top() * sy), pos2(r.left() + right * sx, r.top() + w.r.bottom() * sy));
                    p.rect_filled(wr.expand2(vec2(0.0, 1.0)), 0.0, sel_col);
                }
            }
            // Lo buscado: todo en amarillo y lo de ahora, más fuerte.
            if let (Some(f), Some(pt)) = (&self.find, self.texts.get(&page)) {
                let (sx, sy) = (page_w / pt.w.max(1.0), page_h / pt.h.max(1.0));
                for (k, (pg, _, _, hr)) in f.hits.iter().enumerate().filter(|(_, h)| h.0 == page) {
                    let _ = pg;
                    let sr = Rect::from_min_max(pos2(r.left() + hr.left() * sx, r.top() + hr.top() * sy), pos2(r.left() + hr.right() * sx, r.top() + hr.bottom() * sy));
                    let cur = f.cur == Some(k);
                    p.rect_filled(sr.expand(1.0), 2.0, if cur { Color32::from_rgba_unmultiplied(255, 140, 0, 130) } else { Color32::from_rgba_unmultiplied(255, 220, 0, 100) });
                }
            }
        }
        self.paint_fields(ui, &p, &geo, first, last, hot);
        // Las firmas puestas, y la que sigue al ratón.
        for (k, s) in self.stamps.iter().enumerate().filter(|(_, s)| s.page >= first + 1 && s.page <= last + 1) {
            let sr = self.to_screen(s.page, s.r, &geo);
            p.image(s.tex.id(), sr, uv, Color32::WHITE);
            if self.stamp_sel == Some(k) || hot.is_some_and(|h| matches!(h, Hit::Stamp(j, _) | Hit::StampClose(j) if j == k)) {
                p.rect_stroke(sr, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Outside);
            }
            if self.stamp_sel == Some(k) {
                let (handle, close) = stamp_handles(sr);
                p.rect_filled(handle, 2.0, t.accent);
                p.circle_filled(close.center(), close.width() * 0.5, t.red);
                let c = close.center();
                let d = close.width() * 0.22;
                p.line_segment([c - vec2(d, d), c + vec2(d, d)], Stroke::new(1.8, Color32::WHITE));
                p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.8, Color32::WHITE));
            }
        }
        if let (Some(s), Some(m)) = (&self.placing, inside) {
            let i = self.page_at(m, &geo);
            let (w, _) = self.page_size(i + 1);
            let size = s.r.size() * (page_w / w);
            let sr = Rect::from_center_size(m, size);
            p.image(s.tex.id(), sr, uv, Color32::from_white_alpha(200));
            p.rect_stroke(sr, 0.0, Stroke::new(1.0, alpha(t.accent, 0.8)), StrokeKind::Outside);
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if self.placing.is_some() {
            let msg = tr("Pulsa donde quieras poner la firma (Esc para dejarlo)");
            let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 30.0), vec2(text_w(&p, &msg, ui_font(lk.size)) + 30.0, lk.size * 2.2));
            p.rect_filled(r, lk.radius, t.raised);
            p.text(r.center(), Align2::CENTER_CENTER, msg, ui_font(lk.size), t.fg);
        }
        self.overlays(ui, &p, &geo, first, last, lk);
        if let Some(a) = self.delete_annot_later.take() {
            self.delete_annot(a);
        }
        self.edit_ui(ui, &geo, first, last, lk);
        self.choice_ui(ui, &geo, first, last);
        self.box_ui(ui, &geo, first, last, lk);
        if let Some(b) = bar {
            self.bar_ui(ui, b, lk);
        }
        self.hint_ui(ui, rect, lk);
        self.ocr_overlay(ui, &geo, first, last, rect, lk);
        // Las de al lado, por adelantado; las lejanas se sueltan.
        for page in [last + 2, first.max(1)] {
            if page >= 1 && page <= self.pages && !self.textures.contains_key(&page) {
                self.request(page, want, &ctx);
            }
        }
        let cur = self.current;
        self.textures.retain(|pg, _| pg.abs_diff(cur) <= 8);
        self.tiles.retain(|pg, _| *pg >= first + 1 && *pg <= last + 1);
        self.texts.retain(|pg, _| pg.abs_diff(cur) <= 8);
        // La barra de desplazamiento.
        if max_scroll > 0.0 {
            let track = Rect::from_min_max(pos2(rect.right() - sb, rect.top()), rect.max);
            let th = (view_h * view_h / total).max(28.0);
            let span = (view_h - th).max(1.0);
            let r = ui.interact(track, ui.scope_id().with(("pdf-sb", &self.file)), Sense::click_and_drag());
            if r.dragged() {
                self.scroll = (self.scroll + r.drag_delta().y * max_scroll / span).clamp(0.0, max_scroll);
            } else if r.clicked() {
                if let Some(pp) = r.interact_pointer_pos() {
                    self.scroll = ((pp.y - track.top() - th * 0.5) / span * max_scroll).clamp(0.0, max_scroll);
                }
            }
            let thumb = Rect::from_min_size(pos2(track.left() + 2.0, track.top() + span * (self.scroll / max_scroll).clamp(0.0, 1.0)), vec2(sb - 4.0, th));
            ui.painter_at(track).rect_filled(thumb, 3.0, if r.hovered() || r.dragged() { t.muted } else { t.border });
        }
        // Y la de lo ancho, cuando la página no cabe.
        if max_sx > 0.0 {
            let view_w = rect.width() - sb;
            let track = Rect::from_min_max(pos2(rect.left(), rect.bottom() - sb), pos2(rect.right() - sb, rect.bottom()));
            let tw = (view_w * view_w / (view_w + max_sx)).max(28.0);
            let span = (view_w - tw).max(1.0);
            let r = ui.interact(track, ui.scope_id().with(("pdf-sbx", &self.file)), Sense::click_and_drag());
            if r.dragged() {
                self.scroll_x = (self.scroll_x + r.drag_delta().x * max_sx / span).clamp(0.0, max_sx);
            } else if r.clicked() {
                if let Some(pp) = r.interact_pointer_pos() {
                    self.scroll_x = ((pp.x - track.left() - tw * 0.5) / span * max_sx).clamp(0.0, max_sx);
                }
            }
            let thumb = Rect::from_min_size(pos2(track.left() + span * self.scroll_x / max_sx, track.top() + 2.0), vec2(tw, sb - 4.0));
            ui.painter_at(track).rect_filled(thumb, 3.0, if r.hovered() || r.dragged() { t.muted } else { t.border });
        }
        resp.clicked() || resp.drag_started() || started
    }

    /// Qué hay en ese punto, encima de las páginas que se ven (de `first` a `last`, desde 0).
    fn hit(&self, m: Pos2, geo: &Geo, first: usize, last: usize) -> Option<Hit> {
        let shown = |page: usize| page > first && page <= last + 1;
        for (i, s) in self.stamps.iter().enumerate().rev().filter(|(_, s)| shown(s.page)) {
            let sr = self.to_screen(s.page, s.r, geo);
            if self.stamp_sel == Some(i) {
                let (handle, close) = stamp_handles(sr);
                if close.expand(3.0).contains(m) {
                    return Some(Hit::StampClose(i));
                }
                if handle.expand(4.0).contains(m) {
                    return Some(Hit::Stamp(i, Grab::Resize));
                }
            }
            if sr.contains(m) {
                return Some(Hit::Stamp(i, Grab::Move));
            }
        }
        if self.editable {
            for (i, w) in self.widgets.iter().enumerate().filter(|(_, w)| shown(w.page)) {
                if self.fields[w.field].readonly {
                    continue;
                }
                if self.pdf_rect(w.page, &w.rect).is_some_and(|r| self.to_screen(w.page, r, geo).contains(m)) {
                    return Some(Hit::Widget(i));
                }
            }
        }
        for (i, l) in self.links.iter().enumerate().filter(|(_, l)| shown(l.page)) {
            if self.pdf_rect(l.page, &l.rect).is_some_and(|r| self.to_screen(l.page, r, geo).contains(m)) {
                return Some(Hit::Link(i));
            }
        }
        None
    }

    /// Se ha pulsado en un campo: escribir, marcar, elegir o firmar.
    fn press_widget(&mut self, wi: usize, ctx: &egui::Context) {
        let fi = self.widgets[wi].field;
        let on = self.widgets[wi].on.clone();
        match self.fields[fi].kind.clone() {
            Kind::Text { .. } => {
                self.focus = Some(wi);
                self.focus_new = true;
            }
            Kind::Check => {
                let v = if self.fields[fi].value == on { String::new() } else { on };
                self.set_value(fi, v);
            }
            Kind::Radio => self.set_value(fi, on),
            Kind::Choice { .. } => self.choice_open = Some((wi, ctx.cumulative_pass_nr())),
            Kind::Sig => {
                self.sign_target = Some(wi);
                match self.sign_image.clone().filter(|p| p.is_file()) {
                    Some(img) => {
                        let _ = self.begin_stamp(&img, ctx);
                    }
                    None => self.ask = Some(PdfAsk::PickSignature),
                }
            }
        }
    }

    /// Lo escrito en los campos (los dibuja Cid, no el PDF).
    fn paint_fields(&self, ui: &Ui, p: &egui::Painter, geo: &Geo, first: usize, last: usize, hot: Option<Hit>) {
        for (wi, w) in self.widgets.iter().enumerate().filter(|(_, w)| w.page > first && w.page <= last + 1) {
            let Some(pr) = self.pdf_rect(w.page, &w.rect) else { continue };
            let sr = self.to_screen(w.page, pr, geo);
            if !ui.is_rect_visible(sr) {
                continue;
            }
            let f = &self.fields[w.field];
            // Lo de solo leer lo dibuja el PDF, salvo lo que se ha calculado ahora.
            let calc = f.readonly && self.changed.contains(&w.field);
            if f.readonly && !calc {
                continue;
            }
            if calc {
                p.rect_filled(sr, 0.0, Color32::WHITE);
            }
            let k = sr.height() / pr.height().max(0.1);
            if !f.readonly && self.editable {
                p.rect_filled(sr, 0.0, if hot == Some(Hit::Widget(wi)) { FIELD_HOVER } else { FIELD_BG });
            }
            if self.focus == Some(wi) {
                continue; // lo dibuja la caja de texto
            }
            let ink = Color32::BLACK;
            let cp = p.with_clip_rect(sr.intersect(p.clip_rect()));
            match &f.kind {
                Kind::Text { multi, comb, max, password } => {
                    if f.value.is_empty() {
                        continue;
                    }
                    let value = if *password { "•".repeat(f.value.chars().count()) } else { crate::pdfjs::shown(f) };
                    let pad = 2.0 * k;
                    if *comb && max.is_some() {
                        let n = max.unwrap_or(1).max(1);
                        let cell = sr.width() / n as f32;
                        let size = if f.size > 0.0 { f.size * k } else { (sr.height() * 0.68).min(cell * 1.1) };
                        for (i, ch) in value.chars().take(n).enumerate() {
                            cp.text(pos2(sr.left() + cell * (i as f32 + 0.5), sr.center().y), Align2::CENTER_CENTER, ch, FontId::proportional(size), ink);
                        }
                    } else if *multi {
                        let size = if f.size > 0.0 { f.size * k } else { (10.0 * k).min(sr.height() * 0.7) };
                        let g = ui.painter().layout(value, FontId::proportional(size), ink, (sr.width() - 2.0 * pad).max(1.0));
                        cp.galley(sr.min + vec2(pad, pad), g, ink);
                    } else {
                        let mut size = if f.size > 0.0 { f.size * k } else { (sr.height() * 0.7).min(12.0 * k) };
                        if f.size <= 0.0 {
                            let tw = text_w(p, &value, FontId::proportional(size));
                            if tw > sr.width() - 2.0 * pad {
                                size *= ((sr.width() - 2.0 * pad) / tw).max(0.3);
                            }
                        }
                        let (x, a) = match f.align {
                            1 => (sr.center().x, Align2::CENTER_CENTER),
                            2 => (sr.right() - pad, Align2::RIGHT_CENTER),
                            _ => (sr.left() + pad, Align2::LEFT_CENTER),
                        };
                        cp.text(pos2(x, sr.center().y), a, value, FontId::proportional(size), ink);
                    }
                }
                Kind::Check if f.value == w.on && !f.value.is_empty() => {
                    let b = Rect::from_center_size(sr.center(), Vec2::splat(sr.width().min(sr.height()) * 0.8));
                    let pts = [pos2(0.15, 0.55), pos2(0.4, 0.8), pos2(0.85, 0.2)].map(|q| pos2(b.left() + q.x * b.width(), b.top() + q.y * b.height()));
                    cp.line(pts.to_vec(), Stroke::new((b.width() * 0.14).max(1.2), ink));
                }
                Kind::Radio if f.value == w.on && !f.value.is_empty() => {
                    cp.circle_filled(sr.center(), sr.width().min(sr.height()) * 0.28, ink);
                }
                Kind::Choice { options, .. } => {
                    let shown = options.iter().find(|(e, _)| *e == f.value).map(|(_, d)| d.clone()).unwrap_or_else(|| f.value.clone());
                    let size = if f.size > 0.0 { f.size * k } else { (sr.height() * 0.7).min(12.0 * k) };
                    cp.text(pos2(sr.left() + 2.0 * k, sr.center().y), Align2::LEFT_CENTER, shown, FontId::proportional(size), ink);
                    if !f.readonly && self.editable {
                        let a = Rect::from_center_size(pos2(sr.right() - sr.height() * 0.5, sr.center().y), Vec2::splat(sr.height() * 0.5));
                        draw_icon(&cp, a, Icon::ChevronDown, Color32::from_gray(80), Color32::from_gray(80));
                    }
                }
                Kind::Sig => {
                    cp.rect_stroke(sr, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(40, 70, 150, 120)), StrokeKind::Inside);
                }
                _ => {}
            }
        }
    }

    /// La caja de texto del campo que se está escribiendo (con Tab, al siguiente).
    fn edit_ui(&mut self, ui: &mut Ui, geo: &Geo, first: usize, last: usize, lk: &Look) {
        let Some(wi) = self.focus.filter(|wi| *wi < self.widgets.len()) else { return };
        let (edit_id, _, _) = self.ids();
        let w = self.widgets[wi].clone();
        if w.page <= first || w.page > last + 1 {
            if !self.focus_new {
                self.focus = None;
            }
            return;
        }
        let Some(pr) = self.pdf_rect(w.page, &w.rect) else { return };
        let sr = self.to_screen(w.page, pr, geo);
        let k = sr.height() / pr.height().max(0.1);
        let fi = w.field;
        let Kind::Text { multi, comb, max, password } = self.fields[fi].kind.clone() else {
            self.focus = None;
            return;
        };
        let has = ui.memory(|m| m.has_focus(edit_id));
        let tab = if has {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                    Some(false)
                } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                    Some(true)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let size = {
            let f = &self.fields[fi];
            if f.size > 0.0 {
                f.size * k
            } else if multi {
                (10.0 * k).min(sr.height() * 0.7)
            } else {
                (sr.height() * 0.7).min(12.0 * k)
            }
        };
        let mut v = self.fields[fi].value.clone();
        ui.painter().rect_filled(sr, 0.0, Color32::from_rgb(236, 242, 255));
        ui.painter().rect_stroke(sr, 0.0, Stroke::new(1.5, lk.t.accent), StrokeKind::Outside);
        let pad = (2.0 * k).min(sr.width() * 0.2);
        let inner = sr.shrink2(vec2(pad, 0.0));
        let mut te = if multi { egui::TextEdit::multiline(&mut v) } else { egui::TextEdit::singleline(&mut v) };
        te = te
            .id(edit_id)
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(size))
            .text_color(Color32::BLACK)
            .desired_width(inner.width())
            .margin(egui::Margin::ZERO)
            .password(password)
            .align(if multi { Align2::LEFT_TOP } else { Align2::LEFT_CENTER });
        if let Some(m) = max.filter(|_| comb || max.is_some()) {
            te = te.char_limit(m);
        }
        // El cursor y lo elegido, que se vean sobre el blanco de la página.
        let old = ui.visuals().clone();
        ui.visuals_mut().text_cursor.stroke.color = Color32::BLACK;
        ui.visuals_mut().selection.bg_fill = Color32::from_rgb(170, 200, 255);
        ui.visuals_mut().selection.stroke.color = Color32::BLACK;
        let r = ui.put(inner, te);
        *ui.visuals_mut() = old;
        if std::mem::take(&mut self.focus_new) {
            r.request_focus();
        } else if !r.has_focus() && tab.is_none() {
            self.focus = None;
        }
        if v != self.fields[fi].value {
            self.set_value(fi, v);
        }
        if let Some(forward) = tab {
            self.focus_step(wi, forward);
        }
    }

    /// La lista desplegada de un campo de elegir.
    fn choice_ui(&mut self, ui: &mut Ui, geo: &Geo, first: usize, last: usize) {
        let Some((wi, opened)) = self.choice_open else { return };
        let Some(w) = self.widgets.get(wi).cloned() else {
            self.choice_open = None;
            return;
        };
        let Some(pr) = self.pdf_rect(w.page, &w.rect).filter(|_| w.page > first && w.page <= last + 1) else {
            self.choice_open = None;
            return;
        };
        let sr = self.to_screen(w.page, pr, geo);
        let ctx = ui.ctx().clone();
        let Kind::Choice { options, .. } = self.fields[w.field].kind.clone() else { return };
        let value = self.fields[w.field].value.clone();
        let mut picked = None;
        let area = egui::Area::new(Id::unique(("pdf-choice", &self.file))).order(egui::Order::Foreground).fixed_pos(sr.left_bottom()).show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(sr.width().max(140.0));
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (e, d) in &options {
                        let label = if d.trim().is_empty() { if e.trim().is_empty() { "—" } else { e.as_str() } } else { d.as_str() };
                        if ui.selectable_label(value == *e, label).clicked() {
                            picked = Some(e.clone());
                        }
                    }
                });
            });
        });
        if let Some(e) = picked {
            self.set_value(w.field, e);
            self.choice_open = None;
        } else if ctx.cumulative_pass_nr() > opened + 1 && ctx.input(|i| i.pointer.any_pressed() || i.key_pressed(Key::Escape)) && !area.response.contains_pointer() {
            self.choice_open = None;
        }
    }

    /// El índice (los marcadores del PDF) o las miniaturas de las páginas.
    pub fn side_ui(&mut self, ui: &mut Ui, r: Rect, lk: &Look) -> bool {
        let t = lk.t.clone();
        let p = ui.painter_at(r);
        let th = (lk.size * 2.2).round();
        let tabs = Rect::from_min_max(r.min, pos2(r.right(), r.top() + th));
        let mut clicked = false;
        let has_outline = !self.outline.is_empty();
        if !has_outline && self.side == SideTab::Outline {
            self.side = SideTab::Pages;
        }
        let mut labels: Vec<(SideTab, &str)> = if has_outline { vec![(SideTab::Outline, "Índice"), (SideTab::Pages, "Páginas")] } else { vec![(SideTab::Pages, "Páginas")] };
        if self.chrome {
            labels.push((SideTab::Comments, "Notas"));
            // Las firmas, si las hay (o si se han pedido desde el menú).
            if self.fields.iter().any(|f| matches!(f.kind, Kind::Sig)) || self.sigs.as_ref().is_some_and(|s| !s.is_empty()) || self.side == SideTab::Signatures {
                labels.push((SideTab::Signatures, "Firmas"));
            }
        }
        if !self.layers.is_empty() {
            labels.push((SideTab::Layers, "Capas"));
        }
        if !self.attachments.is_empty() || (self.chrome && self.side == SideTab::Attachments) {
            labels.push((SideTab::Attachments, "Adjuntos"));
        }
        if !labels.iter().any(|(tab, _)| *tab == self.side) {
            self.side = SideTab::Pages;
        }
        // Cada pestaña, de lo que ocupa su nombre (si no caben, todas un poco menos).
        let natural: Vec<f32> = labels.iter().map(|(_, l)| text_w(&p, &tr(l), ui_bold(lk.size * 0.9)) + 14.0).collect();
        let k_fit = ((tabs.width() - 8.0) / natural.iter().sum::<f32>()).min(1.0);
        let spare = ((tabs.width() - 8.0) - natural.iter().sum::<f32>()).max(0.0) / labels.len() as f32;
        let mut x = tabs.left() + 4.0;
        for (k, (tab, label)) in labels.iter().enumerate() {
            let tw = natural[k] * k_fit + spare;
            let br = Rect::from_min_size(pos2(x, tabs.top() + 4.0), vec2(tw - 4.0, th - 8.0));
            x += tw;
            let on = self.side == *tab;
            let resp = ui.interact(br, Id::unique(("pdf-side-tab", &self.file, k)), Sense::click());
            if on || resp.hovered() {
                p.rect_filled(br, lk.radius.min(br.height() * 0.5), if on { t.raised } else { mix(t.surface, t.raised, 0.5) });
            }
            let font = if on { ui_bold(lk.size * 0.9) } else { ui_font(lk.size * 0.9) };
            let text = crate::widgets::elide(&p, &tr(label), font.clone(), br.width() - 4.0);
            p.text(br.center(), Align2::CENTER_CENTER, text, font, if on { t.fg } else { t.muted });
            if resp.clicked() {
                self.side = *tab;
                clicked = true;
            }
            resp.on_hover_text(tr(match tab {
                SideTab::Outline => "Los marcadores del PDF",
                SideTab::Pages => "Las páginas: pulsa para ir, Ctrl+clic o Mayús+clic para elegir varias y arrástralas para cambiarlas de sitio",
                SideTab::Comments => "Los comentarios y anotaciones",
                SideTab::Signatures => "Las firmas electrónicas: si valen y quién firmó",
                SideTab::Layers => "Las capas del PDF: encenderlas y apagarlas",
                SideTab::Attachments => "Los ficheros que lleva dentro el PDF",
            }));
        }
        let mut list = Rect::from_min_max(pos2(r.left(), tabs.bottom()), pos2(r.right() - 1.0, r.bottom()));
        match self.side {
            SideTab::Comments => return self.comments_ui(ui, list, lk) || clicked,
            SideTab::Signatures => return self.sigs_ui(ui, list, lk) || clicked,
            SideTab::Layers => return self.layers_ui(ui, list, lk) || clicked,
            SideTab::Attachments => return self.attachments_ui(ui, list, lk) || clicked,
            SideTab::Pages => {
                if self.editable && self.chrome {
                    let row = Rect::from_min_size(list.min + vec2(4.0, 2.0), vec2(list.width() - 8.0, (lk.size * 2.0).round()));
                    clicked |= self.organize_bar(ui, row, lk);
                    list.min.y = row.bottom() + 4.0;
                }
                // El tamaño de las miniaturas (del 50 al 150 %).
                let row = Rect::from_min_size(pos2(list.left() + 4.0, list.top()), vec2(list.width() - 8.0, (lk.size * 1.8).round()));
                clicked |= self.thumb_size_bar(ui, row, lk);
                list.min.y = row.bottom() + 2.0;
            }
            SideTab::Outline => {
                // Buscar en el índice: lo que coincide, con lo que tiene por encima.
                let row = Rect::from_min_size(list.min + vec2(6.0, 4.0), vec2(list.width() - 12.0, (lk.size * 2.0).round()));
                let id = Id::unique(("pdf-outline-find", &self.file));
                crate::widgets::field(ui, row, id, &mut self.outline_filter, "Buscar en el índice", lk, false);
                list.min.y = row.bottom() + 4.0;
            }
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(4.0, 2.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(list);
        let current = self.current;
        let changed_page = std::mem::replace(&mut self.side_seen, current) != current;
        let mut go: Option<Target> = None;
        let mut toggle = None;
        let ctx = ui.ctx().clone();
        match self.side {
            SideTab::Outline => {
                // La sección por la que se va: la última que empieza antes.
                let here = self.outline.iter().rposition(|m| matches!(m.to, Some(Target::Page(p, _)) if p <= current));
                let shown = outline_matches(&self.outline, &self.outline_filter);
                let filtering = shown.is_some();
                egui::ScrollArea::vertical().id_salt(("pdf-outline", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
                    let row_h = (lk.size * 1.9).round();
                    let mut hide_below: Option<usize> = None;
                    let small = self.outline.len() <= 40;
                    if shown.as_ref().is_some_and(|s| s.is_empty()) {
                        ui.label(egui::RichText::new(tr("Nada en el índice con eso")).color(t.muted));
                    }
                    for (i, m) in self.outline.iter().enumerate() {
                        // Buscando: solo lo que coincide y sus padres, todo abierto.
                        if let Some(s) = &shown {
                            if !s.contains(&i) {
                                continue;
                            }
                        } else if let Some(l) = hide_below {
                            if m.level > l {
                                continue;
                            }
                            hide_below = None;
                        }
                        let kids = self.outline.get(i + 1).is_some_and(|n| n.level > m.level);
                        let open = kids && (filtering || small != self.expanded.contains(&i));
                        if kids && !open {
                            hide_below = Some(m.level);
                        }
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                        let pp = ui.painter();
                        if here == Some(i) {
                            pp.rect_filled(rr, lk.radius.min(row_h * 0.5), alpha(t.accent, 0.18));
                        } else if resp.hovered() {
                            pp.rect_filled(rr, lk.radius.min(row_h * 0.5), t.raised);
                        }
                        let indent = 4.0 + m.level.min(8) as f32 * 14.0;
                        let chev = Rect::from_min_size(pos2(rr.left() + indent, rr.top()), vec2(16.0, row_h));
                        if kids {
                            draw_icon(pp, Rect::from_center_size(chev.center(), vec2(9.0, 9.0)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.muted, t.muted);
                        }
                        let font = if m.level == 0 { ui_bold(lk.size * 0.92) } else { ui_font(lk.size * 0.92) };
                        let title = crate::widgets::elide(pp, &m.title, font.clone(), rr.right() - chev.right() - 6.0);
                        pp.text(pos2(chev.right() + 2.0, rr.center().y), Align2::LEFT_CENTER, title, font, if here == Some(i) { t.accent } else { t.fg });
                        if resp.clicked() {
                            if kids && resp.interact_pointer_pos().is_some_and(|q| q.x < chev.right()) {
                                toggle = Some(i);
                            } else {
                                go = m.to.clone();
                            }
                        }
                        if resp.hovered() && text_w(pp, &m.title, ui_font(lk.size * 0.92)) > rr.right() - chev.right() - 6.0 {
                            resp.on_hover_text(m.title.clone());
                        }
                    }
                });
            }
            _ => {
                let mods = ui.input(|i| i.modifiers);
                let (released, mouse) = ui.input(|i| (i.pointer.primary_released(), i.pointer.latest_pos()));
                let mut drop_before: Option<usize> = None;
                let mut pick: Option<usize> = None;
                let organize = self.editable && self.chrome;
                egui::ScrollArea::vertical().id_salt(("pdf-thumbs", &self.file)).auto_shrink([false, false]).show(&mut child, |ui| {
                    let w = ((ui.available_width() - 40.0).clamp(60.0, 180.0) * self.thumb_zoom).clamp(36.0, (ui.available_width() - 12.0).max(36.0));
                    for page in 1..=self.pages {
                        let (pw, ph) = self.page_size(page);
                        let h = w * ph / pw;
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h + lk.size * 1.8 + 8.0), if organize { Sense::click_and_drag() } else { Sense::click() });
                        let pr = Rect::from_min_size(pos2(rr.center().x - w * 0.5, rr.top() + 6.0), vec2(w, h));
                        let pp = ui.painter();
                        let on = page == current || (self.two && page == current + 1);
                        let chosen = self.page_sel.contains(&page);
                        if chosen {
                            pp.rect_filled(rr.shrink(1.0), lk.radius, alpha(t.accent, 0.16));
                        }
                        if organize && resp.drag_started() {
                            let which: Vec<usize> = if chosen { self.page_sel.iter().copied().collect() } else { vec![page] };
                            self.thumb_drag = Some((which, page));
                        }
                        // Dónde caerían las arrastradas: encima o debajo de esta.
                        if let (Some(_), Some(m)) = (&self.thumb_drag, mouse) {
                            if rr.contains(m) {
                                let before = if m.y < rr.center().y { page } else { page + 1 };
                                let y = if before == page { rr.top() } else { rr.bottom() };
                                pp.hline(rr.left() + 6.0..=rr.right() - 6.0, y, Stroke::new(3.0, t.accent));
                                drop_before = Some(before);
                            }
                        }
                        if ui.is_rect_visible(rr) {
                            pp.rect_filled(pr, 0.0, Color32::WHITE);
                            match self.thumbs.get(&page) {
                                Some(tex) => {
                                    pp.image(tex.id(), pr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                                }
                                None => {
                                    // Se piden por orden (no todas a la vez).
                                    let (tx, path, rot, tw) = (self.tx.clone(), self.path.clone(), self.view_rot, self.thumb_w());
                                    if self.thumb_pending.len() < 3 && self.thumb_pending.insert(page) {
                                        let c = ctx.clone();
                                        std::thread::spawn(move || {
                                            let res = std::panic::catch_unwind(|| crate::pdf::render_view(&path, page, tw, rot, None)).unwrap_or_else(|_| Err("no se pudo dibujar la página".into()));
                                            let _ = tx.send((page, tw, res));
                                            c.request_repaint();
                                        });
                                    }
                                }
                            }
                            pp.rect_stroke(pr, 0.0, Stroke::new(if on { 2.5 } else { 1.0 }, if on { t.accent } else if resp.hovered() { t.muted } else { t.border }), StrokeKind::Outside);
                            pp.text(pos2(rr.center().x, pr.bottom() + 4.0 + lk.size * 0.6), Align2::CENTER_CENTER, self.page_label(page), ui_font(lk.size * 0.85), if on { t.accent } else { t.muted });
                        }
                        if on && page == current && changed_page {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
                        if resp.clicked() {
                            pick = Some(page);
                        }
                    }
                });
                if let Some(page) = pick {
                    if organize && (mods.command || mods.shift) {
                        if mods.shift {
                            let from = self.page_sel.iter().next_back().copied().unwrap_or(current);
                            for q in from.min(page)..=from.max(page) {
                                self.page_sel.insert(q);
                            }
                        } else if !self.page_sel.remove(&page) {
                            self.page_sel.insert(page);
                        }
                    } else {
                        self.page_sel.clear();
                        go = Some(Target::Page(page, None));
                    }
                }
                if self.thumb_drag.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    ctx.request_repaint();
                }
                if released {
                    if let (Some((which, from)), Some(before)) = (self.thumb_drag.take(), drop_before) {
                        if before != from && !(which.len() == 1 && before == from + 1) {
                            self.move_pages(which, before);
                            clicked = true;
                        }
                    }
                    self.thumb_drag = None;
                }
            }
        }
        if let Some(i) = toggle {
            if !self.expanded.remove(&i) {
                self.expanded.insert(i);
            }
            clicked = true;
        }
        if let Some(to) = go {
            match to {
                // De una miniatura, sin «volver».
                Target::Page(p, None) if self.side == SideTab::Pages => self.go = Some((p, None)),
                to => self.follow(&to),
            }
            clicked = true;
        }
        // Las miniaturas que no se ven, fuera (con muchas páginas).
        if self.thumbs.len() > 120 {
            self.thumbs.retain(|pg, _| pg.abs_diff(current) <= 60);
        }
        clicked
    }

    /// Lo que ocupa en la barra de abajo [`status_ui`] (para dejarle sitio).
    pub fn status_width(&self, h: f32, lk: &Look, p: &egui::Painter) -> f32 {
        let font = ui_font(lk.size);
        let nw = text_w(p, &self.pages.to_string(), font.clone()).max(text_w(p, &self.page_label(self.current), font.clone())).max(14.0) + 22.0;
        let of = text_w(p, &self.of_text(), font) + 10.0;
        let back = if self.back.is_empty() { 0.0 } else { h + 2.0 };
        let find = match &self.find {
            None => h,
            Some(_) => 200.0 + 70.0 + 3.0 * (h + 2.0),
        };
        back + 2.0 * (h + 2.0) + 4.0 + nw + of + 10.0 + find + 12.0
    }

    /// En la barra de abajo, junto a «PDF»: volver, página anterior y
    /// siguiente, la página (se pulsa o Ctrl+G para ir a otra) y buscar.
    pub fn status_ui(&mut self, ui: &mut Ui, x0: f32, bar: Rect, lk: &Look) {
        let t = lk.t.clone();
        let ctx = ui.ctx().clone();
        let p = ui.painter_at(bar);
        let (_, find_id, page_id) = self.ids();
        let h = (bar.height() - 4.0).max(10.0);
        let y = bar.center().y - h * 0.5;
        let mut x = x0;
        let button = |ui: &mut Ui, x: &mut f32, icon: Icon, id: &str, tip: &str| {
            let r = Rect::from_min_size(pos2(*x, y), vec2(h, h));
            *x += h + 2.0;
            let resp = icon_button(ui, r, Id::unique((id, &self.file)), icon, lk, false, true);
            let c = resp.clicked();
            resp.on_hover_text(tr(tip));
            c
        };
        if !self.back.is_empty() && button(ui, &mut x, Icon::ChevronLeft, "pdf-back", "Volver (Alt+←)") {
            if let Some(s) = self.back.pop() {
                self.scroll = s;
            }
        }
        let per = if self.two { 2 } else { 1 };
        if button(ui, &mut x, Icon::Up, "pdf-prev", "Página anterior") {
            self.go = Some((self.current.saturating_sub(per).max(1), None));
        }
        if button(ui, &mut x, Icon::Down, "pdf-next", "Página siguiente") {
            self.go = Some(((self.current + per).min(self.pages), None));
        }
        let font = ui_font(lk.size);
        let nw = text_w(&p, &self.pages.to_string(), font.clone()).max(text_w(&p, &self.page_label(self.current), font.clone())).max(14.0) + 22.0;
        let box_r = Rect::from_min_size(pos2(x + 4.0, y), vec2(nw, h));
        match self.page_edit.as_mut() {
            Some(text) => {
                let resp = crate::widgets::field(ui, box_r, page_id, text, "", lk, false);
                if std::mem::take(&mut self.page_edit_new) {
                    resp.request_focus();
                    ctx.memory_mut(|m| m.request_focus(page_id));
                } else if resp.lost_focus() {
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        // Su nombre en el PDF (iv, A-3) o su número.
                        let typed = text.clone();
                        let n = self.page_from_label(&typed).or_else(|| typed.trim().parse::<usize>().ok().map(|n| n.clamp(1, self.pages)));
                        if let Some(n) = n {
                            self.back.push(self.scroll);
                            self.go = Some((n, None));
                        }
                    }
                    self.page_edit = None;
                }
            }
            None => {
                let resp = ui.interact(box_r, page_id.with("show"), Sense::click());
                p.rect_filled(box_r, lk.radius.min(h * 0.5), if resp.hovered() { t.raised } else { mix(t.surface, t.raised, 0.5) });
                p.text(box_r.center(), Align2::CENTER_CENTER, self.page_label(self.current), font.clone(), t.fg);
                if resp.clicked() {
                    self.ask_page();
                }
                resp.on_hover_text(tr("Ir a la página (Ctrl+G)"));
            }
        }
        let of = self.of_text();
        p.text(pos2(box_r.right() + 5.0, bar.center().y), Align2::LEFT_CENTER, &of, font.clone(), t.muted);
        x = box_r.right() + 5.0 + text_w(&p, &of, font) + 10.0;
        // Buscar: la lupa abre la caja; con ella, cuántas hay y anterior/siguiente.
        match self.find.as_mut() {
            None => {
                let r = Rect::from_min_size(pos2(x, y), vec2(h, h));
                let resp = icon_button(ui, r, Id::unique(("pdf-find-open", &self.file)), Icon::Search, lk, false, true);
                if resp.clicked() {
                    self.open_find();
                }
                resp.on_hover_text(tr("Buscar en el PDF (Ctrl+F)"));
            }
            Some(f) => {
                let fr = Rect::from_min_size(pos2(x, y), vec2(200.0, h));
                let resp = crate::widgets::field(ui, fr, find_id, &mut f.query, "Buscar en el PDF", lk, false);
                if std::mem::take(&mut f.focus) {
                    resp.request_focus();
                }
                let count = if f.query.trim().is_empty() {
                    String::new()
                } else if f.hits.is_empty() && f.rx.is_none() {
                    tr("Sin resultados").into_owned()
                } else {
                    let n = f.hits.len();
                    let more = if f.rx.is_some() { "…" } else { "" };
                    match f.cur {
                        Some(c) => format!("{} / {n}{more}", c + 1),
                        None => format!("{n}{more}"),
                    }
                };
                p.text(pos2(fr.right() + 6.0, bar.center().y), Align2::LEFT_CENTER, &count, ui_font(lk.size * 0.9), t.muted);
                let up = Rect::from_min_size(pos2(fr.right() + 70.0, y), vec2(h, h));
                let down = up.translate(vec2(h + 2.0, 0.0));
                let close = down.translate(vec2(h + 2.0, 0.0));
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let shift = ui.input(|i| i.modifiers.shift);
                let esc = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
                let ru = icon_button(ui, up, Id::unique(("pdf-find-up", &self.file)), Icon::Up, lk, false, true);
                let rd = icon_button(ui, down, Id::unique(("pdf-find-down", &self.file)), Icon::Down, lk, false, true);
                let rc = icon_button(ui, close, Id::unique(("pdf-find-close", &self.file)), Icon::Close, lk, false, true);
                let (prev, next, closed) = (ru.clicked(), rd.clicked(), rc.clicked());
                ru.on_hover_text(tr("Anterior (Mayús+F3)"));
                rd.on_hover_text(tr("Siguiente (F3)"));
                rc.on_hover_text(tr("Cerrar (Esc)"));
                if f.query != f.searched {
                    self.start_find(&ctx);
                }
                if esc || closed {
                    self.find = None;
                } else if enter || prev || next {
                    self.find_step(!(prev || (enter && shift)));
                    if enter {
                        ctx.memory_mut(|m| m.request_focus(find_id));
                    }
                }
            }
        }
    }
}

/// El asa de agrandar (abajo a la derecha) y el botón de quitar (arriba a la derecha) de una firma.
fn stamp_handles(sr: Rect) -> (Rect, Rect) {
    (Rect::from_center_size(sr.right_bottom(), vec2(10.0, 10.0)), Rect::from_center_size(sr.right_top(), vec2(18.0, 18.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_hacia_el_raton() {
        // Lo que está bajo el ratón sigue bajo el ratón al agrandar y al achicar.
        let rect = Rect::from_min_size(pos2(50.0, 30.0), vec2(800.0, 600.0));
        let (gap, sb, per) = (14.0, 10.0, 1);
        let base_w = 600.0;
        let mut v = PdfView::open(Path::new("no-existe.pdf"));
        v.pages = 6;
        v.ratio = 1.414;
        v.scroll = 900.0;
        // Qué punto de qué página hay en la pantalla en `a`.
        let under = |v: &PdfView, a: Pos2| {
            let (pw, ph) = (base_w * v.zoom, base_w * v.zoom * v.ratio);
            let (x, _) = row_x(rect, pw, per, gap, sb, v.scroll_x);
            let y = v.scroll + a.y - rect.top() - gap;
            let row = (y / (ph + gap)).floor();
            (row, (y - row * (ph + gap)) / ph, (a.x - x) / pw)
        };
        for (z, a) in [(2.5, pos2(700.0, 200.0)), (1.3, pos2(120.0, 500.0)), (0.6, pos2(400.0, 330.0))] {
            let before = under(&v, a);
            v.zoom_about(z, a, rect, base_w, per, gap, sb);
            let (_, max) = row_x(rect, base_w * v.zoom, per, gap, sb, v.scroll_x);
            if max > 0.0 && v.scroll_x >= 0.0 && v.scroll_x <= max {
                let after = under(&v, a);
                assert_eq!(before.0, after.0);
                assert!((before.1 - after.1).abs() < 1e-3 && (before.2 - after.2).abs() < 1e-3, "{z}: {before:?} {after:?}");
            } else {
                // Si cabe a lo ancho, va centrada: solo se mira de arriba abajo.
                let after = under(&v, a);
                assert_eq!(before.0, after.0);
                assert!((before.1 - after.1).abs() < 1e-3, "{z}: {before:?} {after:?}");
            }
        }
        // Los pasos se suman aunque el anterior no haya llegado.
        v.zoom = 1.0;
        v.step_zoom(1);
        v.step_zoom(1);
        assert!((v.zoom_goal.unwrap() - 1.15f32.powi(2)).abs() < 1e-4);
    }

    #[test]
    fn pellizco_con_inercia() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = PdfView::open(Path::new("no-existe.pdf"));
        v.pages = 3;
        v.chrome = false;
        let mut t = 0.0;
        let mut frame = |v: &mut PdfView| {
            t += 1.0 / 60.0;
            let ev = vec![egui::Event::PointerMoved(pos2(400.0, 300.0))];
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events: ev, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
        };
        frame(&mut v);
        // Medio segundo pellizcando hacia fuera: el tamaño sigue a los dedos, sin pasos.
        v.pinch(1.0, true, false, true);
        for _ in 0..30 {
            v.pinch(1.02, false, false, true);
            frame(&mut v);
        }
        let at_release = v.zoom;
        assert!((at_release - 1.02f32.powi(30)).abs() < 0.01, "{at_release}");
        // Al soltar sigue un poco, cada vez más despacio, y se para.
        v.pinch(1.0, false, true, false);
        frame(&mut v);
        let mut last = v.zoom;
        let mut grew = 0.0;
        for _ in 0..120 {
            frame(&mut v);
            grew += v.zoom - last;
            last = v.zoom;
        }
        assert!(v.zoom > at_release * 1.02 && v.zoom < at_release * 1.25, "{at_release} → {}", v.zoom);
        assert!(!v.coast && grew > 0.0);
        // Pasado el máximo cede cada vez menos y, al soltar, vuelve a él.
        v.pinch(1.0, true, false, true);
        for _ in 0..80 {
            v.pinch(1.05, false, false, true);
            frame(&mut v);
        }
        assert!(v.zoom > ZOOM_MAX && v.zoom < ZOOM_MAX * 1.3, "{}", v.zoom);
        v.pinch(1.0, false, true, false);
        for _ in 0..90 {
            frame(&mut v);
        }
        assert!((v.zoom - ZOOM_MAX).abs() < 1e-3, "{}", v.zoom);
        // Con los dedos quietos antes de soltar, no sigue.
        let mut w = PdfView::open(Path::new("no-existe.pdf"));
        w.pages = 3;
        w.chrome = false;
        frame(&mut w);
        w.pinch(1.0, true, false, true);
        for _ in 0..20 {
            w.pinch(1.02, false, false, true);
            frame(&mut w);
        }
        for _ in 0..20 {
            frame(&mut w);
        }
        w.pinch(1.0, false, true, false);
        let z = w.zoom;
        for _ in 0..30 {
            frame(&mut w);
        }
        assert!((w.zoom - z).abs() < 1e-4);
    }

    #[test]
    fn desplazar_con_inercia() {
        use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = PdfView::open(Path::new("no-existe.pdf"));
        v.pages = 40;
        v.chrome = false;
        let mut t = 0.0;
        let wheel = |dy: f32, phase: TouchPhase| Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, dy), phase, source: MouseWheelSource::Trackpad, modifiers: Modifiers::NONE };
        let mut frame = |v: &mut PdfView, mut ev: Vec<Event>| {
            t += 1.0 / 60.0;
            ev.insert(0, Event::PointerMoved(pos2(400.0, 300.0)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events: ev, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
        };
        frame(&mut v, vec![]);
        for _ in 0..15 {
            frame(&mut v, vec![wheel(-20.0, TouchPhase::Move)]);
        }
        frame(&mut v, vec![wheel(0.0, TouchPhase::End)]);
        let at_lift = v.scroll;
        assert!(v.scroll_coast);
        for _ in 0..240 {
            frame(&mut v, vec![]);
        }
        // Sigue hacia abajo un buen trecho después de soltar, y se para.
        assert!(v.scroll > at_lift + 100.0, "{at_lift} → {}", v.scroll);
        assert!(!v.scroll_coast);
        // Arriba del todo, tirar hacia abajo estira la página con resistencia...
        v.scroll = 0.0;
        v.scroll_coast = false;
        frame(&mut v, vec![]);
        for _ in 0..30 {
            frame(&mut v, vec![wheel(40.0, TouchPhase::Move)]);
        }
        let band = 600.0 * 0.2;
        assert!(v.scroll < -10.0 && v.scroll > -band, "{}", v.scroll);
        // ...se queda así con los dedos quietos...
        for _ in 0..10 {
            frame(&mut v, vec![]);
        }
        let held = v.scroll;
        for _ in 0..30 {
            frame(&mut v, vec![]);
        }
        assert!((v.scroll - held).abs() < 0.5, "{held} → {}", v.scroll);
        // ...y al soltar vuelve a su sitio.
        frame(&mut v, vec![wheel(0.0, TouchPhase::End)]);
        for _ in 0..90 {
            frame(&mut v, vec![]);
        }
        assert_eq!(v.scroll, 0.0);
        v.scroll = 2000.0;
        // Un clic la para en seco.
        for _ in 0..15 {
            frame(&mut v, vec![wheel(-20.0, TouchPhase::Move)]);
        }
        frame(&mut v, vec![wheel(0.0, TouchPhase::End)]);
        frame(&mut v, vec![Event::PointerButton { pos: pos2(400.0, 300.0), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        assert!(!v.scroll_coast);
    }

    #[test]
    fn pdf_select_with_the_mouse() {
        use egui::{Event, Modifiers};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        // Una página con su texto ya leído (sin poppler): dos palabras en una línea y otra debajo.
        let mut v = PdfView::open(Path::new("no-existe.pdf"));
        v.pages = 1;
        v.chrome = false;
        let word = |x0: f32, y0: f32, x1: f32, y1: f32, text: &str| Word { r: Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), text: text.into() };
        v.texts.insert(1, PageText { w: 595.0, h: 842.0, words: vec![word(56.8, 57.2, 90.1, 70.4, "Hola"), word(94.0, 57.2, 150.0, 70.4, "T&C"), word(56.8, 75.0, 99.0, 88.2, "adiós")] });
        let mut t = 0.0;
        let mut step = |v: &mut PdfView, dt: f64, events: Vec<Event>| {
            t += dt;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
            out.platform_output.commands.into_iter().find_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s),
                _ => None,
            })
        };
        let button = |pos: Pos2, button: PointerButton, pressed: bool| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let ctrl_a = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers { ctrl: true, command: true, ..Default::default() } };
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]), None);
        // Ctrl+A y Ctrl+C: todo el texto, con sus líneas.
        step(&mut v, 0.2, vec![ctrl_a]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("Hola T&C
adiós"));
        // Un clic lo suelta; arrastrar de una palabra a la de al lado elige las dos.
        // (La página, de 750 de ancho, empieza en (20, 14): 1,26 por punto.)
        let (hola, tc, adios) = (pos2(100.0, 95.0), pos2(180.0, 95.0), pos2(100.0, 116.0));
        step(&mut v, 0.2, vec![Event::PointerMoved(hola)]);
        step(&mut v, 0.2, vec![button(hola, PointerButton::Primary, true)]);
        step(&mut v, 0.2, vec![button(hola, PointerButton::Primary, false)]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]), None);
        step(&mut v, 1.0, vec![button(hola, PointerButton::Primary, true)]);
        step(&mut v, 0.2, vec![Event::PointerMoved(tc)]);
        step(&mut v, 0.2, vec![button(tc, PointerButton::Primary, false)]);
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("Hola T&C"));
        assert_eq!(v.scroll, 0.0, "elegir texto no mueve la página");
        // El botón derecho: el menú, con lo elegido para copiar.
        step(&mut v, 0.2, vec![button(tc, PointerButton::Secondary, true)]);
        step(&mut v, 0.2, vec![button(tc, PointerButton::Secondary, false)]);
        assert_eq!(v.context.take().and_then(|m| m.copy).as_deref(), Some("Hola T&C"));
        // Doble clic: la palabra.
        step(&mut v, 1.0, vec![Event::PointerMoved(adios)]);
        for pressed in [true, false, true, false] {
            step(&mut v, 0.05, vec![button(adios, PointerButton::Primary, pressed)]);
        }
        assert_eq!(step(&mut v, 0.2, vec![Event::Copy]).as_deref(), Some("adiós"));
    }

    #[test]
    fn pdf_words() {
        let w = |x0: f32, y0: f32, x1: f32, y1: f32, t: &str| Word { r: Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), text: t.into() };
        let pages = [PageText { w: 595.0, h: 842.0, words: vec![w(56.8, 57.2, 90.1, 70.4, "Hola"), w(94.0, 57.2, 150.0, 70.4, "T&C"), w(56.8, 75.0, 99.0, 88.2, "adiós")] }, PageText { w: 595.0, h: 842.0, words: vec![] }];
        let pt = &pages[0];
        assert_eq!((pt.w, pt.h, pt.words.len()), (595.0, 842.0, 3));
        assert_eq!(pt.words[1].text, "T&C");
        assert_eq!(pt.text(0, usize::MAX), "Hola T&C\nadiós");
        assert_eq!(pt.text(1, 1), "T&C");
        // Sobre una palabra, esa; en el margen, la de su línea.
        assert_eq!(pt.nearest(pos2(100.0, 60.0)), Some(1));
        assert_eq!(pt.nearest(pos2(20.0, 80.0)), Some(2));
        assert!(pages[1].words.is_empty() && pages[1].nearest(pos2(0.0, 0.0)).is_none());
    }

    #[test]
    fn buscar_sin_tildes() {
        let w = |x: f32, t: &str| Word { r: Rect::from_min_max(pos2(x, 0.0), pos2(x + 10.0, 10.0)), text: t.into() };
        let words = [w(0.0, "Declaración"), w(20.0, "de"), w(40.0, "la"), w(60.0, "RENTA"), w(80.0, "renta.")];
        let hits = find_in(&words, "declaracion  de");
        assert_eq!(hits.iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), [(0, 1)]);
        assert_eq!(hits[0].2, Rect::from_min_max(pos2(0.0, 0.0), pos2(30.0, 10.0)));
        assert_eq!(find_in(&words, "renta").len(), 2);
        assert!(find_in(&words, "  ").is_empty());
    }

    #[test]
    fn transformaciones() {
        let m = [0.0, 1.0, 1.0, 0.0, 10.0, -5.0];
        let (x, y) = apply(&m, 3.0, 4.0);
        let back = apply(&invert(&m), x, y);
        assert!((back.0 - 3.0).abs() < 1e-9 && (back.1 - 4.0).abs() < 1e-9);
    }

    #[test]
    fn rellenar_con_el_raton_y_el_teclado() {
        use egui::{Event, Modifiers};
        let dir = std::env::temp_dir().join(format!("cid-pdfview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("form.pdf");
        std::fs::write(&src, crate::pdfdoc::tests::sample()).unwrap();
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = PdfView::open(&src);
        v.chrome = false;
        let mut t = 0.0;
        let mut step = |v: &mut PdfView, events: Vec<Event>| {
            t += 0.3;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
        };
        // Lo de dentro se lee en otro hilo.
        for _ in 0..100 {
            step(&mut v, vec![]);
            if v.srx.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(v.fields.len(), 3);
        assert_eq!(v.outline.len(), 1);
                let click = |pos: Pos2| vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }, Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }];
        // La página (750 de ancho) empieza en (20, 14): 1,26 por punto. El
        // campo de texto va de (100, 82) a (300, 102) en la página.
        for e in click(pos2(272.0, 130.0)) {
            step(&mut v, vec![e]);
        }
        assert_eq!(v.focus, Some(0));
        step(&mut v, vec![]);
        step(&mut v, vec![Event::Text("Ñandú".into())]);
        assert_eq!(v.fields[0].value, "Ñandú");
        assert!(v.dirty());
        // La casilla, de (100, 128) a (114, 142).
        for e in click(pos2(155.0, 184.0)) {
            step(&mut v, vec![e]);
        }
        assert_eq!(v.fields[1].value, "Sí");
        // Una de las opciones, de (150, 168) a (164, 182): la segunda.
        for e in click(pos2(218.0, 235.0)) {
            step(&mut v, vec![e]);
        }
        assert_eq!(v.fields[2].value, "dos");
        // El enlace lleva a la página 2, y Alt+← vuelve.
        for e in click(pos2(150.0, 300.0)) {
            step(&mut v, vec![e]);
        }
        step(&mut v, vec![]);
        assert!(v.scroll > 500.0, "{}", v.scroll);
        step(&mut v, vec![Event::Key { key: Key::ArrowLeft, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers { alt: true, ..Default::default() } }]);
        assert_eq!(v.scroll, 0.0);
        // Guardar y volver a leerlo.
        let out = dir.join("out.pdf");
        let neighbor = out.with_extension("cid-tmp.pdf");
        std::fs::write(&neighbor, b"otro documento").unwrap();
        assert!(v.save_to(&src.join("invalido.pdf")).is_err());
        assert_eq!(v.file, src);
        assert!(v.dirty());
        v.save_to(&out).unwrap();
        assert_eq!(std::fs::read(&neighbor).unwrap(), b"otro documento");
        let again = crate::pdfdoc::read(&out).unwrap();
        assert_eq!(again.fields.iter().map(|f| f.value.as_str()).collect::<Vec<_>>(), ["Ñandú", "Sí", "dos"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn anotar_girar_deshacer_y_proteger() {
        use egui::{Event, Modifiers};
        let dir = std::env::temp_dir().join(format!("cid-pdfedit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("form.pdf");
        std::fs::write(&src, crate::pdfdoc::tests::sample()).unwrap();
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut v = PdfView::open(&src);
        v.chrome = false;
        let mut t = 0.0;
        let mut step = |v: &mut PdfView, events: Vec<Event>| {
            t += 0.3;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                v.ui(ui, rect, &lk, true, true);
            });
            out.textures_delta.clear();
        };
        let wait = |v: &mut PdfView, step: &mut dyn FnMut(&mut PdfView, Vec<Event>)| {
            for _ in 0..200 {
                step(v, vec![]);
                if v.srx.is_none() && v.job.is_none() && v.queue.is_empty() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("no acaba");
        };
        wait(&mut v, &mut step);
        let pages = v.pages;
        // Rellenar y, con eso sin guardar, dibujar un rectángulo arrastrando.
        v.set_value(0, "Hola".into());
        v.mode = Mode::Annot(crate::pdfops::Tool::Rect);
        let press = |pos: Pos2, pressed: bool| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        step(&mut v, vec![Event::PointerMoved(pos2(300.0, 300.0))]);
        step(&mut v, vec![press(pos2(300.0, 300.0), true)]);
        step(&mut v, vec![Event::PointerMoved(pos2(400.0, 380.0))]);
        step(&mut v, vec![press(pos2(400.0, 380.0), false)]);
        wait(&mut v, &mut step);
        assert_eq!(v.annots.len(), 1, "{:?}", v.notice);
        assert_eq!(v.annots[0].kind, "Square");
        // Lo rellenado sigue (se ha metido en el PDF antes de anotar).
        assert_eq!(v.fields[0].value, "Hola");
        // Girar la página 1 y deshacerlo.
        v.page_sel.insert(1);
        v.rotate_pages(90);
        wait(&mut v, &mut step);
        assert_eq!(v.versions.len(), 3);
        assert!(v.undo_op());
        wait(&mut v, &mut step);
        assert_eq!(v.versions.len(), 2);
        assert!(v.redo_op());
        assert!(v.undo_op());
        wait(&mut v, &mut step);
        // Borrar la anotación desde el panel, y deshacerlo.
        v.delete_annot(0);
        wait(&mut v, &mut step);
        assert!(v.annots.is_empty());
        v.undo_op();
        wait(&mut v, &mut step);
        assert_eq!(v.annots.len(), 1);
        // Guardar con contraseña en otro fichero.
        v.protect = Some(Some(crate::pdfops::Protect { user: "clave".into(), owner: String::new(), print: true, copy: false, edit: false, annotate: true }));
        let out = dir.join("out.pdf");
        v.save_to(&out).unwrap();
        assert!(!v.dirty());
        assert_eq!(v.file, out);
        assert!(crate::pdfops::needs_password(&out));
        // Se sigue viendo (en la copia sin cifrar), con todo dentro.
        wait(&mut v, &mut step);
        assert_eq!(v.pages, pages);
        assert_eq!(v.annots.len(), 1);
        assert_eq!(v.fields[0].value, "Hola");
        // Al abrirlo otra vez, pide la contraseña.
        let mut w = PdfView::open(&out);
        assert!(w.locked);
        assert!(w.unlock("mala").is_err());
        w.unlock("clave").unwrap();
        assert!(!w.locked);
        let d = crate::pdfops::load(&out, Some("clave")).unwrap();
        assert_eq!(crate::pdfops::read_annots(&d).len(), 1);
        drop(w);
        // Otro cambio y guardar: se añade al final (lo de antes, intacto) y sigue cifrado.
        let before = std::fs::read(&out).unwrap();
        v.page_sel.clear();
        v.page_sel.insert(1);
        v.rotate_pages(90);
        wait(&mut v, &mut step);
        v.save_to(&out).unwrap();
        assert!(v.last_save_incremental);
        let after = std::fs::read(&out).unwrap();
        assert!(after.len() > before.len() && after.starts_with(&before));
        assert!(crate::pdfops::needs_password(&out));
        let d = crate::pdfops::load(&out, Some("clave")).unwrap();
        assert_eq!(crate::pdfops::read_annots(&d).len(), 1);
        let p1 = crate::pdfops::pages(&d)[0];
        assert_eq!(d.get_dictionary(p1).unwrap().get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        // Sin cifrar, igual; y si no hay nada cambiado, el fichero no se toca.
        let plain = dir.join("plain.pdf");
        std::fs::write(&plain, crate::pdfdoc::tests::sample()).unwrap();
        let mut u = PdfView::open(&plain);
        u.chrome = false;
        wait(&mut u, &mut step);
        u.set_value(0, "Adiós".into());
        u.save_to(&plain).unwrap();
        assert!(u.last_save_incremental);
        let a = std::fs::read(&plain).unwrap();
        assert!(a.starts_with(&crate::pdfdoc::tests::sample()));
        assert_eq!(crate::pdf::info(&plain).unwrap().0, pages);
        let d = crate::pdfops::load(&plain, None).unwrap();
        assert!(d.get_dictionary(crate::pdfops::pages(&d)[0]).unwrap().get(b"Rotate").is_err());
        u.save_to(&plain).unwrap();
        assert_eq!(std::fs::read(&plain).unwrap(), a);
        drop(u);
        drop(v);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
