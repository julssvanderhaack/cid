//! Lo que hay en un PDF además de lo que se dibuja: el índice (marcadores),
//! los enlaces, los campos de los formularios rellenables, y guardar en él
//! lo rellenado y las firmas (una imagen encima de la página). Con lopdf,
//! que lo lee entero y lo vuelve a escribir; hayro (en `pdf.rs`) lo dibuja.
//!
//! Los sitios van en puntos de la página tal como se ve (girada si lo está),
//! con el origen arriba a la izquierda: con la transformación de cada página
//! que da hayro (`pdf::page_transforms`).

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// A dónde lleva un enlace o un marcador.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Una página (desde 1) y, si se sabe, la altura en ella (en puntos de PDF, sin girar).
    Page(usize, Option<(f64, f64)>),
    /// Una dirección de internet (o un correo).
    Uri(String),
}

#[derive(Clone, Debug)]
pub struct Link {
    pub page: usize,
    /// El rectángulo, en puntos de PDF (sin girar).
    pub rect: [f64; 4],
    pub to: Target,
}

/// Una entrada del índice: su título, cuánto está metida y a dónde lleva.
#[derive(Clone, Debug)]
pub struct Mark {
    pub title: String,
    pub level: usize,
    pub to: Option<Target>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Texto: de varias líneas, en casillas (una letra en cada una) y cuántas letras caben.
    Text { multi: bool, comb: bool, max: Option<usize>, password: bool },
    Check,
    Radio,
    /// Una lista: (lo que se guarda, lo que se ve), y si se puede escribir otra cosa.
    Choice { options: Vec<(String, String)>, edit: bool },
    /// Un hueco para firmar.
    Sig,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: ObjectId,
    /// Su nombre completo («datos.nif»); de momento solo para las pruebas.
    #[allow(dead_code)]
    pub name: String,
    /// La ayuda del campo (lo que dice al pasar por encima).
    pub tip: Option<String>,
    pub kind: Kind,
    pub value: String,
    pub readonly: bool,
    /// El tamaño de la letra (0: que quepa).
    pub size: f32,
    /// 0 izquierda, 1 centro, 2 derecha.
    pub align: u8,
    /// Sus guiones de JavaScript: el cálculo (/AA /C), el formato (/AA /F)
    /// y lo que deja escribir (/AA /K). Los entiende `pdfjs.rs`.
    pub calc: Option<String>,
    pub format: Option<String>,
    pub keystroke: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Widget {
    pub field: usize,
    pub page: usize,
    pub id: ObjectId,
    /// En puntos de PDF (sin girar): x0, y0, x1, y1.
    pub rect: [f64; 4],
    /// Cómo se llama su «marcado» (casillas y opciones).
    pub on: String,
}

#[derive(Default)]
pub struct Structure {
    pub links: Vec<Link>,
    pub outline: Vec<Mark>,
    pub fields: Vec<Field>,
    /// Los huecos de los campos, por páginas (y en cada una de arriba abajo).
    pub widgets: Vec<Widget>,
    /// Es un formulario XFA (de LiveCycle): lo que se ve puede no ser lo que hay.
    pub xfa: bool,
    /// El PDF sin los campos que dibuja Cid (para que no salgan dos veces).
    pub bare: Option<Vec<u8>>,
    /// Las anotaciones de comentar (resaltados, notas, dibujos…).
    pub annots: Vec<crate::pdfops::Annot>,
    /// Está cifrado (con contraseña o con permisos).
    pub encrypted: bool,
    /// El orden en que se calculan los campos (/CO del formulario).
    pub calc_order: Vec<ObjectId>,
    /// Cómo llama el PDF a cada página (i, ii, 1…); vacío si no lo dice.
    pub labels: Vec<String>,
    pub layers: Vec<crate::pdfmeta::Layer>,
    pub attachments: Vec<crate::pdfmeta::Attachment>,
}

/// Una imagen (la firma) puesta encima de una página.
#[derive(Clone, Debug)]
pub struct Stamp {
    pub page: usize,
    /// Las esquinas de abajo a la izquierda, abajo a la derecha y arriba a la
    /// izquierda de la imagen, en puntos de PDF (sin girar).
    pub corners: [(f64, f64); 3],
    pub image: std::path::PathBuf,
    /// Que lo blanco del fondo sea transparente (una firma escaneada).
    pub clear_white: bool,
}

pub(crate) fn load(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Document::load_mem(&bytes).map_err(|e| e.to_string())
}

pub(crate) fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map(|(_, o)| o).unwrap_or(o)
}

pub(crate) fn dict<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    deref(doc, d.get(key).ok()?).as_dict().ok()
}

/// Un nombre de PDF como texto, byte a byte (los hay en Latin-1, como «Sí»),
/// para poder volver a escribirlo igual con [`name_bytes`].
pub(crate) fn name_str(n: &[u8]) -> String {
    n.iter().map(|b| *b as char).collect()
}

pub(crate) fn name_bytes(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (c as u32) < 256) {
        s.chars().map(|c| c as u8).collect()
    } else {
        s.as_bytes().to_vec()
    }
}

pub(crate) fn text(doc: &Document, o: &Object) -> Option<String> {
    match deref(doc, o) {
        Object::Name(n) => Some(name_str(n)),
        s @ Object::String(..) => lopdf::decode_text_string(s).ok(),
        _ => None,
    }
}

pub(crate) fn num(doc: &Document, o: &Object) -> Option<f64> {
    deref(doc, o).as_float_f64().ok()
}

pub(crate) fn rect(doc: &Document, d: &Dictionary) -> Option<[f64; 4]> {
    let a = deref(doc, d.get(b"Rect").ok()?).as_array().ok()?;
    let v: Vec<f64> = a.iter().filter_map(|o| num(doc, o)).collect();
    (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

/// Lo leído de un PDF: si falla (o es enorme), nada.
pub fn read(path: &Path) -> Result<Structure, String> {
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 80 << 20 {
        return Ok(Structure::default());
    }
    let mut doc = load(path)?;
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let index: HashMap<ObjectId, usize> = pages.iter().enumerate().map(|(i, id)| (*id, i + 1)).collect();
    let mut s = Structure {
        outline: outline(&doc, &index),
        annots: crate::pdfops::read_annots(&doc),
        encrypted: doc.encryption_state.is_some(),
        labels: crate::pdfmeta::page_labels(&doc),
        layers: crate::pdfmeta::layers(&doc),
        attachments: crate::pdfmeta::attachments(&doc),
        ..Default::default()
    };
    // Los enlaces y en qué página está cada anotación.
    let mut annot_page: HashMap<ObjectId, usize> = HashMap::new();
    for (i, pid) in pages.iter().enumerate() {
        let Ok(page) = doc.get_dictionary(*pid) else { continue };
        let Some(annots) = page.get(b"Annots").ok().map(|a| deref(&doc, a)).and_then(|a| a.as_array().ok()) else { continue };
        for a in annots {
            if let Ok(id) = a.as_reference() {
                annot_page.insert(id, i + 1);
            }
            let Ok(d) = deref(&doc, a).as_dict() else { continue };
            if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Link") {
                continue;
            }
            let (Some(r), Some(to)) = (rect(&doc, d), link_target(&doc, d, &index, i + 1)) else { continue };
            s.links.push(Link { page: i + 1, rect: r, to });
        }
    }
    let catalog = doc.catalog().ok().cloned().unwrap_or_default();
    if let Some(form) = dict(&doc, &catalog, b"AcroForm") {
        s.xfa = form.has(b"XFA");
        let da = form.get(b"DA").ok().and_then(|o| text(&doc, o)).unwrap_or_default();
        let q = form.get(b"Q").ok().and_then(|o| num(&doc, o)).unwrap_or(0.0) as u8;
        s.calc_order = form.get(b"CO").ok().map(|c| deref(&doc, c)).and_then(|c| c.as_array().ok()).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default();
        let roots: Vec<Object> = form.get(b"Fields").ok().map(|f| deref(&doc, f)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
        let mut seen = HashSet::new();
        for r in &roots {
            collect(&doc, r, &Inherit { name: String::new(), ft: None, ff: 0, v: None, da: da.clone(), q, opt: None }, &annot_page, &mut s, &mut seen, 0);
        }
    }
    // De arriba abajo y de izquierda a derecha, página a página: el orden del tabulador.
    s.widgets.sort_by(|a, b| a.page.cmp(&b.page).then((-a.rect[3]).total_cmp(&-b.rect[3])).then(a.rect[0].total_cmp(&b.rect[0])));
    // Para dibujarlo, sin los campos que pinta Cid.
    if !s.widgets.is_empty() {
        // Los de solo lectura (calculados, códigos de barras…) los sigue
        // dibujando el PDF, salvo los que están encima de uno que se rellena
        // (copias de lo escrito: saldría dos veces).
        let editable: Vec<&Widget> = s.widgets.iter().filter(|w| !s.fields[w.field].readonly && !matches!(s.fields[w.field].kind, Kind::Sig)).collect();
        let covers = |w: &Widget| editable.iter().any(|e| e.page == w.page && overlap(&e.rect, &w.rect) > 0.5);
        let drawn: Vec<ObjectId> = s.widgets.iter().filter(|w| !matches!(s.fields[w.field].kind, Kind::Sig) && (!s.fields[w.field].readonly || covers(w))).map(|w| w.id).collect();
        for id in drawn {
            if let Ok(d) = doc.get_dictionary_mut(id) {
                let f = d.get(b"F").and_then(Object::as_i64).unwrap_or(0);
                d.set("F", Object::Integer(f | 2));
            }
        }
        let mut out = Vec::new();
        if let Some(state) = doc.encryption_state.clone() {
            let _ = doc.encrypt(&state);
        }
        if doc.save_to(&mut out).is_ok() {
            s.bare = Some(out);
        }
    }
    Ok(s)
}

/// Qué parte de `b` tapa `a` (de 0 a 1).
fn overlap(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = ((b[2] - b[0]) * (b[3] - b[1])).max(1e-6);
    w * h / area
}

/// Lo que un campo hereda de sus padres.
#[derive(Clone)]
struct Inherit {
    name: String,
    ft: Option<Vec<u8>>,
    ff: i64,
    v: Option<Object>,
    da: String,
    q: u8,
    opt: Option<Object>,
}

fn collect(doc: &Document, o: &Object, up: &Inherit, annot_page: &HashMap<ObjectId, usize>, s: &mut Structure, seen: &mut HashSet<ObjectId>, depth: usize) {
    let Ok(id) = o.as_reference() else { return };
    if depth > 30 || !seen.insert(id) {
        return;
    }
    let Ok(d) = doc.get_dictionary(id) else { return };
    let mut me = up.clone();
    if let Some(t) = d.get(b"T").ok().and_then(|t| text(doc, t)) {
        me.name = if me.name.is_empty() { t } else { format!("{}.{t}", me.name) };
    }
    if let Ok(ft) = d.get(b"FT").and_then(Object::as_name) {
        me.ft = Some(ft.to_vec());
    }
    if let Ok(ff) = deref(doc, d.get(b"Ff").unwrap_or(&Object::Null)).as_i64() {
        me.ff = ff;
    }
    if let Ok(v) = d.get(b"V") {
        me.v = Some(deref(doc, v).clone());
    }
    if let Some(da) = d.get(b"DA").ok().and_then(|o| text(doc, o)) {
        me.da = da;
    }
    if let Some(q) = d.get(b"Q").ok().and_then(|o| num(doc, o)) {
        me.q = q as u8;
    }
    if let Ok(opt) = d.get(b"Opt") {
        me.opt = Some(deref(doc, opt).clone());
    }
    // Los hijos que son campos (con nombre) siguen el árbol; los demás son sus huecos.
    let kids: Vec<Object> = d.get(b"Kids").ok().map(|k| deref(doc, k)).and_then(|k| k.as_array().ok()).cloned().unwrap_or_default();
    let field_kids: Vec<&Object> = kids.iter().filter(|k| k.as_reference().ok().and_then(|id| doc.get_dictionary(id).ok()).is_some_and(|kd| kd.has(b"T"))).collect();
    if !field_kids.is_empty() {
        for k in field_kids {
            collect(doc, k, &me, annot_page, s, seen, depth + 1);
        }
        return;
    }
    let ft = me.ft.clone().unwrap_or_default();
    let ff = me.ff;
    let kind = match ft.as_slice() {
        b"Tx" => Kind::Text { multi: ff & (1 << 12) != 0, comb: ff & (1 << 24) != 0, max: d.get(b"MaxLen").ok().and_then(|m| num(doc, m)).map(|m| m as usize).filter(|m| *m > 0), password: ff & (1 << 13) != 0 },
        b"Btn" if ff & (1 << 16) != 0 => return, // un botón (imprimir, borrar…): lo dibuja el PDF
        b"Btn" if ff & (1 << 15) != 0 => Kind::Radio,
        b"Btn" => Kind::Check,
        b"Ch" => {
            let mut options = Vec::new();
            if let Some(Object::Array(a)) = &me.opt {
                for o in a {
                    match deref(doc, o) {
                        Object::Array(p) if p.len() >= 2 => options.push((text(doc, &p[0]).unwrap_or_default(), text(doc, &p[1]).unwrap_or_default())),
                        x => {
                            let t = text(doc, x).unwrap_or_default();
                            options.push((t.clone(), t));
                        }
                    }
                }
            }
            Kind::Choice { options, edit: ff & (1 << 18) != 0 }
        }
        b"Sig" => Kind::Sig,
        _ => return,
    };
    let value = match &me.v {
        Some(Object::Array(a)) => a.first().and_then(|o| text(doc, o)).unwrap_or_default(),
        Some(o) => text(doc, o).unwrap_or_default(),
        None => String::new(),
    };
    let value = if matches!(kind, Kind::Check | Kind::Radio) && value == "Off" { String::new() } else { value };
    let (size, _) = parse_da(&me.da);
    let fi = s.fields.len();
    s.fields.push(Field {
        id,
        name: me.name.clone(),
        tip: d.get(b"TU").ok().and_then(|t| text(doc, t)),
        kind,
        value,
        readonly: ff & 1 != 0,
        size,
        align: me.q.min(2),
        calc: js_action(doc, d, b"C"),
        format: js_action(doc, d, b"F"),
        keystroke: js_action(doc, d, b"K"),
    });
    // Sus huecos: él mismo (si es también la anotación) o sus hijos.
    let widgets: Vec<ObjectId> = if kids.is_empty() { vec![id] } else { kids.iter().filter_map(|k| k.as_reference().ok()).collect() };
    for wid in widgets {
        let Ok(w) = doc.get_dictionary(wid) else { continue };
        let Some(r) = rect(doc, w) else { continue };
        let page = annot_page.get(&wid).copied().or_else(|| w.get(b"P").ok().and_then(|p| p.as_reference().ok()).and_then(|p| doc.get_pages().into_iter().find(|(_, id)| *id == p).map(|(n, _)| n as usize)));
        let Some(page) = page else { continue };
        let flags = w.get(b"F").and_then(Object::as_i64).unwrap_or(0);
        if flags & 2 != 0 {
            continue; // oculto
        }
        let on = dict(doc, w, b"AP").and_then(|ap| dict(doc, ap, b"N")).and_then(|n| n.iter().map(|(k, _)| k).find(|k| k.as_slice() != b"Off").map(|k| name_str(k))).unwrap_or_else(|| "Yes".into());
        s.widgets.push(Widget { field: fi, page, id: wid, rect: r, on });
    }
}

/// Los campos de firma que están firmados: su nombre, su hueco y el
/// diccionario de la firma (/V).
pub(crate) fn read_sig_fields(doc: &Document) -> Vec<(String, ObjectId, Dictionary)> {
    fn walk(doc: &Document, o: &Object, prefix: &str, ft: Option<Vec<u8>>, out: &mut Vec<(String, ObjectId, Dictionary)>, depth: usize) {
        let Ok(id) = o.as_reference() else { return };
        let Ok(d) = doc.get_dictionary(id) else { return };
        if depth > 30 {
            return;
        }
        let name = match d.get(b"T").ok().and_then(|t| text(doc, t)) {
            Some(t) if prefix.is_empty() => t,
            Some(t) => format!("{prefix}.{t}"),
            None => prefix.to_string(),
        };
        let ft = d.get(b"FT").and_then(Object::as_name).ok().map(|f| f.to_vec()).or(ft);
        let kids: Vec<Object> = d.get(b"Kids").ok().map(|k| deref(doc, k)).and_then(|k| k.as_array().ok()).cloned().unwrap_or_default();
        if ft.as_deref() == Some(b"Sig") {
            if let Some(v) = d.get(b"V").ok().map(|v| deref(doc, v)).and_then(|v| v.as_dict().ok()) {
                let wid = kids.first().and_then(|k| k.as_reference().ok()).unwrap_or(id);
                out.push((name, wid, v.clone()));
                return;
            }
        }
        for k in &kids {
            walk(doc, k, &name, ft.clone(), out, depth + 1);
        }
    }
    let mut out = Vec::new();
    let Ok(cat) = doc.catalog() else { return out };
    let Some(form) = dict(doc, cat, b"AcroForm") else { return out };
    let fields = form.get(b"Fields").ok().map(|f| deref(doc, f)).and_then(|f| f.as_array().ok()).cloned().unwrap_or_default();
    for f in &fields {
        walk(doc, f, "", None, &mut out, 0);
    }
    out
}

/// El JavaScript de una acción de /AA (texto o stream).
fn js_action(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    let act = dict(doc, d, b"AA").and_then(|aa| dict(doc, aa, key))?;
    let js = act.get(b"JS").ok()?;
    let s = match deref(doc, js) {
        Object::Stream(st) => String::from_utf8_lossy(&st.decompressed_content().unwrap_or_else(|_| st.content.clone())).into_owned(),
        o => text(doc, o)?,
    };
    (!s.trim().is_empty()).then_some(s)
}

/// El tamaño de letra de un «/Helv 10 Tf 0 g».
fn parse_da(da: &str) -> (f32, ()) {
    let toks: Vec<&str> = da.split_whitespace().collect();
    let size = toks.iter().position(|t| *t == "Tf").and_then(|i| i.checked_sub(1)).and_then(|i| toks[i].parse::<f32>().ok()).unwrap_or(0.0);
    (size.max(0.0), ())
}

// ---- enlaces e índice -------------------------------------------------------------

fn link_target(doc: &Document, d: &Dictionary, index: &HashMap<ObjectId, usize>, here: usize) -> Option<Target> {
    if let Ok(dest) = d.get(b"Dest") {
        return dest_target(doc, dest, index);
    }
    let a = dict(doc, d, b"A")?;
    match a.get(b"S").and_then(Object::as_name).ok()? {
        b"GoTo" => dest_target(doc, a.get(b"D").ok()?, index),
        b"URI" => text(doc, a.get(b"URI").ok()?).map(|u| Target::Uri(u.trim().to_string())),
        b"Named" => {
            let n = index.len();
            let p = match a.get(b"N").and_then(Object::as_name).ok()? {
                b"NextPage" => here + 1,
                b"PrevPage" => here.saturating_sub(1),
                b"FirstPage" => 1,
                b"LastPage" => n,
                _ => return None,
            };
            (1..=n).contains(&p).then_some(Target::Page(p, None))
        }
        _ => None,
    }
}

/// Un destino: [página /XYZ x y zoom], [página /FitH y]…, o su nombre.
pub(crate) fn dest_target(doc: &Document, o: &Object, index: &HashMap<ObjectId, usize>) -> Option<Target> {
    match deref(doc, o) {
        Object::Array(a) => {
            let page = match a.first()? {
                Object::Reference(id) => *index.get(id)?,
                Object::Integer(n) => *n as usize + 1,
                _ => return None,
            };
            let kind = a.get(1).and_then(|k| k.as_name().ok()).unwrap_or(b"Fit");
            let at = |i: usize| a.get(i).and_then(|o| num(doc, o));
            let xy = match kind {
                b"XYZ" => at(3).map(|y| (at(2).unwrap_or(0.0), y)),
                b"FitH" | b"FitBH" => at(2).map(|y| (0.0, y)),
                b"FitR" => at(5).map(|y| (at(2).unwrap_or(0.0), y)),
                _ => None,
            };
            Some(Target::Page(page, xy))
        }
        Object::Dictionary(d) => dest_target(doc, d.get(b"D").ok()?, index),
        Object::Name(n) => named_dest(doc, n).and_then(|d| dest_target(doc, &d, index)),
        Object::String(s, _) => named_dest(doc, s).and_then(|d| dest_target(doc, &d, index)),
        _ => None,
    }
}

/// Un destino con nombre: en /Dests del catálogo o en el árbol /Names /Dests.
pub(crate) fn named_dest(doc: &Document, name: &[u8]) -> Option<Object> {
    let cat = doc.catalog().ok()?;
    if let Some(d) = dict(doc, cat, b"Dests").and_then(|d| d.get(name).ok()) {
        return Some(deref(doc, d).clone());
    }
    let tree = dict(doc, cat, b"Names").and_then(|n| dict(doc, n, b"Dests"))?;
    name_tree(doc, tree, name, 0)
}

pub(crate) fn name_tree(doc: &Document, node: &Dictionary, name: &[u8], depth: usize) -> Option<Object> {
    if depth > 30 {
        return None;
    }
    if let Some(Object::Array(names)) = node.get(b"Names").ok().map(|n| deref(doc, n)) {
        for pair in names.chunks(2) {
            if let [k, v] = pair {
                if deref(doc, k).as_str().ok() == Some(name) {
                    return Some(deref(doc, v).clone());
                }
            }
        }
    }
    if let Some(Object::Array(kids)) = node.get(b"Kids").ok().map(|k| deref(doc, k)) {
        for k in kids {
            let Ok(kd) = deref(doc, k).as_dict() else { continue };
            // Si dice entre qué nombres está, solo se baja por el que toca.
            if let Some(Object::Array(lim)) = kd.get(b"Limits").ok().map(|l| deref(doc, l)) {
                if let (Some(lo), Some(hi)) = (lim.first().and_then(|o| deref(doc, o).as_str().ok()), lim.get(1).and_then(|o| deref(doc, o).as_str().ok())) {
                    if name < lo || name > hi {
                        continue;
                    }
                }
            }
            if let Some(found) = name_tree(doc, kd, name, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn outline(doc: &Document, index: &HashMap<ObjectId, usize>) -> Vec<Mark> {
    let mut out = Vec::new();
    let Some(first) = doc.catalog().ok().and_then(|c| dict(doc, c, b"Outlines")).and_then(|o| o.get(b"First").ok()).and_then(|f| f.as_reference().ok()) else { return out };
    let mut seen = HashSet::new();
    walk_outline(doc, first, 0, index, &mut out, &mut seen);
    out
}

fn walk_outline(doc: &Document, mut id: ObjectId, level: usize, index: &HashMap<ObjectId, usize>, out: &mut Vec<Mark>, seen: &mut HashSet<ObjectId>) {
    while seen.insert(id) && out.len() < 20_000 && level < 40 {
        let Ok(d) = doc.get_dictionary(id) else { return };
        let title = d.get(b"Title").ok().and_then(|t| text(doc, t)).unwrap_or_default();
        let to = if let Ok(dest) = d.get(b"Dest") {
            dest_target(doc, dest, index)
        } else {
            link_target(doc, d, index, 1)
        };
        out.push(Mark { title: title.trim().replace(['\r', '\n'], " "), level, to });
        if let Some(child) = d.get(b"First").ok().and_then(|f| f.as_reference().ok()) {
            walk_outline(doc, child, level + 1, index, out, seen);
        }
        match d.get(b"Next").ok().and_then(|n| n.as_reference().ok()) {
            Some(next) => id = next,
            None => return,
        }
    }
}

// ---- guardar ------------------------------------------------------------------------

/// Guarda en `to` el PDF de `from` con los valores nuevos de los campos
/// (campo → valor) y las firmas.
pub fn save(from: &Path, to: &Path, fields: &[Field], widgets: &[Widget], changed: &HashSet<usize>, stamps: &[Stamp]) -> Result<(), String> {
    let mut doc = load(from)?;
    let state = doc.encryption_state.clone();
    for &fi in changed {
        let Some(f) = fields.get(fi) else { continue };
        let mine: Vec<&Widget> = widgets.iter().filter(|w| w.field == fi).collect();
        match &f.kind {
            Kind::Check | Kind::Radio => {
                let v = if f.value.is_empty() { "Off" } else { f.value.as_str() };
                if let Ok(d) = doc.get_dictionary_mut(f.id) {
                    d.set("V", Object::Name(name_bytes(v)));
                }
                // Si el campo es una opción de un grupo, el valor va en el grupo.
                for w in mine {
                    if let Ok(d) = doc.get_dictionary_mut(w.id) {
                        d.set("AS", Object::Name(if w.on == v { name_bytes(v) } else { b"Off".to_vec() }));
                    }
                }
            }
            Kind::Sig => {}
            Kind::Text { .. } | Kind::Choice { .. } => {
                if let Ok(d) = doc.get_dictionary_mut(f.id) {
                    d.set("V", lopdf::text_string(&f.value));
                }
                for w in mine {
                    let r = w.rect;
                    let (bw, bh) = (r[2] - r[0], r[3] - r[1]);
                    let shown = match &f.kind {
                        Kind::Choice { options, .. } => options.iter().find(|(e, _)| *e == f.value).map(|(_, s)| s.clone()).unwrap_or_else(|| f.value.clone()),
                        Kind::Text { password: true, .. } => "*".repeat(f.value.chars().count()),
                        _ => crate::pdfjs::shown(f),
                    };
                    let content = appearance(&f.kind, &shown, f.size, f.align, bw, bh);
                    let mut font = Dictionary::new();
                    font.set("Type", Object::Name(b"Font".to_vec()));
                    font.set("Subtype", Object::Name(b"Type1".to_vec()));
                    font.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
                    font.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
                    let mut fonts = Dictionary::new();
                    fonts.set("CidHelv", Object::Dictionary(font));
                    let mut res = Dictionary::new();
                    res.set("Font", Object::Dictionary(fonts));
                    let mut sd = Dictionary::new();
                    sd.set("Type", Object::Name(b"XObject".to_vec()));
                    sd.set("Subtype", Object::Name(b"Form".to_vec()));
                    sd.set("BBox", Object::Array(vec![0.into(), 0.into(), Object::Real(bw), Object::Real(bh)]));
                    sd.set("Resources", Object::Dictionary(res));
                    let mut st = Stream::new(sd, content);
                    let _ = st.compress();
                    let ap = doc.add_object(Object::Stream(st));
                    if let Ok(d) = doc.get_dictionary_mut(w.id) {
                        let mut apd = Dictionary::new();
                        apd.set("N", Object::Reference(ap));
                        d.set("AP", Object::Dictionary(apd));
                        // Por si estaba oculto para dibujarlo (no debería) o era de otro.
                        if let Ok(fl) = d.get(b"F").and_then(Object::as_i64) {
                            d.set("F", Object::Integer(fl & !2));
                        }
                    }
                }
            }
        }
    }
    if !changed.is_empty() {
        // Que los demás programas rehagan lo que se ve si quieren, y sin XFA
        // (si no, Acrobat enseña el XFA, sin lo rellenado aquí).
        let form_ref = doc.catalog().ok().and_then(|c| c.get(b"AcroForm").ok()).cloned();
        let form = match form_ref {
            Some(Object::Reference(id)) => doc.get_dictionary_mut(id).ok(),
            Some(Object::Dictionary(_)) => doc.catalog_mut().ok().and_then(|c| c.get_mut(b"AcroForm").ok()).and_then(|o| o.as_dict_mut().ok()),
            _ => None,
        };
        if let Some(form) = form {
            form.set("NeedAppearances", Object::Boolean(true));
            form.remove(b"XFA");
        }
    }
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    for (k, st) in stamps.iter().enumerate() {
        let pid = *pages.get(st.page.wrapping_sub(1)).ok_or("no existe la página")?;
        let img = image_xobject(&mut doc, &st.image, st.clear_white)?;
        let name = format!("CidFirma{}", k + 1);
        add_xobject(&mut doc, pid, &name, img)?;
        let [p0, p1, p2] = st.corners;
        let cm = [p1.0 - p0.0, p1.1 - p0.1, p2.0 - p0.0, p2.1 - p0.1, p0.0, p0.1];
        let ops = format!("q {} {} {} {} {} {} cm /{name} Do Q", f(cm[0]), f(cm[1]), f(cm[2]), f(cm[3]), f(cm[4]), f(cm[5]));
        wrap_contents(&mut doc, pid, ops.into_bytes())?;
    }
    if let Some(state) = state {
        doc.encrypt(&state).map_err(|e| e.to_string())?;
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(to, &out).map_err(|e| e.to_string())
}

pub(crate) fn f(x: f64) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Lo que se dibuja en un campo de texto: Helvetica, con su tamaño (o el
/// que quepa), alineado, en casillas o en varias líneas.
fn appearance(kind: &Kind, value: &str, size: f32, align: u8, w: f64, h: f64) -> Vec<u8> {
    let pad = 2.0;
    let (multi, comb, max) = match kind {
        Kind::Text { multi, comb, max, .. } => (*multi, *comb, *max),
        _ => (false, false, None),
    };
    let mut fs = size as f64;
    let lines: Vec<String> = if multi {
        if fs <= 0.0 {
            fs = 10.0;
            // Que quepa de alto: se va bajando la letra.
            while fs > 4.0 && wrap(value, w - 2.0 * pad, fs).len() as f64 * fs * 1.15 > h - 2.0 * pad {
                fs -= 0.5;
            }
        }
        wrap(value, w - 2.0 * pad, fs)
    } else {
        if fs <= 0.0 {
            fs = ((h - 2.0 * pad) * 0.75).clamp(4.0, 12.0);
            let tw = width(value) / 1000.0;
            if !comb && tw > 0.0 && tw * fs > w - 2.0 * pad {
                fs = ((w - 2.0 * pad) / tw).max(4.0);
            }
        }
        vec![value.to_string()]
    };
    let mut c = format!("/Tx BMC\nq\n{} {} {} {} re W n\nBT\n/CidHelv {} Tf\n0 g\n", f(1.0), f(1.0), f(w - 2.0), f(h - 2.0), f(fs));
    if comb && max.is_some() {
        let n = max.unwrap_or(1).max(1);
        let cell = w / n as f64;
        let y = (h - fs * 0.72) / 2.0;
        for (i, ch) in value.chars().take(n).enumerate() {
            let s = ch.to_string();
            let x = cell * i as f64 + (cell - width(&s) / 1000.0 * fs) / 2.0;
            c.push_str(&format!("1 0 0 1 {} {} Tm ({}) Tj\n", f(x), f(y), escape(&s)));
        }
    } else {
        let lead = fs * 1.15;
        let first = if multi { h - pad - fs * 0.9 } else { (h - fs * 0.72) / 2.0 };
        for (i, line) in lines.iter().enumerate() {
            let tw = width(line) / 1000.0 * fs;
            let x = match align {
                1 => (w - tw) / 2.0,
                2 => w - pad - tw,
                _ => pad,
            };
            c.push_str(&format!("1 0 0 1 {} {} Tm ({}) Tj\n", f(x), f(first - lead * i as f64), escape(line)));
        }
    }
    c.push_str("ET\nQ\nEMC\n");
    c.into_bytes()
}

/// Partir el texto en líneas que quepan en `w` puntos.
pub(crate) fn wrap(text: &str, w: f64, fs: f64) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && width(&cand) / 1000.0 * fs > w {
                out.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = cand;
            }
        }
        out.push(line);
    }
    out
}

/// Lo que mide un texto en Helvetica (en milésimas del tamaño de la letra).
pub fn width(s: &str) -> f64 {
    s.chars().map(|c| win_ansi(c).map(|b| if b >= 32 { HELV[(b - 32) as usize] } else { 0 }).filter(|w| *w > 0).unwrap_or(556) as f64).sum()
}

/// La letra en WinAnsi (la codificación de Helvetica que se usa aquí).
pub(crate) fn win_ansi(c: char) -> Option<u8> {
    let u = c as u32;
    if (32..127).contains(&u) || (160..256).contains(&u) {
        return Some(u as u8);
    }
    Some(match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        _ => return None,
    })
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let b = win_ansi(c).unwrap_or(b'?');
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            32..=126 => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out
}

/// Anchos de Helvetica (de su AFM) para los códigos 32 a 255 de WinAnsi.
const HELV: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0, 556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0, 0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

/// La imagen como XObject (con su transparencia aparte, en /SMask).
pub(crate) fn image_xobject(doc: &mut Document, path: &Path, clear_white: bool) -> Result<ObjectId, String> {
    let img = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Una firma no necesita más: así el PDF no crece de más.
    let img = if img.width() > 1600 || img.height() > 1600 { img.resize(1600, 1600, image::imageops::FilterType::Lanczos3) } else { img };
    let mut rgba = img.to_rgba8();
    if clear_white {
        clear_background(&mut rgba);
    }
    let (w, h) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    for p in rgba.pixels() {
        rgb.extend_from_slice(&p.0[..3]);
        alpha.push(p.0[3]);
    }
    let base = |cs: &str| {
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"XObject".to_vec()));
        d.set("Subtype", Object::Name(b"Image".to_vec()));
        d.set("Width", Object::Integer(w as i64));
        d.set("Height", Object::Integer(h as i64));
        d.set("ColorSpace", Object::Name(cs.as_bytes().to_vec()));
        d.set("BitsPerComponent", Object::Integer(8));
        d
    };
    let mut d = base("DeviceRGB");
    if alpha.iter().any(|a| *a < 255) {
        let mut m = Stream::new(base("DeviceGray"), alpha);
        let _ = m.compress();
        let mid = doc.add_object(Object::Stream(m));
        d.set("SMask", Object::Reference(mid));
    }
    let mut s = Stream::new(d, rgb);
    let _ = s.compress();
    Ok(doc.add_object(Object::Stream(s)))
}

/// Lo casi blanco, transparente (y lo de en medio, un poco), para que la
/// firma hecha foto no tape lo de debajo.
pub fn clear_background(img: &mut image::RgbaImage) {
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        let light = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
        // Hasta 170 se queda; de 170 a 225 se va aclarando; desde 225, nada.
        let keep = if light <= 170 { 255 } else if light >= 225 { 0 } else { 255 * (225 - light) / 55 };
        p.0[3] = (a as u32 * keep / 255) as u8;
    }
}

/// Pone el XObject en los recursos de la página (sin tocar los de otras).
pub(crate) fn add_xobject(doc: &mut Document, pid: ObjectId, name: &str, img: ObjectId) -> Result<(), String> {
    // Los recursos de la página: suyos, en otro objeto o heredados del padre.
    let own = doc.get_dictionary(pid).map_err(|e| e.to_string())?.get(b"Resources").ok().cloned();
    let mut res = match own {
        Some(Object::Reference(id)) => doc.get_dictionary(id).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => {
            let mut up = doc.get_dictionary(pid).ok().and_then(|d| d.get(b"Parent").ok()).and_then(|p| p.as_reference().ok());
            let mut found = Dictionary::new();
            let mut n = 0;
            while let Some(id) = up.filter(|_| n < 30) {
                let Ok(d) = doc.get_dictionary(id) else { break };
                if let Ok(r) = d.get(b"Resources") {
                    found = deref(doc, r).as_dict().cloned().unwrap_or_default();
                    break;
                }
                up = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
                n += 1;
            }
            found
        }
    };
    let mut xo = res.get(b"XObject").ok().map(|x| deref(doc, x)).and_then(|x| x.as_dict().ok()).cloned().unwrap_or_default();
    xo.set(name, Object::Reference(img));
    res.set("XObject", Object::Dictionary(xo));
    // Una copia solo para esta página: los recursos pueden ser de varias.
    let page = doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?;
    page.set("Resources", Object::Dictionary(res));
    Ok(())
}

/// Añade `ops` al final de lo que se dibuja en la página, con lo de antes
/// entre q y Q para que no le cambie nada.
pub(crate) fn wrap_contents(doc: &mut Document, pid: ObjectId, ops: Vec<u8>) -> Result<(), String> {
    let old = doc.get_dictionary(pid).map_err(|e| e.to_string())?.get(b"Contents").ok().cloned();
    let mut list: Vec<Object> = match old {
        Some(Object::Reference(id)) => match doc.get_object(id) {
            Ok(Object::Array(a)) => a.clone(),
            _ => vec![Object::Reference(id)],
        },
        Some(Object::Array(a)) => a,
        _ => Vec::new(),
    };
    let wrapped = !list.is_empty();
    if wrapped {
        let q = doc.add_object(Object::Stream(Stream::new(Dictionary::new(), b"q\n".to_vec())));
        list.insert(0, Object::Reference(q));
    }
    let mut body = if wrapped { b"\nQ\n".to_vec() } else { Vec::new() };
    body.extend_from_slice(&ops);
    body.push(b'\n');
    let mut s = Stream::new(Dictionary::new(), body);
    let _ = s.compress();
    let id = doc.add_object(Object::Stream(s));
    list.push(Object::Reference(id));
    doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Contents", Object::Array(list));
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Un formulario pequeño, hecho a mano: un texto, una casilla, dos
    /// opciones, un enlace a la página 2 y un marcador.
    pub fn sample() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(lopdf::dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let c1 = doc.add_object(Stream::new(Dictionary::new(), b"BT /F1 12 Tf 50 750 Td (Nombre:) Tj ET".to_vec()));
        let c2 = doc.add_object(Stream::new(Dictionary::new(), b"BT /F1 12 Tf 50 750 Td (Dos) Tj ET".to_vec()));
        let p2 = doc.add_object(lopdf::dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c2 });
        let p1 = doc.new_object_id();
        let name = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => Object::string_literal("nombre"), "Rect" => vec![100.into(), 740.into(), 300.into(), 760.into()], "P" => p1, "DA" => Object::string_literal("/Helv 0 Tf 0 g") });
        let yes = doc.add_object(Stream::new(Dictionary::new(), b"0 g 2 2 10 10 re f".to_vec()));
        let off = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
        let check = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Btn", "T" => Object::string_literal("acepto"), "Rect" => vec![100.into(), 700.into(), 114.into(), 714.into()], "AP" => lopdf::dictionary! { "N" => lopdf::dictionary! { b"S\xed".to_vec() => yes, "Off" => off } }, "AS" => "Off" });
        let radio = doc.new_object_id();
        let r1 = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Widget", "Parent" => radio, "Rect" => vec![100.into(), 660.into(), 114.into(), 674.into()], "AP" => lopdf::dictionary! { "N" => lopdf::dictionary! { "uno" => yes, "Off" => off } }, "AS" => "Off" });
        let r2 = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Widget", "Parent" => radio, "Rect" => vec![150.into(), 660.into(), 164.into(), 674.into()], "AP" => lopdf::dictionary! { "N" => lopdf::dictionary! { "dos" => yes, "Off" => off } }, "AS" => "Off" });
        doc.objects.insert(radio, Object::Dictionary(lopdf::dictionary! { "FT" => "Btn", "Ff" => 1 << 15, "T" => Object::string_literal("grupo"), "Kids" => vec![r1.into(), r2.into()] }));
        let link = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![50.into(), 600.into(), 150.into(), 620.into()], "Dest" => vec![p2.into(), "XYZ".into(), 0.into(), 500.into(), Object::Null] });
        doc.objects.insert(
            p1,
            Object::Dictionary(lopdf::dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c1, "Annots" => vec![name.into(), check.into(), r1.into(), r2.into(), link.into()] }),
        );
        doc.objects.insert(
            pages_id,
            Object::Dictionary(lopdf::dictionary! { "Type" => "Pages", "Kids" => vec![p1.into(), p2.into()], "Count" => 2, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Resources" => lopdf::dictionary! { "Font" => lopdf::dictionary! { "F1" => font } } }),
        );
        let outlines = doc.new_object_id();
        let item = doc.add_object(lopdf::dictionary! { "Title" => lopdf::text_string("Capítulo 2"), "Parent" => outlines, "Dest" => vec![p2.into(), "Fit".into()] });
        doc.objects.insert(outlines, Object::Dictionary(lopdf::dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }));
        let form = doc.add_object(lopdf::dictionary! { "Fields" => vec![name.into(), check.into(), radio.into()], "DA" => Object::string_literal("/Helv 0 Tf 0 g") });
        let cat = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id, "AcroForm" => form, "Outlines" => outlines });
        doc.trailer.set("Root", cat);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn leer_y_rellenar_un_formulario() {
        let dir = std::env::temp_dir().join(format!("cid-pdfdoc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("form.pdf");
        std::fs::write(&src, sample()).unwrap();
        let s = read(&src).unwrap();
        assert_eq!(s.outline.len(), 1);
        assert_eq!(s.outline[0].title, "Capítulo 2");
        assert_eq!(s.outline[0].to, Some(Target::Page(2, None)));
        assert_eq!(s.links.len(), 1);
        assert_eq!(s.links[0].to, Target::Page(2, Some((0.0, 500.0))));
        let names: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["nombre", "acepto", "grupo"]);
        assert_eq!(s.fields[2].kind, Kind::Radio);
        assert_eq!(s.widgets.iter().filter(|w| w.field == 2).map(|w| w.on.as_str()).collect::<Vec<_>>(), ["uno", "dos"]);
        assert!(s.bare.is_some());
        // Rellenar, firmar y volver a leer.
        let mut fields = s.fields.clone();
        fields[0].value = "José Ñandú (prueba)".into();
        assert_eq!(s.widgets[1].on, "Sí", "el nombre en Latin-1, tal cual");
        fields[1].value = "Sí".into();
        fields[2].value = "dos".into();
        let png = dir.join("firma.png");
        image::RgbaImage::from_fn(40, 20, |x, _| if x % 7 == 0 { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) }).save(&png).unwrap();
        let stamp = Stamp { page: 1, corners: [(300.0, 100.0), (400.0, 100.0), (300.0, 150.0)], image: png, clear_white: true };
        let out = dir.join("out.pdf");
        save(&src, &out, &fields, &s.widgets, &[0, 1, 2].into_iter().collect(), &[stamp]).unwrap();
        let again = read(&out).unwrap();
        let vals: Vec<&str> = again.fields.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(vals, ["José Ñandú (prueba)", "Sí", "dos"]);
        let doc = load(&out).unwrap();
        let page = doc.get_pages()[&1];
        let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();
        assert!(content.contains("/CidFirma1 Do"), "{content}");
        assert_eq!(crate::pdf::info(&out).unwrap().0, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn texto_en_helvetica() {
        assert_eq!(width("Aa"), 667.0 + 556.0);
        assert_eq!(escape("(Ñ)\\"), "\\(\\321\\)\\\\");
        assert_eq!(wrap("uno dos tres", 40.0, 10.0), ["uno dos", "tres"]);
        let ap = String::from_utf8(appearance(&Kind::Text { multi: false, comb: true, max: Some(3), password: false }, "123", 10.0, 0, 30.0, 12.0)).unwrap();
        assert_eq!(ap.matches(" Tj").count(), 3);
    }

    /// Con un PDF de verdad: `CID_PDF=form.pdf CID_OUT=dir cargo test real_form -- --ignored`.
    #[test]
    #[ignore]
    fn real_form() {
        let (Ok(src), Ok(out)) = (std::env::var("CID_PDF"), std::env::var("CID_OUT")) else { return };
        let (src, out) = (std::path::PathBuf::from(src), std::path::PathBuf::from(out));
        let t = std::time::Instant::now();
        let s = read(&src).unwrap();
        if let Some(bare) = &s.bare {
            std::fs::write(out.join("sin-campos.pdf"), bare).unwrap();
        }
        eprintln!("leído en {:?}: {} campos, {} huecos, {} enlaces, {} marcadores, xfa {}", t.elapsed(), s.fields.len(), s.widgets.len(), s.links.len(), s.outline.len(), s.xfa);
        let mut fields = s.fields.clone();
        let mut changed = HashSet::new();
        for (i, f) in fields.iter_mut().enumerate() {
            if f.readonly {
                continue;
            }
            match &f.kind {
                Kind::Text { max, .. } => {
                    let v = "Ñandú 12345678Z";
                    f.value = max.map(|m| v.chars().take(m).collect()).unwrap_or_else(|| v.to_string());
                }
                Kind::Check | Kind::Radio => f.value = s.widgets.iter().find(|w| w.field == i).map(|w| w.on.clone()).unwrap_or_default(),
                Kind::Choice { options, .. } => f.value = options.last().map(|o| o.0.clone()).unwrap_or_default(),
                Kind::Sig => continue,
            }
            changed.insert(i);
        }
        let png = out.join("firma.png");
        image::RgbImage::from_fn(300, 100, |x, y| if (x as i32 - 150).abs() + ((y as i32 - 50) * 3).abs() < 120 && x % 9 < 3 { image::Rgb([20, 30, 120]) } else { image::Rgb([250, 250, 245]) }).save(&png).unwrap();
        let stamps = [Stamp { page: 1, corners: [(350.0, 80.0), (500.0, 80.0), (350.0, 130.0)], image: png, clear_white: true }];
        let dst = out.join("relleno.pdf");
        let t = std::time::Instant::now();
        save(&src, &dst, &fields, &s.widgets, &changed, &stamps).unwrap();
        eprintln!("guardado en {:?}", t.elapsed());
        let again = read(&dst).unwrap();
        let same = again.fields.iter().zip(&fields).filter(|(a, b)| a.value == b.value).count();
        eprintln!("al releer: {same} de {} valores iguales", fields.len());
        for n in 1..=crate::pdf::info(&dst).unwrap().0.min(3) {
            let img = crate::pdf::render_page(&dst, n, 1200).unwrap();
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
            image::RgbaImage::from_raw(img.resolution()[0] as u32, img.resolution()[1] as u32, rgba).unwrap().save(out.join(format!("pagina{n}.png"))).unwrap();
        }
    }
}
