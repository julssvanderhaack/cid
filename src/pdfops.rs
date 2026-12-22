//! Cambiar un PDF por dentro, con lopdf: ordenar las páginas (girar,
//! borrar, mover, insertar, extraer, combinar), las anotaciones (resaltar,
//! notas, texto, dibujos y formas, con su apariencia para que se vean en
//! cualquier lector), las marcas de agua, los encabezados y los números de
//! página, la capa de texto invisible del OCR, las contraseñas y los datos
//! de los formularios (FDF y XFDF).
//!
//! Los sitios llegan en puntos de la página tal como se ve (girada si lo
//! está, con el origen arriba a la izquierda), como los usa el lector; aquí
//! se pasan a los del PDF con [`Frame`].

use crate::pdfdoc::{deref, escape, f, name_str, num, text, width, wrap};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Una transformación [a b c d e f] (x' = a·x + c·y + e, y' = b·x + d·y + f).
pub type M = [f64; 6];

/// Primero `a` y luego `b`.
pub fn mul(a: &M, b: &M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}

pub fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub fn invert(m: &M) -> M {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
}

fn real(x: f64) -> Object {
    Object::Real(x as _)
}

fn name(s: &str) -> Object {
    Object::Name(s.as_bytes().to_vec())
}

// ---- cargar y guardar -------------------------------------------------------------

/// El PDF entero (con la contraseña, si la lleva).
#[allow(deprecated)]
pub fn load(path: &Path, password: Option<&str>) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let doc = match password {
        Some(p) => Document::load_mem_with_password(&bytes, p),
        None => Document::load_mem(&bytes),
    };
    let doc = doc.map_err(|e| e.to_string())?;
    // Sin la contraseña buena se carga, pero sin descifrar.
    if doc.is_encrypted() {
        return Err(crate::i18n::tr("Hace falta la contraseña").into_owned());
    }
    Ok(doc)
}

/// Lo escribe en `to` (sin cifrar: el cifrado se pone al guardar de verdad).
pub fn write(doc: &mut Document, to: &Path) -> Result<(), String> {
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(to, &out).map_err(|e| e.to_string())
}

/// Dos objetos iguales (los flujos, sin mirar dónde estaban en el fichero).
fn same(a: &Object, b: &Object) -> bool {
    match (a, b) {
        (Object::Stream(x), Object::Stream(y)) => x.dict == y.dict && x.content == y.content,
        _ => a == b,
    }
}

/// Los bytes de `orig` con lo cambiado en `new` añadido al final (una
/// actualización incremental): lo de antes queda tal cual, byte a byte (y
/// con ello las firmas). Con contraseña, lo añadido se cifra con las mismas
/// claves. Devuelve `None` si no ha cambiado nada; un error si no se puede
/// (un PDF reparado al leerlo, sin tabla de referencias fiable).
#[allow(deprecated)]
pub fn incremental(orig: &[u8], password: Option<&str>, new: &Document) -> Result<Option<Vec<u8>>, String> {
    let prev = match password {
        Some(p) => Document::load_mem_with_password(orig, p),
        None => Document::load_mem(orig),
    }
    .map_err(|e| e.to_string())?;
    if prev.is_encrypted() {
        return Err("hace falta la contraseña".into());
    }
    if prev.xref_start == 0 {
        return Err("el PDF estaba dañado".into());
    }
    let mut inc = lopdf::IncrementalDocument::create_from(orig.to_vec(), prev);
    let mut changed = 0;
    for (id, obj) in &new.objects {
        let old = inc.get_prev_documents().objects.get(id);
        if old.is_some_and(|o| same(o, obj)) {
            continue;
        }
        // Lo que se regenera al guardar (las tablas en flujo) no se copia.
        if let Object::Stream(s) = obj {
            if matches!(s.dict.get(b"Type").ok(), Some(Object::Name(n)) if n == b"XRef" || n == b"ObjStm") {
                continue;
            }
        }
        inc.new_document.objects.insert(*id, obj.clone());
        changed += 1;
    }
    for key in [b"Root".as_slice(), b"Info"] {
        let (a, b) = (inc.get_prev_documents().trailer.get(key).ok().cloned(), new.trailer.get(key).ok().cloned());
        if a != b {
            match b {
                Some(o) => inc.new_document.trailer.set(key, o),
                None => {
                    inc.new_document.trailer.remove(key);
                }
            }
            changed += 1;
        }
    }
    if changed == 0 {
        return Ok(None);
    }
    inc.new_document.max_id = inc.new_document.max_id.max(new.max_id);
    inc.new_document.trailer.set("Size", Object::Integer(inc.new_document.max_id as i64 + 1));
    let mut out = Vec::new();
    inc.save_to(&mut out).map_err(|e| e.to_string())?;
    // Comprobado: se vuelve a leer y tiene lo mismo.
    let back = match password {
        Some(p) => Document::load_mem_with_password(&out, p),
        None => Document::load_mem(&out),
    }
    .map_err(|e| format!("la actualización no se lee: {e}"))?;
    if back.is_encrypted() || back.get_pages().len() != new.get_pages().len() {
        return Err("la actualización no se lee bien".into());
    }
    if password.is_none() && inc.get_prev_documents().encryption_state.is_none() {
        let pdf = hayro::hayro_syntax::Pdf::new(out.clone()).map_err(|e| format!("{e:?}"))?;
        if pdf.pages().len() != new.get_pages().len() {
            return Err("la actualización no se dibuja bien".into());
        }
    }
    Ok(Some(out))
}

/// Pide contraseña para abrirlo.
pub fn needs_password(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    match Document::load_mem(&bytes) {
        // Se carga igual, pero sin descifrar.
        Ok(d) => d.is_encrypted(),
        Err(e) => {
            let e = e.to_string().to_lowercase();
            e.contains("password") || e.contains("decrypt") || e.contains("encrypt")
        }
    }
}

// ---- las páginas ------------------------------------------------------------------

pub fn pages(doc: &Document) -> Vec<ObjectId> {
    doc.get_pages().into_values().collect()
}

/// Lo que una página tiene o hereda de sus padres.
pub(crate) fn inherited(doc: &Document, pid: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = Some(pid);
    for _ in 0..40 {
        let d = doc.get_dictionary(id?).ok()?;
        if let Ok(v) = d.get(key) {
            return Some(v.clone());
        }
        id = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
    }
    None
}

pub(crate) fn box_of(doc: &Document, pid: ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let o = inherited(doc, pid, key)?;
    let a = deref(doc, &o).as_array().ok()?;
    let v: Vec<f64> = a.iter().filter_map(|o| num(doc, o)).collect();
    (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn rotation(doc: &Document, pid: ObjectId) -> i64 {
    inherited(doc, pid, b"Rotate").and_then(|o| num(doc, &o)).map(|r| (r as i64).rem_euclid(360) / 90 * 90).unwrap_or(0)
}

/// Cómo se ve una página: su tamaño (girada) y lo que lleva de sus
/// coordenadas de PDF a las de la pantalla (origen arriba a la izquierda).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub t: M,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    pub fn of(doc: &Document, pid: ObjectId) -> Frame {
        let media = box_of(doc, pid, b"MediaBox").unwrap_or([0.0, 0.0, 595.0, 842.0]);
        let c = box_of(doc, pid, b"CropBox").map(|c| [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])]).filter(|c| c[2] > c[0] && c[3] > c[1]).unwrap_or(media);
        let (bw, bh) = (c[2] - c[0], c[3] - c[1]);
        match rotation(doc, pid) {
            90 => Frame { t: [0.0, 1.0, 1.0, 0.0, -c[1], -c[0]], w: bh, h: bw },
            180 => Frame { t: [-1.0, 0.0, 0.0, 1.0, c[2], -c[1]], w: bw, h: bh },
            270 => Frame { t: [0.0, -1.0, -1.0, 0.0, c[3], c[2]], w: bh, h: bw },
            _ => Frame { t: [1.0, 0.0, 0.0, -1.0, -c[0], c[3]], w: bw, h: bh },
        }
    }

    /// Un punto de la pantalla (y hacia abajo), en el PDF.
    pub fn pdf(&self, x: f64, y: f64) -> (f64, f64) {
        apply(&invert(&self.t), x, y)
    }

    /// Un rectángulo de la pantalla [x0, y0, x1, y1], en el PDF (sus límites).
    pub fn rect(&self, r: [f64; 4]) -> [f64; 4] {
        let pts = [self.pdf(r[0], r[1]), self.pdf(r[2], r[1]), self.pdf(r[0], r[3]), self.pdf(r[2], r[3])];
        let xs = pts.iter().map(|p| p.0);
        let ys = pts.iter().map(|p| p.1);
        [xs.clone().fold(f64::MAX, f64::min), ys.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.fold(f64::MIN, f64::max)]
    }

    /// Un rectángulo del PDF, en la pantalla.
    pub fn seen(&self, r: [f64; 4]) -> [f64; 4] {
        let pts = [apply(&self.t, r[0], r[1]), apply(&self.t, r[2], r[1]), apply(&self.t, r[0], r[3]), apply(&self.t, r[2], r[3])];
        let xs = pts.iter().map(|p| p.0);
        let ys = pts.iter().map(|p| p.1);
        [xs.clone().fold(f64::MAX, f64::min), ys.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.fold(f64::MIN, f64::max)]
    }

    /// El `cm` que deja dibujar como se ve la página, con la y hacia arriba
    /// (el origen abajo a la izquierda): así el texto sale derecho aunque
    /// la página esté girada.
    pub fn cm(&self) -> String {
        let m = mul(&[1.0, 0.0, 0.0, -1.0, 0.0, self.h], &invert(&self.t));
        format!("{} {} {} {} {} {} cm", f(m[0]), f(m[1]), f(m[2]), f(m[3]), f(m[4]), f(m[5]))
    }
}

/// Deja todas las páginas colgando del nodo raíz, cada una con lo que
/// heredaba: así se pueden reordenar. Devuelve el nodo raíz.
pub(crate) fn flatten(doc: &mut Document) -> Result<ObjectId, String> {
    let root = doc.catalog().map_err(|e| e.to_string())?.get(b"Pages").and_then(Object::as_reference).map_err(|e| e.to_string())?;
    for pid in pages(doc) {
        let own: Vec<(&[u8], Object)> = [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"]
            .into_iter()
            .filter(|k| doc.get_dictionary(pid).is_ok_and(|d| !d.has(k)))
            .filter_map(|k| inherited(doc, pid, k).map(|v| (k, v)))
            .collect();
        if let Ok(d) = doc.get_dictionary_mut(pid) {
            for (k, v) in own {
                d.set(k, v);
            }
        }
    }
    Ok(root)
}

/// Las páginas, en este orden (las que no están, fuera).
pub fn set_order(doc: &mut Document, order: &[ObjectId]) -> Result<(), String> {
    if order.is_empty() {
        return Err("el PDF se quedaría sin páginas".into());
    }
    let root = flatten(doc)?;
    for pid in order {
        doc.get_dictionary_mut(*pid).map_err(|e| e.to_string())?.set("Parent", Object::Reference(root));
    }
    let node = doc.get_dictionary_mut(root).map_err(|e| e.to_string())?;
    node.set("Kids", Object::Array(order.iter().map(|p| Object::Reference(*p)).collect()));
    node.set("Count", Object::Integer(order.len() as i64));
    Ok(())
}

/// Quita del formulario los campos que estaban en páginas que ya no están.
fn prune_fields(doc: &mut Document) {
    let on_pages: HashSet<ObjectId> = pages(doc)
        .iter()
        .filter_map(|p| doc.get_dictionary(*p).ok())
        .filter_map(|d| d.get(b"Annots").ok())
        .filter_map(|a| deref(doc, a).as_array().ok())
        .flatten()
        .filter_map(|o| o.as_reference().ok())
        .collect();
    let Some(form_id) = acroform(doc) else { return };
    fn keep(doc: &mut Document, list: Vec<Object>, on: &HashSet<ObjectId>, depth: usize) -> Vec<Object> {
        let mut out = Vec::new();
        for o in list {
            let Ok(id) = o.as_reference() else { continue };
            let Ok(d) = doc.get_dictionary(id).cloned() else { continue };
            let is_widget = d.has(b"Rect");
            if let Some(kids) = d.get(b"Kids").ok().and_then(|k| deref(doc, k).as_array().ok()).cloned() {
                if depth > 30 {
                    continue;
                }
                let kept = keep(doc, kids, on, depth + 1);
                if kept.is_empty() && !is_widget {
                    continue;
                }
                if let Ok(dm) = doc.get_dictionary_mut(id) {
                    dm.set("Kids", Object::Array(kept));
                }
                out.push(o);
            } else if !is_widget || on.contains(&id) {
                out.push(o);
            }
        }
        out
    }
    let fields = form_dict(doc, form_id).and_then(|f| f.get(b"Fields").ok()).map(|x| deref(doc, x)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
    let kept = keep(doc, fields, &on_pages, 0);
    if let Some(f) = form_dict_mut(doc, form_id) {
        f.set("Fields", Object::Array(kept));
    }
}

/// Dónde está el diccionario del formulario: en su objeto o dentro del catálogo.
#[derive(Clone, Copy)]
enum FormAt {
    Obj(ObjectId),
    Catalog,
}

fn acroform(doc: &Document) -> Option<FormAt> {
    match doc.catalog().ok()?.get(b"AcroForm").ok()? {
        Object::Reference(id) => Some(FormAt::Obj(*id)),
        Object::Dictionary(_) => Some(FormAt::Catalog),
        _ => None,
    }
}

fn form_dict(doc: &Document, at: FormAt) -> Option<&Dictionary> {
    match at {
        FormAt::Obj(id) => doc.get_dictionary(id).ok(),
        FormAt::Catalog => doc.catalog().ok()?.get(b"AcroForm").ok()?.as_dict().ok(),
    }
}

fn form_dict_mut(doc: &mut Document, at: FormAt) -> Option<&mut Dictionary> {
    match at {
        FormAt::Obj(id) => doc.get_dictionary_mut(id).ok(),
        FormAt::Catalog => doc.catalog_mut().ok()?.get_mut(b"AcroForm").ok()?.as_dict_mut().ok(),
    }
}

/// El formulario (si no hay, uno vacío).
fn ensure_form(doc: &mut Document) -> Result<FormAt, String> {
    if let Some(at) = acroform(doc) {
        return Ok(at);
    }
    let id = doc.add_object(lopdf::dictionary! { "Fields" => Vec::<Object>::new() });
    doc.catalog_mut().map_err(|e| e.to_string())?.set("AcroForm", Object::Reference(id));
    Ok(FormAt::Obj(id))
}

fn add_fields(doc: &mut Document, new: Vec<Object>) -> Result<(), String> {
    let at = ensure_form(doc)?;
    let mut fields = form_dict(doc, at).and_then(|f| f.get(b"Fields").ok()).map(|x| deref(doc, x)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
    fields.extend(new);
    form_dict_mut(doc, at).ok_or("sin formulario")?.set("Fields", Object::Array(fields));
    Ok(())
}

/// Gira las páginas `which` (desde 1) `by` grados (90, -90, 180).
pub fn rotate(doc: &mut Document, which: &[usize], by: i64) -> Result<(), String> {
    flatten(doc)?;
    let all = pages(doc);
    for n in which {
        let pid = *all.get(n.wrapping_sub(1)).ok_or("no existe la página")?;
        let r = rotation(doc, pid);
        doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Rotate", Object::Integer((r + by).rem_euclid(360)));
    }
    Ok(())
}

/// Borra las páginas `which` (desde 1).
pub fn delete(doc: &mut Document, which: &[usize]) -> Result<(), String> {
    let all = pages(doc);
    let keep: Vec<ObjectId> = all.iter().enumerate().filter(|(i, _)| !which.contains(&(i + 1))).map(|(_, p)| *p).collect();
    let gone: HashSet<ObjectId> = all.iter().copied().filter(|p| !keep.contains(p)).collect();
    set_order(doc, &keep)?;
    crate::pdfmeta::forget_pages(doc, &gone)?;
    prune_fields(doc);
    doc.prune_objects();
    Ok(())
}

/// Mueve las páginas `which` (desde 1) delante de la que ahora es la
/// `before` (de 1 a n + 1: al final). Devuelve dónde ha quedado la primera.
pub fn move_to(doc: &mut Document, which: &[usize], before: usize) -> Result<usize, String> {
    let all = pages(doc);
    let mut moving: Vec<usize> = which.iter().copied().filter(|n| *n >= 1 && *n <= all.len()).collect();
    moving.sort_unstable();
    moving.dedup();
    let rest: Vec<usize> = (1..=all.len()).filter(|n| !moving.contains(n)).collect();
    let at = rest.iter().filter(|n| **n < before).count();
    let mut order: Vec<usize> = rest[..at].to_vec();
    order.extend(&moving);
    order.extend(&rest[at..]);
    set_order(doc, &order.iter().map(|n| all[n - 1]).collect::<Vec<_>>())?;
    Ok(at + 1)
}

/// Una página en blanco detrás de la `after` (0: al principio), del mismo tamaño.
pub fn insert_blank(doc: &mut Document, after: usize) -> Result<(), String> {
    let root = flatten(doc)?;
    let mut all = pages(doc);
    let like = all.get(after.saturating_sub(1).min(all.len().saturating_sub(1))).copied();
    let media = like.and_then(|p| box_of(doc, p, b"MediaBox")).unwrap_or([0.0, 0.0, 595.0, 842.0]);
    let rot = like.map(|p| rotation(doc, p)).unwrap_or(0);
    let content = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
    let page = doc.add_object(lopdf::dictionary! {
        "Type" => "Page",
        "Parent" => root,
        "MediaBox" => media.iter().map(|x| real(*x)).collect::<Vec<_>>(),
        "Rotate" => rot,
        "Resources" => Dictionary::new(),
        "Contents" => content,
    });
    all.insert(after.min(all.len()), page);
    set_order(doc, &all)
}

/// Mete las páginas de `other` detrás de la `after` (0: al principio), con
/// sus campos, sus destinos con nombre, sus capas, sus adjuntos y su índice
/// (dentro de una entrada `title`, si se da). Devuelve cuántas son.
pub fn insert_doc(doc: &mut Document, mut other: Document, after: usize, title: Option<&str>) -> Result<usize, String> {
    flatten(&mut other)?;
    other.renumber_objects_with(doc.max_id + 1);
    doc.max_id = doc.max_id.max(other.max_id);
    let extras = crate::pdfmeta::take_extras(&other);
    let theirs = pages(&other);
    let first = theirs.first().copied();
    let fields: Vec<Object> = other
        .catalog()
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .map(|f| deref(&other, f))
        .and_then(|f| f.as_dict().ok())
        .and_then(|f| f.get(b"Fields").ok())
        .map(|x| deref(&other, x))
        .and_then(|a| a.as_array().ok())
        .cloned()
        .unwrap_or_default();
    let n = theirs.len();
    doc.objects.extend(std::mem::take(&mut other.objects));
    let mut all = pages(doc);
    let at = after.min(all.len());
    all.splice(at..at, theirs);
    set_order(doc, &all)?;
    if !fields.is_empty() {
        add_fields(doc, fields)?;
    }
    crate::pdfmeta::put_extras(doc, extras, title, first)?;
    doc.prune_objects();
    Ok(n)
}

/// Junta varios PDF en uno: cada uno con una entrada en el índice (su
/// nombre), y su propio índice dentro.
pub fn combine(docs: Vec<(String, Document)>) -> Result<Document, String> {
    let mut it = docs.into_iter();
    let (name, mut doc) = it.next().ok_or("no hay PDF que juntar")?;
    flatten(&mut doc)?;
    let own = crate::pdfmeta::read_outline(&doc);
    let first = pages(&doc).first().copied().ok_or("el PDF no tiene páginas")?;
    let outline = vec![crate::pdfmeta::Node { title: name, dest: Some(Object::Array(vec![first.into(), "Fit".into()])), action: None, open: false, kids: own }];
    crate::pdfmeta::write_outline(&mut doc, &outline)?;
    for (name, other) in it {
        let at = pages(&doc).len();
        insert_doc(&mut doc, other, at, Some(&name))?;
    }
    doc.prune_objects();
    Ok(doc)
}

/// Un PDF nuevo con solo las páginas `which` (desde 1), en ese orden.
pub fn extract(doc: &Document, which: &[usize]) -> Result<Document, String> {
    let mut d = doc.clone();
    let all = pages(&d);
    let keep: Vec<ObjectId> = which.iter().filter_map(|n| all.get(n.wrapping_sub(1)).copied()).collect();
    let gone: HashSet<ObjectId> = all.iter().copied().filter(|p| !keep.contains(p)).collect();
    set_order(&mut d, &keep)?;
    // Lo que llevaba a páginas que no están (el índice, enlaces, destinos) se quita.
    crate::pdfmeta::forget_pages(&mut d, &gone)?;
    prune_fields(&mut d);
    d.prune_objects();
    Ok(d)
}

// ---- recursos y lo que se dibuja ----------------------------------------------------

/// La Helvetica de Cid (en WinAnsi, como los campos).
pub fn helv() -> Dictionary {
    lopdf::dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" }
}

/// Pone un recurso (`cat`: Font, XObject, ExtGState…) en la página, sin
/// tocar los de las demás.
pub fn add_resource(doc: &mut Document, pid: ObjectId, cat: &str, key: &str, value: Object) -> Result<(), String> {
    let own = inherited(doc, pid, b"Resources");
    let mut res = match own {
        Some(Object::Reference(id)) => doc.get_dictionary(id).cloned().unwrap_or_default(),
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    let mut sub = res.get(cat.as_bytes()).ok().map(|x| deref(doc, x)).and_then(|x| x.as_dict().ok()).cloned().unwrap_or_default();
    sub.set(key, value);
    res.set(cat, Object::Dictionary(sub));
    doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Resources", Object::Dictionary(res));
    Ok(())
}

/// Un XObject de formulario (la apariencia de una anotación).
fn form_xobject(doc: &mut Document, bbox: [f64; 4], res: Dictionary, content: String) -> ObjectId {
    let d = lopdf::dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => bbox.iter().map(|x| real(*x)).collect::<Vec<_>>(),
        "Resources" => res,
    };
    let mut s = Stream::new(d, content.into_bytes());
    let _ = s.compress();
    doc.add_object(Object::Stream(s))
}

fn rg(c: [f32; 3]) -> String {
    format!("{} {} {}", f(c[0] as f64), f(c[1] as f64), f(c[2] as f64))
}

/// Una elipse dentro de [x, y, w, h] (con la y hacia arriba), con curvas.
fn ellipse(x: f64, y: f64, w: f64, h: f64) -> String {
    let (rx, ry) = (w / 2.0, h / 2.0);
    let (cx, cy) = (x + rx, y + ry);
    let k = 0.552_284_75;
    let (ox, oy) = (rx * k, ry * k);
    format!(
        "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c h",
        f(cx + rx), f(cy),
        f(cx + rx), f(cy + oy), f(cx + ox), f(cy + ry), f(cx), f(cy + ry),
        f(cx - ox), f(cy + ry), f(cx - rx), f(cy + oy), f(cx - rx), f(cy),
        f(cx - rx), f(cy - oy), f(cx - ox), f(cy - ry), f(cx), f(cy - ry),
        f(cx + ox), f(cy - ry), f(cx + rx), f(cy - oy), f(cx + rx), f(cy)
    )
}

/// La fecha de ahora como la quiere un PDF (D:AAAAMMDDhhmmss+hh'mm').
pub fn pdf_date() -> String {
    let (y, mo, d, h, mi, s, off) = now_local();
    let sign = if off < 0 { '-' } else { '+' };
    format!("D:{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}{sign}{:02}'{:02}'", off.abs() / 60, off.abs() % 60)
}

/// Ahora, en la hora de aquí: año, mes, día, hora, minuto, segundo y
/// minutos de diferencia con UTC.
pub fn now_local() -> (i64, u32, u32, u32, u32, u32, i64) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    #[cfg(unix)]
    {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&t, &mut tm) };
        (tm.tm_year as i64 + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32, tm.tm_gmtoff as i64 / 60)
    }
    #[cfg(not(unix))]
    {
        let (y, m, d) = crate::agenda::civil_from_days(secs.div_euclid(86400));
        let r = secs.rem_euclid(86400);
        (y, m as u32, d as u32, (r / 3600) as u32, (r % 3600 / 60) as u32, (r % 60) as u32, 0)
    }
}

/// «D:20261213102200+01'00'» → «13/12/2026 10:22».
pub fn show_date(s: &str) -> String {
    let d: String = s.trim_start_matches("D:").chars().take(12).collect();
    if d.len() < 8 || !d.chars().all(|c| c.is_ascii_digit()) {
        return s.to_string();
    }
    let mut out = format!("{}/{}/{}", &d[6..8], &d[4..6], &d[0..4]);
    if d.len() >= 12 {
        out.push_str(&format!(" {}:{}", &d[8..10], &d[10..12]));
    }
    out
}

/// Añade `ops` a lo que se dibuja en la página `page` (desde 1), en el
/// espacio de cómo se ve (la y hacia arriba), con Helvetica como /CidHelv.
fn draw_on_page(doc: &mut Document, page: usize, ops: impl FnOnce(&Frame) -> String, gs: Option<(&str, f64)>) -> Result<(), String> {
    let pid = *pages(doc).get(page.wrapping_sub(1)).ok_or("no existe la página")?;
    let fr = Frame::of(doc, pid);
    let font = doc.add_object(helv());
    add_resource(doc, pid, "Font", "CidHelv", Object::Reference(font))?;
    if let Some((n, alpha)) = gs {
        let g = doc.add_object(lopdf::dictionary! { "Type" => "ExtGState", "ca" => real(alpha), "CA" => real(alpha) });
        add_resource(doc, pid, "ExtGState", n, Object::Reference(g))?;
    }
    let body = format!("q {}\n{}\nQ", fr.cm(), ops(&fr));
    crate::pdfdoc::wrap_contents(doc, pid, body.into_bytes())
}

// ---- las anotaciones ------------------------------------------------------------------

/// Las herramientas de anotar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Highlight,
    Underline,
    Strike,
    Note,
    Text,
    Ink,
    Rect,
    Ellipse,
    Line,
    Arrow,
}

/// Una anotación nueva, en puntos de la página tal como se ve.
#[derive(Clone, Debug)]
pub struct NewAnnot {
    pub page: usize,
    pub tool: Tool,
    /// Las cajas (resaltar, subrayar, tachar: una por línea) o el rectángulo
    /// (texto, formas, nota): [x0, y0, x1, y1].
    pub rects: Vec<[f64; 4]>,
    /// Los trazos (dibujo a mano) o los dos extremos (línea, flecha).
    pub strokes: Vec<Vec<(f64, f64)>>,
    pub color: [f32; 3],
    pub width: f64,
    /// El comentario, o lo escrito (texto).
    pub text: String,
    /// El tamaño de la letra (texto).
    pub size: f64,
    pub author: String,
}

fn bounds(a: &NewAnnot) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for r in &a.rects {
        b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
    }
    for s in &a.strokes {
        for (x, y) in s {
            b = [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)];
        }
    }
    let pad = a.width.max(1.0) * if a.tool == Tool::Arrow { 4.0 } else { 1.0 };
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

/// Lo que se dibuja de una anotación de texto libre (en el espacio de
/// cómo se ve, la y hacia arriba): el texto partido en líneas.
fn free_text_ops(r: [f64; 4], h: f64, text: &str, size: f64, color: [f32; 3]) -> String {
    let pad = 2.0;
    let mut c = format!("BT /CidHelv {} Tf {} rg\n", f(size), rg(color));
    let top = h - r[1];
    for (i, line) in wrap(text, (r[2] - r[0] - 2.0 * pad).max(size), size).iter().enumerate() {
        let y = top - pad - size * 0.85 - i as f64 * size * 1.2;
        c.push_str(&format!("1 0 0 1 {} {} Tm ({}) Tj\n", f(r[0] + pad), f(y), escape(line)));
    }
    c.push_str("ET");
    c
}

/// Lo que mide un texto libre: el ancho de su línea más larga y su alto.
pub fn free_text_size(text: &str, size: f64) -> (f64, f64) {
    let lines: Vec<&str> = text.split('\n').collect();
    let w = lines.iter().map(|l| width(l) / 1000.0 * size).fold(0.0, f64::max);
    (w + 6.0, lines.len() as f64 * size * 1.2 + 4.0)
}

/// Pone una anotación en la página, con su apariencia.
pub fn add_annot(doc: &mut Document, a: &NewAnnot) -> Result<ObjectId, String> {
    let pid = *pages(doc).get(a.page.wrapping_sub(1)).ok_or("no existe la página")?;
    let fr = Frame::of(doc, pid);
    let seen = bounds(a);
    let rect = fr.rect(seen);
    let h = fr.h;
    let up = |y: f64| h - y;
    let col = rg(a.color);
    let mut res = Dictionary::new();
    let mut ops = String::new();
    let (sub, extra): (&str, Vec<(&str, Object)>) = match a.tool {
        Tool::Highlight | Tool::Underline | Tool::Strike => {
            let mut quads = Vec::new();
            for r in &a.rects {
                let (x0, y0, x1, y1) = (r[0], r[1], r[2], r[3]);
                let bh = y1 - y0;
                match a.tool {
                    Tool::Highlight => ops.push_str(&format!("{} {} {} {} re f\n", f(x0), f(up(y1)), f(x1 - x0), f(bh))),
                    Tool::Underline => ops.push_str(&format!("{} {} {} {} re f\n", f(x0), f(up(y1) + bh * 0.06), f(x1 - x0), f((bh * 0.07).max(0.6)))),
                    _ => ops.push_str(&format!("{} {} {} {} re f\n", f(x0), f(up(y1) + bh * 0.42), f(x1 - x0), f((bh * 0.07).max(0.6)))),
                }
                for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                    let p = fr.pdf(x, y);
                    quads.push(real(p.0));
                    quads.push(real(p.1));
                }
            }
            if a.tool == Tool::Highlight {
                res.set("ExtGState", lopdf::dictionary! { "CidMul" => lopdf::dictionary! { "Type" => "ExtGState", "BM" => "Multiply", "ca" => 1 } });
                ops = format!("/CidMul gs {col} rg\n{ops}");
            } else {
                ops = format!("{col} rg\n{ops}");
            }
            let sub = match a.tool {
                Tool::Highlight => "Highlight",
                Tool::Underline => "Underline",
                _ => "StrikeOut",
            };
            (sub, vec![("QuadPoints", Object::Array(quads))])
        }
        Tool::Note => {
            let r = a.rects.first().copied().unwrap_or([0.0, 0.0, 20.0, 20.0]);
            let (x, y, w, bh) = (r[0], up(r[3]), r[2] - r[0], r[3] - r[1]);
            ops.push_str(&format!("{col} rg 0.35 0.3 0.1 RG 0.8 w {} {} {} {} re B\n", f(x + 0.5), f(y + 0.5), f(w - 1.0), f(bh - 1.0)));
            ops.push_str("0.35 0.3 0.1 RG 1 w\n");
            for k in 1..=3 {
                let ly = y + bh - bh * 0.25 * k as f64;
                ops.push_str(&format!("{} {} m {} {} l S\n", f(x + w * 0.2), f(ly), f(x + w * 0.8), f(ly)));
            }
            ("Text", vec![("Name", name("Comment")), ("Open", Object::Boolean(false))])
        }
        Tool::Text => {
            let r = a.rects.first().copied().unwrap_or(seen);
            res.set("Font", lopdf::dictionary! { "CidHelv" => helv() });
            ops.push_str(&free_text_ops(r, h, &a.text, a.size, a.color));
            let da = format!("/CidHelv {} Tf {} rg", f(a.size), col);
            ("FreeText", vec![("DA", Object::string_literal(da)), ("Q", Object::Integer(0)), ("BS", lopdf::dictionary! { "W" => 0 }.into())])
        }
        Tool::Ink => {
            ops.push_str(&format!("{col} RG {} w 1 J 1 j\n", f(a.width)));
            let mut list = Vec::new();
            for s in &a.strokes {
                let mut pts = Vec::new();
                for (i, (x, y)) in s.iter().enumerate() {
                    ops.push_str(&format!("{} {} {} ", f(*x), f(up(*y)), if i == 0 { "m" } else { "l" }));
                    let p = fr.pdf(*x, *y);
                    pts.push(real(p.0));
                    pts.push(real(p.1));
                }
                if s.len() == 1 {
                    ops.push_str(&format!("{} {} l ", f(s[0].0 + 0.1), f(up(s[0].1))));
                }
                ops.push_str("S\n");
                list.push(Object::Array(pts));
            }
            ("Ink", vec![("InkList", Object::Array(list)), ("BS", lopdf::dictionary! { "W" => real(a.width) }.into())])
        }
        Tool::Rect | Tool::Ellipse => {
            let r = a.rects.first().copied().unwrap_or(seen);
            let hw = a.width / 2.0;
            let (x, y, w, bh) = (r[0] + hw, up(r[3]) + hw, (r[2] - r[0] - a.width).max(1.0), (r[3] - r[1] - a.width).max(1.0));
            ops.push_str(&format!("{col} RG {} w\n", f(a.width)));
            if a.tool == Tool::Rect {
                ops.push_str(&format!("{} {} {} {} re S\n", f(x), f(y), f(w), f(bh)));
            } else {
                ops.push_str(&format!("{} S\n", ellipse(x, y, w, bh)));
            }
            (if a.tool == Tool::Rect { "Square" } else { "Circle" }, vec![("BS", lopdf::dictionary! { "W" => real(a.width) }.into())])
        }
        Tool::Line | Tool::Arrow => {
            let s = a.strokes.first().cloned().unwrap_or_default();
            let (p0, p1) = (s.first().copied().unwrap_or((0.0, 0.0)), s.last().copied().unwrap_or((10.0, 10.0)));
            ops.push_str(&format!("{col} RG {} w 1 J 1 j {} {} m {} {} l S\n", f(a.width), f(p0.0), f(up(p0.1)), f(p1.0), f(up(p1.1))));
            if a.tool == Tool::Arrow {
                let (dx, dy) = (p1.0 - p0.0, up(p1.1) - up(p0.1));
                let len = (dx * dx + dy * dy).sqrt().max(0.01);
                let (ux, uy) = (dx / len, dy / len);
                let k = (a.width * 4.0).max(8.0);
                let wing = |s: f64| (p1.0 - ux * k + uy * k * 0.5 * s, up(p1.1) - uy * k - ux * k * 0.5 * s);
                let (a1, a2) = (wing(1.0), wing(-1.0));
                ops.push_str(&format!("{} {} m {} {} l {} {} l S\n", f(a1.0), f(a1.1), f(p1.0), f(up(p1.1)), f(a2.0), f(a2.1)));
            }
            let (q0, q1) = (fr.pdf(p0.0, p0.1), fr.pdf(p1.0, p1.1));
            let le = if a.tool == Tool::Arrow { vec![name("None"), name("OpenArrow")] } else { vec![name("None"), name("None")] };
            ("Line", vec![("L", Object::Array(vec![real(q0.0), real(q0.1), real(q1.0), real(q1.1)])), ("LE", Object::Array(le)), ("BS", lopdf::dictionary! { "W" => real(a.width) }.into())])
        }
    };
    let content = format!("q {}\n{}Q", fr.cm(), ops);
    let ap = form_xobject(doc, rect, res, content);
    let now = pdf_date();
    let mut d = lopdf::dictionary! {
        "Type" => "Annot",
        "Subtype" => sub,
        "Rect" => rect.iter().map(|x| real(*x)).collect::<Vec<_>>(),
        "C" => a.color.iter().map(|c| real(*c as f64)).collect::<Vec<_>>(),
        "F" => 4,
        "P" => pid,
        "M" => Object::string_literal(now.clone()),
        "CreationDate" => Object::string_literal(now),
        "NM" => Object::string_literal(format!("cid-{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))),
        "AP" => lopdf::dictionary! { "N" => ap },
    };
    if !a.text.is_empty() {
        d.set("Contents", lopdf::text_string(&a.text));
    }
    if !a.author.is_empty() {
        d.set("T", lopdf::text_string(&a.author));
    }
    for (k, v) in extra {
        d.set(k, v);
    }
    let id = doc.add_object(d);
    push_annot(doc, pid, id)?;
    Ok(id)
}

/// Añade la anotación a la lista de la página.
pub(crate) fn push_annot(doc: &mut Document, pid: ObjectId, id: ObjectId) -> Result<(), String> {
    let cur = doc.get_dictionary(pid).map_err(|e| e.to_string())?.get(b"Annots").ok().cloned();
    match cur {
        Some(Object::Reference(aid)) => {
            if let Ok(Object::Array(a)) = doc.get_object_mut(aid) {
                a.push(Object::Reference(id));
                return Ok(());
            }
            doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(vec![Object::Reference(id)]));
        }
        Some(Object::Array(mut a)) => {
            a.push(Object::Reference(id));
            doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(a));
        }
        _ => doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(vec![Object::Reference(id)])),
    }
    Ok(())
}

/// Las anotaciones de una página (sus referencias).
pub(crate) fn annot_refs(doc: &Document, pid: ObjectId) -> Vec<ObjectId> {
    doc.get_dictionary(pid).ok().and_then(|d| d.get(b"Annots").ok()).map(|a| deref(doc, a)).and_then(|a| a.as_array().ok()).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default()
}

pub(crate) fn set_annot_refs(doc: &mut Document, pid: ObjectId, list: Vec<ObjectId>) -> Result<(), String> {
    let arr = Object::Array(list.into_iter().map(Object::Reference).collect());
    match doc.get_dictionary(pid).map_err(|e| e.to_string())?.get(b"Annots").ok().cloned() {
        Some(Object::Reference(aid)) => {
            doc.objects.insert(aid, arr);
        }
        _ => doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", arr),
    }
    Ok(())
}

/// Responde a una anotación: otra nota (sin dibujo, como en Acrobat) que
/// dice a cuál contesta (/IRT).
pub fn add_reply(doc: &mut Document, page: usize, to: ObjectId, text_: &str, author: &str) -> Result<ObjectId, String> {
    let pid = *pages(doc).get(page.wrapping_sub(1)).ok_or("no existe la página")?;
    let parent = doc.get_dictionary(to).map_err(|e| e.to_string())?;
    let rect = parent.get(b"Rect").ok().cloned().unwrap_or_else(|| Object::Array(vec![0.into(), 0.into(), 20.into(), 20.into()]));
    let mut d = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Text",
        "Rect" => rect,
        "IRT" => to,
        "RT" => "R",
        "Contents" => lopdf::text_string(text_),
        "M" => Object::string_literal(pdf_date()),
        "CreationDate" => Object::string_literal(pdf_date()),
        "P" => pid,
        "Name" => "Comment",
        "F" => 4,
    };
    if !author.is_empty() {
        d.set("T", lopdf::text_string(author));
    }
    let id = doc.add_object(d);
    push_annot(doc, pid, id)?;
    Ok(id)
}

/// Quita una anotación (y su ventanita, si la tiene).
pub fn delete_annot(doc: &mut Document, page: usize, id: ObjectId) -> Result<(), String> {
    let pid = *pages(doc).get(page.wrapping_sub(1)).ok_or("no existe la página")?;
    // Con ella se van sus respuestas (y las respuestas a esas) y sus ventanitas.
    let all = annot_refs(doc, pid);
    let irt = |a: &ObjectId| doc.get_dictionary(*a).ok().and_then(|d| d.get(b"IRT").ok()).and_then(|r| r.as_reference().ok());
    let mut gone: HashSet<ObjectId> = [id].into();
    loop {
        let more: Vec<ObjectId> = all.iter().filter(|a| !gone.contains(a) && irt(a).is_some_and(|p| gone.contains(&p))).copied().collect();
        if more.is_empty() {
            break;
        }
        gone.extend(more);
    }
    let popups: Vec<ObjectId> = gone.iter().filter_map(|a| doc.get_dictionary(*a).ok().and_then(|d| d.get(b"Popup").ok()).and_then(|p| p.as_reference().ok())).collect();
    gone.extend(popups);
    let list: Vec<ObjectId> = all.into_iter().filter(|a| !gone.contains(a)).collect();
    set_annot_refs(doc, pid, list)?;
    for g in gone {
        doc.objects.remove(&g);
    }
    Ok(())
}

/// Cambia el comentario de una anotación (en una de texto, lo escrito).
pub fn set_annot_text(doc: &mut Document, page: usize, id: ObjectId, new: &str) -> Result<(), String> {
    let pid = *pages(doc).get(page.wrapping_sub(1)).ok_or("no existe la página")?;
    let fr = Frame::of(doc, pid);
    let d = doc.get_dictionary(id).map_err(|e| e.to_string())?.clone();
    let mut d2 = d.clone();
    d2.set("Contents", lopdf::text_string(new));
    d2.set("M", Object::string_literal(pdf_date()));
    if d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"FreeText") {
        let r = crate::pdfdoc::rect(doc, &d).ok_or("sin sitio")?;
        let da = d.get(b"DA").ok().and_then(|o| text(doc, o)).unwrap_or_default();
        let (size, color) = parse_da(&da);
        let mut seen = fr.seen(r);
        let (w, hh) = free_text_size(new, size);
        seen[2] = seen[2].max(seen[0] + w);
        seen[3] = seen[3].max(seen[1] + hh);
        let rect = fr.rect(seen);
        let mut res = Dictionary::new();
        res.set("Font", lopdf::dictionary! { "CidHelv" => helv() });
        let content = format!("q {}\n{}\nQ", fr.cm(), free_text_ops(seen, fr.h, new, size, color));
        let ap = form_xobject(doc, rect, res, content);
        d2.set("Rect", rect.iter().map(|x| real(*x)).collect::<Vec<_>>());
        d2.set("AP", lopdf::dictionary! { "N" => ap });
    }
    doc.objects.insert(id, Object::Dictionary(d2));
    Ok(())
}

/// El tamaño y el color de la letra de un /DA («/Helv 12 Tf 1 0 0 rg»).
fn parse_da(da: &str) -> (f64, [f32; 3]) {
    let t: Vec<&str> = da.split_whitespace().collect();
    let mut size = 12.0;
    let mut color = [0.0, 0.0, 0.0];
    for (i, w) in t.iter().enumerate() {
        match *w {
            "Tf" if i >= 1 => size = t[i - 1].parse().ok().filter(|s: &f64| *s > 0.0).unwrap_or(12.0),
            "rg" if i >= 3 => {
                let n: Vec<f32> = t[i - 3..i].iter().filter_map(|x| x.parse().ok()).collect();
                if n.len() == 3 {
                    color = [n[0], n[1], n[2]];
                }
            }
            "g" if i >= 1 => {
                if let Ok(g) = t[i - 1].parse::<f32>() {
                    color = [g, g, g];
                }
            }
            _ => {}
        }
    }
    (size, color)
}

/// Una anotación que ya está en el PDF (las de comentar, no enlaces ni campos).
#[derive(Clone, Debug)]
pub struct Annot {
    pub page: usize,
    pub id: ObjectId,
    /// Su tipo en el PDF (Highlight, Text, FreeText, Ink…).
    pub kind: String,
    /// En puntos de PDF (sin girar).
    pub rect: [f64; 4],
    pub text: String,
    pub author: String,
    pub date: String,
    pub color: Option<[f32; 3]>,
    /// Es una respuesta a otra (/IRT).
    pub reply_to: Option<ObjectId>,
}

const MARKUP: &[&str] = &["Text", "FreeText", "Highlight", "Underline", "StrikeOut", "Squiggly", "Ink", "Square", "Circle", "Line", "Polygon", "PolyLine", "Stamp", "Caret", "FileAttachment", "Sound", "Redact"];

/// Las anotaciones de comentar del PDF, página a página.
pub fn read_annots(doc: &Document) -> Vec<Annot> {
    let mut out = Vec::new();
    for (i, pid) in pages(doc).into_iter().enumerate() {
        for id in annot_refs(doc, pid) {
            let Ok(d) = doc.get_dictionary(id) else { continue };
            let Ok(sub) = d.get(b"Subtype").and_then(Object::as_name) else { continue };
            let kind = name_str(sub);
            if !MARKUP.contains(&kind.as_str()) {
                continue;
            }
            let Some(rect) = crate::pdfdoc::rect(doc, d) else { continue };
            let get = |k: &[u8]| d.get(k).ok().and_then(|o| text(doc, o)).unwrap_or_default();
            let color = d.get(b"C").ok().map(|c| deref(doc, c)).and_then(|c| c.as_array().ok()).and_then(|a| {
                let v: Vec<f32> = a.iter().filter_map(|o| num(doc, o)).map(|x| x as f32).collect();
                match v.len() {
                    3 => Some([v[0], v[1], v[2]]),
                    1 => Some([v[0]; 3]),
                    _ => None,
                }
            });
            // Las respuestas (no las agrupadas, que son parte de la otra).
            let group = d.get(b"RT").and_then(Object::as_name).ok() == Some(b"Group");
            let reply_to = d.get(b"IRT").ok().and_then(|r| r.as_reference().ok()).filter(|_| !group);
            out.push(Annot { page: i + 1, id, kind, rect, text: get(b"Contents"), author: get(b"T"), date: show_date(&get(b"M")), color, reply_to });
        }
    }
    out
}

// ---- marcas de agua, encabezados, números de página y Bates --------------------------

#[derive(Clone, Debug)]
pub struct Marks {
    /// La marca de agua (vacía: ninguna), su tamaño, color y opacidad.
    pub watermark: String,
    pub wm_size: f64,
    pub wm_color: [f32; 3],
    pub wm_opacity: f64,
    /// En diagonal (si no, recta).
    pub wm_diagonal: bool,
    /// Encabezado y pie: izquierda, centro y derecha. Entienden {n}, {total},
    /// {bates} y {fecha}.
    pub header: [String; 3],
    pub footer: [String; 3],
    pub size: f64,
    /// De qué página a cuál (desde 1).
    pub first: usize,
    pub last: usize,
    /// El número de la primera página marcada ({n} y {bates}).
    pub start: usize,
    /// Lo que va delante del número Bates.
    pub bates: String,
}

impl Default for Marks {
    fn default() -> Self {
        Marks {
            watermark: String::new(),
            wm_size: 60.0,
            wm_color: [0.6, 0.6, 0.6],
            wm_opacity: 0.3,
            wm_diagonal: true,
            header: Default::default(),
            footer: Default::default(),
            size: 10.0,
            first: 1,
            last: usize::MAX,
            start: 1,
            bates: String::new(),
        }
    }
}

/// Las marcas de una página: {n}, {total}, {bates} y {fecha}.
pub fn expand(tpl: &str, n: usize, total: usize, bates: &str) -> String {
    let (y, mo, d, ..) = now_local();
    tpl.replace("{n}", &n.to_string())
        .replace("{total}", &total.to_string())
        .replace("{bates}", &format!("{bates}{n:06}"))
        .replace("{fecha}", &format!("{d:02}/{mo:02}/{y}"))
}

pub fn add_marks(doc: &mut Document, m: &Marks) -> Result<(), String> {
    let total = pages(doc).len();
    let last = m.last.min(total);
    for page in m.first.max(1)..=last {
        let n = m.start + page - m.first.max(1);
        let has_wm = !m.watermark.trim().is_empty();
        draw_on_page(
            doc,
            page,
            |fr| {
                let mut c = String::new();
                if has_wm {
                    let tw = width(&m.watermark) / 1000.0 * m.wm_size;
                    let ang = if m.wm_diagonal { fr.h.atan2(fr.w) } else { 0.0 };
                    let (s, co) = ang.sin_cos();
                    let (cx, cy) = (fr.w / 2.0, fr.h / 2.0);
                    // El centro del texto en el centro de la página.
                    let (ox, oy) = (-tw / 2.0, -m.wm_size * 0.35);
                    let (x, y) = (cx + ox * co - oy * s, cy + ox * s + oy * co);
                    c.push_str(&format!(
                        "q /CidAlpha gs BT /CidHelv {} Tf {} rg {} {} {} {} {} {} Tm ({}) Tj ET Q\n",
                        f(m.wm_size), rg(m.wm_color), f(co), f(s), f(-s), f(co), f(x), f(y), escape(&m.watermark)
                    ));
                }
                let margin = 28.0;
                for (row, y) in [(&m.header, fr.h - margin - m.size * 0.8), (&m.footer, margin)] {
                    for (k, tpl) in row.iter().enumerate() {
                        if tpl.trim().is_empty() {
                            continue;
                        }
                        let s = expand(tpl, n, total, &m.bates);
                        let tw = width(&s) / 1000.0 * m.size;
                        let x = match k {
                            0 => 36.0,
                            1 => (fr.w - tw) / 2.0,
                            _ => fr.w - 36.0 - tw,
                        };
                        c.push_str(&format!("BT /CidHelv {} Tf 0 g 1 0 0 1 {} {} Tm ({}) Tj ET\n", f(m.size), f(x), f(y), escape(&s)));
                    }
                }
                c
            },
            has_wm.then_some(("CidAlpha", m.wm_opacity)),
        )?;
    }
    Ok(())
}

/// Un texto puesto en la página (en el espacio de cómo se ve, y hacia abajo):
/// `at` es la esquina de arriba a la izquierda de la caja de la primera línea.
pub fn add_text(doc: &mut Document, page: usize, at: (f64, f64), text: &str, size: f64, color: [f32; 3]) -> Result<(), String> {
    draw_on_page(
        doc,
        page,
        |fr| {
            let mut c = format!("BT /CidHelv {} Tf {} rg\n", f(size), rg(color));
            for (i, line) in text.split('\n').enumerate() {
                let y = fr.h - at.1 - size * 0.8 - i as f64 * size * 1.2;
                c.push_str(&format!("1 0 0 1 {} {} Tm ({}) Tj\n", f(at.0), f(y), escape(line)));
            }
            c.push_str("ET");
            c
        },
        None,
    )
}

/// La capa de texto invisible (la del OCR): cada palabra en su caja (como
/// se ve, y hacia abajo), para buscar, elegir y copiar.
pub fn add_text_layer(doc: &mut Document, page: usize, words: &[([f64; 4], String)]) -> Result<(), String> {
    if words.is_empty() {
        return Ok(());
    }
    draw_on_page(
        doc,
        page,
        |fr| {
            let mut c = String::from("BT 3 Tr\n");
            for (r, w) in words {
                let size = (r[3] - r[1]).max(1.0);
                let tw = width(w) / 1000.0 * size;
                let tz = if tw > 0.0 { ((r[2] - r[0]) / tw * 100.0).clamp(10.0, 1000.0) } else { 100.0 };
                let base = fr.h - r[3] + size * 0.2;
                c.push_str(&format!("/CidHelv {} Tf {} Tz 1 0 0 1 {} {} Tm ({}) Tj\n", f(size), f(tz), f(r[0]), f(base), escape(w)));
            }
            c.push_str("ET");
            c
        },
        None,
    )
}

// ---- la seguridad ------------------------------------------------------------------

/// Lo que se puede hacer con el PDF protegido.
#[derive(Clone, Debug, PartialEq)]
pub struct Protect {
    /// Para abrirlo (vacía: se abre sin contraseña, pero con los permisos).
    pub user: String,
    /// Para cambiar los permisos (vacía: una al azar).
    pub owner: String,
    pub print: bool,
    pub copy: bool,
    pub edit: bool,
    pub annotate: bool,
}

/// Cifra el documento (AES de 256 bits) con esas contraseñas y permisos.
pub fn protect(doc: &mut Document, p: &Protect) -> Result<(), String> {
    use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|e| e.to_string())?;
    let owner = if p.owner.is_empty() {
        let mut r = [0u8; 16];
        getrandom::fill(&mut r).map_err(|e| e.to_string())?;
        r.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        p.owner.clone()
    };
    let mut perm = Permissions::COPYABLE_FOR_ACCESSIBILITY;
    if p.print {
        perm |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
    }
    if p.copy {
        perm |= Permissions::COPYABLE;
    }
    if p.edit {
        perm |= Permissions::MODIFIABLE | Permissions::ASSEMBLABLE;
    }
    if p.annotate {
        perm |= Permissions::ANNOTABLE | Permissions::FILLABLE;
    }
    // Un /ID, que el cifrado lo necesita.
    if !doc.trailer.has(b"ID") {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        let s = Object::String(id.to_vec(), StringFormat::Hexadecimal);
        doc.trailer.set("ID", Object::Array(vec![s.clone(), s]));
    }
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &key,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: &owner,
        user_password: &p.user,
        permissions: perm,
    })
    .map_err(|e| e.to_string())?;
    doc.encrypt(&state).map_err(|e| e.to_string())
}

// ---- los datos de los formularios: FDF y XFDF -------------------------------------------

/// Un valor de un campo para exportarlo: nombre completo, valor y si es un
/// nombre de PDF (casillas y opciones) en vez de un texto.
pub type FieldValue = (String, String, bool);

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Los datos como XFDF (lo de Acrobat en XML), con los nombres anidados.
pub fn to_xfdf(values: &[FieldValue], file: &str) -> String {
    #[derive(Default)]
    struct Node {
        value: Option<String>,
        kids: Vec<(String, Node)>,
    }
    let mut root = Node::default();
    for (n, v, _) in values {
        let mut cur = &mut root;
        for part in n.split('.') {
            let i = match cur.kids.iter().position(|(k, _)| k == part) {
                Some(i) => i,
                None => {
                    cur.kids.push((part.to_string(), Node::default()));
                    cur.kids.len() - 1
                }
            };
            cur = &mut cur.kids[i].1;
        }
        cur.value = Some(v.clone());
    }
    fn emit(out: &mut String, kids: &[(String, Node)], depth: usize) {
        for (k, n) in kids {
            let pad = "  ".repeat(depth + 2);
            out.push_str(&format!("{pad}<field name=\"{}\">\n", xml_esc(k)));
            if let Some(v) = &n.value {
                out.push_str(&format!("{pad}  <value>{}</value>\n", xml_esc(v)));
            }
            emit(out, &n.kids, depth + 1);
            out.push_str(&format!("{pad}</field>\n"));
        }
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n  <fields>\n");
    emit(&mut out, &root.kids, 0);
    out.push_str(&format!("  </fields>\n  <f href=\"{}\"/>\n</xfdf>\n", xml_esc(file)));
    out
}

fn pdf_string(s: &str) -> String {
    // En UTF-16 con su marca si hace falta; si no, tal cual.
    if s.chars().all(|c| (c as u32) < 128) {
        let mut out = String::from("(");
        for c in s.chars() {
            if matches!(c, '(' | ')' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push(')');
        out
    } else {
        let mut out = String::from("<FEFF");
        for u in s.encode_utf16() {
            out.push_str(&format!("{u:04X}"));
        }
        out.push('>');
        out
    }
}

fn pdf_name(s: &str) -> String {
    let mut out = String::from("/");
    for b in crate::pdfdoc::name_bytes(s) {
        if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("#{b:02X}"));
        }
    }
    out
}

/// Los datos como FDF (el de siempre de Acrobat).
pub fn to_fdf(values: &[FieldValue], file: &str) -> Vec<u8> {
    let mut fields = String::new();
    for (n, v, is_name) in values {
        let val = if *is_name { pdf_name(if v.is_empty() { "Off" } else { v }) } else { pdf_string(v) };
        fields.push_str(&format!("<< /T {} /V {} >>\n", pdf_string(n), val));
    }
    format!("%FDF-1.2\n%\u{e2}\u{e3}\u{cf}\u{d3}\n1 0 obj\n<< /FDF << /F {} /Fields [\n{fields}] >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n", pdf_string(file)).into_bytes()
}

/// Lee un XFDF o un FDF: (nombre completo, valor).
pub fn read_form_data(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).to_string();
    if head.contains("<xfdf") || head.trim_start().starts_with("<?xml") {
        let s = String::from_utf8_lossy(bytes);
        let xml = roxmltree::Document::parse(&s).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        fn walk(n: roxmltree::Node, prefix: &str, out: &mut Vec<(String, String)>) {
            for c in n.children().filter(|c| c.is_element()) {
                if c.tag_name().name() == "field" {
                    let name = c.attribute("name").unwrap_or_default();
                    let full = if prefix.is_empty() { name.to_string() } else { format!("{prefix}.{name}") };
                    if let Some(v) = c.children().find(|v| v.is_element() && matches!(v.tag_name().name(), "value" | "value-richtext")) {
                        out.push((full.clone(), v.text().unwrap_or_default().to_string()));
                    }
                    walk(c, &full, out);
                } else {
                    walk(c, prefix, out);
                }
            }
        }
        walk(xml.root(), "", &mut out);
        return Ok(out);
    }
    if !head.starts_with("%FDF") {
        return Err("no es un FDF ni un XFDF".into());
    }
    let mut p = Lexer { s: bytes, i: 0 };
    let mut out = Vec::new();
    // Busca la lista /Fields y la recorre.
    while p.i < bytes.len() {
        if bytes[p.i..].starts_with(b"/Fields") {
            p.i += 7;
            if let Some(Tok::Array(list)) = p.value() {
                fdf_fields(&list, "", &mut out);
            }
            break;
        }
        p.i += 1;
    }
    Ok(out)
}

fn fdf_fields(list: &[Tok], prefix: &str, out: &mut Vec<(String, String)>) {
    for t in list {
        let Tok::Dict(d) = t else { continue };
        let name = d.iter().find(|(k, _)| k == "T").and_then(|(_, v)| if let Tok::Str(s) = v { Some(s.clone()) } else { None }).unwrap_or_default();
        let full = if prefix.is_empty() { name.clone() } else if name.is_empty() { prefix.to_string() } else { format!("{prefix}.{name}") };
        if let Some((_, v)) = d.iter().find(|(k, _)| k == "V") {
            let val = match v {
                Tok::Str(s) | Tok::Name(s) => s.clone(),
                Tok::Num(n) => n.clone(),
                Tok::Array(a) => a.iter().filter_map(|x| if let Tok::Str(s) = x { Some(s.clone()) } else { None }).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            out.push((full.clone(), val));
        }
        if let Some((_, Tok::Array(kids))) = d.iter().find(|(k, _)| k == "Kids") {
            fdf_fields(kids, &full, out);
        }
    }
}

/// Lo justo de la sintaxis de PDF para leer un FDF.
#[derive(Debug)]
enum Tok {
    Str(String),
    Name(String),
    Num(String),
    Array(Vec<Tok>),
    Dict(Vec<(String, Tok)>),
    Other,
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl Lexer<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() {
            match self.s[self.i] {
                b' ' | b'\n' | b'\r' | b'\t' | 0 | 12 => self.i += 1,
                b'%' => {
                    while self.i < self.s.len() && self.s[self.i] != b'\n' {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn value(&mut self) -> Option<Tok> {
        self.skip();
        let c = *self.s.get(self.i)?;
        match c {
            b'(' => {
                self.i += 1;
                let mut depth = 1;
                let mut raw = Vec::new();
                while self.i < self.s.len() {
                    let b = self.s[self.i];
                    self.i += 1;
                    match b {
                        b'\\' => {
                            let e = *self.s.get(self.i)?;
                            self.i += 1;
                            match e {
                                b'n' => raw.push(b'\n'),
                                b'r' => raw.push(b'\r'),
                                b't' => raw.push(b'\t'),
                                b'0'..=b'7' => {
                                    let mut v = (e - b'0') as u32;
                                    for _ in 0..2 {
                                        match self.s.get(self.i) {
                                            Some(d @ b'0'..=b'7') => {
                                                v = v * 8 + (d - b'0') as u32;
                                                self.i += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    raw.push(v as u8);
                                }
                                b'\n' => {}
                                e => raw.push(e),
                            }
                        }
                        b'(' => {
                            depth += 1;
                            raw.push(b);
                        }
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            raw.push(b);
                        }
                        _ => raw.push(b),
                    }
                }
                Some(Tok::Str(decode_pdf_text(&raw)))
            }
            b'<' if self.s.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                let mut d = Vec::new();
                loop {
                    self.skip();
                    if self.s[self.i..].starts_with(b">>") {
                        self.i += 2;
                        break;
                    }
                    let Some(Tok::Name(k)) = self.value() else { return Some(Tok::Dict(d)) };
                    let v = self.value()?;
                    d.push((k, v));
                }
                Some(Tok::Dict(d))
            }
            b'<' => {
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'>' {
                    self.i += 1;
                }
                let hex: Vec<u8> = self.s[start..self.i].iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
                self.i += 1;
                let raw: Vec<u8> = hex.chunks(2).map(|c| u8::from_str_radix(&String::from_utf8_lossy(c), 16).unwrap_or(0)).collect();
                Some(Tok::Str(decode_pdf_text(&raw)))
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.skip();
                    if self.s.get(self.i) == Some(&b']') || self.i >= self.s.len() {
                        self.i += 1;
                        break;
                    }
                    a.push(self.value()?);
                }
                Some(Tok::Array(a))
            }
            b'/' => {
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len() && !b" \t\r\n/[]()<>{}%".contains(&self.s[self.i]) {
                    self.i += 1;
                }
                let raw = &self.s[start..self.i];
                let mut out = Vec::new();
                let mut k = 0;
                while k < raw.len() {
                    if raw[k] == b'#' && k + 3 <= raw.len() {
                        if let Ok(b) = u8::from_str_radix(&String::from_utf8_lossy(&raw[k + 1..k + 3]), 16) {
                            out.push(b);
                            k += 3;
                            continue;
                        }
                    }
                    out.push(raw[k]);
                    k += 1;
                }
                Some(Tok::Name(name_str(&out)))
            }
            _ => {
                let start = self.i;
                while self.i < self.s.len() && !b" \t\r\n/[]()<>{}%".contains(&self.s[self.i]) {
                    self.i += 1;
                }
                if self.i == start {
                    self.i += 1;
                    return Some(Tok::Other);
                }
                let w = String::from_utf8_lossy(&self.s[start..self.i]).to_string();
                // «1 0 R»: una referencia (en un FDF no se siguen).
                if w.parse::<f64>().is_ok() {
                    let save = self.i;
                    self.skip();
                    let s2 = self.i;
                    while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                        self.i += 1;
                    }
                    if self.i > s2 {
                        self.skip();
                        if self.s.get(self.i) == Some(&b'R') {
                            self.i += 1;
                            return Some(Tok::Other);
                        }
                    }
                    self.i = save;
                    return Some(Tok::Num(w));
                }
                Some(Tok::Other)
            }
        }
    }
}

fn decode_pdf_text(raw: &[u8]) -> String {
    if raw.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = raw[2..].chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
        return String::from_utf16_lossy(&u);
    }
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&raw[3..]).to_string();
    }
    // PDFDocEncoding: casi Latin-1.
    raw.iter().map(|b| *b as char).collect()
}

// ---- comprobar la accesibilidad ----------------------------------------------------------

/// Una cosa mirada: si está bien, qué es y lo que se ha visto.
#[derive(Clone, Debug)]
pub struct Check {
    pub ok: bool,
    pub what: String,
    pub detail: String,
}

/// Lo que se puede comprobar sin una persona (como la comprobación rápida de Acrobat).
pub fn accessibility(path: &Path) -> Result<Vec<Check>, String> {
    let doc = load(path, None)?;
    let tr = |s: &str| crate::i18n::tr(s).into_owned();
    let cat = doc.catalog().map_err(|e| e.to_string())?.clone();
    let mut out = Vec::new();
    let mut push = |ok: bool, what: &str, detail: String| out.push(Check { ok, what: tr(what), detail });
    // Etiquetado.
    let marked = crate::pdfdoc::dict(&doc, &cat, b"MarkInfo").and_then(|m| m.get(b"Marked").ok()).and_then(|o| o.as_bool().ok()).unwrap_or(false);
    let tree = crate::pdfdoc::dict(&doc, &cat, b"StructTreeRoot");
    push(marked && tree.is_some(), "Etiquetado (estructura para lectores de pantalla)", if marked && tree.is_some() { tr("Tiene etiquetas") } else { tr("No tiene etiquetas: un lector de pantalla no sabrá qué es título, párrafo o tabla") });
    // Idioma.
    let lang = cat.get(b"Lang").ok().and_then(|o| text(&doc, o)).filter(|l| !l.trim().is_empty());
    push(lang.is_some(), "Idioma del documento", lang.clone().unwrap_or_else(|| tr("No dice en qué idioma está")));
    // Título.
    let info_title = doc.trailer.get(b"Info").ok().map(|i| deref(&doc, i)).and_then(|i| i.as_dict().ok()).and_then(|i| i.get(b"Title").ok()).and_then(|t| text(&doc, t)).filter(|t| !t.trim().is_empty());
    let shows = crate::pdfdoc::dict(&doc, &cat, b"ViewerPreferences").and_then(|v| v.get(b"DisplayDocTitle").ok()).and_then(|o| o.as_bool().ok()).unwrap_or(false);
    push(info_title.is_some() && shows, "Título", match &info_title {
        Some(t) if shows => t.clone(),
        Some(t) => format!("{t} ({})", tr("no se enseña en vez del nombre del fichero")),
        None => tr("No tiene título"),
    });
    // Texto (o escaneado).
    let n = pages(&doc).len();
    let mut empty = Vec::new();
    for p in 1..=n.min(400) {
        if crate::pdf::page_words(path, p).is_none_or(|(_, _, w)| w.is_empty()) {
            empty.push(p);
        }
    }
    let list = |v: &[usize]| v.iter().take(12).map(|p| p.to_string()).collect::<Vec<_>>().join(", ") + if v.len() > 12 { "…" } else { "" };
    push(empty.is_empty(), "Texto que se puede leer", if empty.is_empty() { tr("Todas las páginas tienen texto") } else { format!("{} {} ({})", tr("Páginas sin texto (escaneadas):"), list(&empty), tr("usa Reconocer texto")) });
    // Imágenes con texto alternativo (en la estructura).
    let (mut figs, mut alt) = (0, 0);
    if let Some(t) = tree {
        let mut stack: Vec<Object> = t.get(b"K").ok().cloned().into_iter().collect();
        let mut seen = 0;
        while let Some(o) = stack.pop() {
            seen += 1;
            if seen > 20000 {
                break;
            }
            match deref(&doc, &o) {
                Object::Array(a) => stack.extend(a.iter().cloned()),
                Object::Dictionary(d) => {
                    if d.get(b"S").and_then(Object::as_name).ok() == Some(b"Figure") {
                        figs += 1;
                        if d.has(b"Alt") {
                            alt += 1;
                        }
                    }
                    if let Ok(k) = d.get(b"K") {
                        stack.push(k.clone());
                    }
                }
                _ => {}
            }
        }
    }
    push(figs == alt, "Imágenes con texto alternativo", if figs == 0 { tr("No hay imágenes etiquetadas") } else { format!("{alt} / {figs}") });
    // Marcadores en los largos.
    let has_outline = crate::pdfdoc::dict(&doc, &cat, b"Outlines").is_some_and(|o| o.has(b"First"));
    push(n <= 20 || has_outline, "Marcadores (índice)", if has_outline { tr("Tiene índice") } else if n <= 20 { tr("Es corto: no hace falta") } else { tr("Es largo y no tiene índice") });
    // Campos con descripción.
    let s = crate::pdfdoc::read(path).unwrap_or_default();
    let without: usize = s.fields.iter().filter(|f| f.tip.as_ref().is_none_or(|t| t.trim().is_empty())).count();
    push(without == 0, "Campos con descripción", if s.fields.is_empty() { tr("No hay campos") } else { format!("{} / {}", s.fields.len() - without, s.fields.len()) });
    // Orden de tabulación.
    let untabbed = pages(&doc).iter().filter(|p| !annot_refs(&doc, **p).is_empty() && doc.get_dictionary(**p).ok().and_then(|d| d.get(b"Tabs").ok()).and_then(|t| t.as_name().ok()) != Some(b"S")).count();
    push(untabbed == 0, "Orden de tabulación", if untabbed == 0 { tr("Sigue la estructura") } else { format!("{untabbed} {}", tr("páginas con anotaciones sin orden de tabulación")) });
    // Fuentes incrustadas.
    let mut fonts = 0;
    let mut loose = HashSet::new();
    for (_, o) in doc.objects.iter() {
        let Ok(d) = o.as_dict() else { continue };
        if d.get(b"Type").and_then(Object::as_name).ok() != Some(b"Font") || d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Type0") {
            continue;
        }
        fonts += 1;
        let desc = d.get(b"FontDescriptor").ok().map(|x| deref(&doc, x)).and_then(|x| x.as_dict().ok());
        let embedded = desc.is_some_and(|fd| fd.has(b"FontFile") || fd.has(b"FontFile2") || fd.has(b"FontFile3"));
        if !embedded && d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Type3") {
            if let Ok(b) = d.get(b"BaseFont").and_then(Object::as_name) {
                loose.insert(name_str(b));
            }
        }
    }
    let mut loose: Vec<String> = loose.into_iter().collect();
    loose.sort();
    push(loose.is_empty(), "Fuentes incrustadas", if loose.is_empty() { format!("{fonts}") } else { format!("{} {}", tr("Sin incrustar:"), loose.join(", ")) });
    Ok(out)
}

/// Lo que hay en el formulario de un PDF: los nombres y valores de sus campos.
pub fn field_values(fields: &[crate::pdfdoc::Field]) -> Vec<FieldValue> {
    use crate::pdfdoc::Kind;
    let mut seen = HashMap::new();
    let mut out = Vec::new();
    for f in fields {
        if f.name.is_empty() || matches!(f.kind, Kind::Sig) || seen.insert(f.name.clone(), ()).is_some() {
            continue;
        }
        let is_name = matches!(f.kind, Kind::Check | Kind::Radio);
        out.push((f.name.clone(), if is_name && f.value.is_empty() { "Off".into() } else { f.value.clone() }, is_name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Document {
        Document::load_mem(&crate::pdfdoc::tests::sample()).unwrap()
    }

    #[test]
    fn marcos_como_hayro() {
        // Lo que se calcula aquí, igual que lo que da hayro, con la página girada o no.
        let dir = std::env::temp_dir().join(format!("cid-pdfops-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for r in [0, 90, 180, 270] {
            let mut d = sample();
            rotate(&mut d, &[1], r).unwrap();
            let p = dir.join(format!("r{r}.pdf"));
            write(&mut d, &p).unwrap();
            let hayro = crate::pdf::page_transforms(&p).unwrap();
            let d = load(&p, None).unwrap();
            let fr = Frame::of(&d, pages(&d)[0]);
            assert!((fr.w - hayro[0].0 as f64).abs() < 0.01 && (fr.h - hayro[0].1 as f64).abs() < 0.01, "{r}");
            for (a, b) in fr.t.iter().zip(hayro[0].2.iter()) {
                assert!((a - b).abs() < 0.01, "{r}: {:?} {:?}", fr.t, hayro[0].2);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ordenar_paginas() {
        let mut d = sample();
        let (p1, p2) = (pages(&d)[0], pages(&d)[1]);
        insert_blank(&mut d, 1).unwrap();
        assert_eq!(pages(&d).len(), 3);
        assert_eq!(pages(&d)[0], p1);
        assert_eq!(pages(&d)[2], p2);
        move_to(&mut d, &[3], 1).unwrap();
        assert_eq!(pages(&d)[0], p2);
        rotate(&mut d, &[1], 90).unwrap();
        assert_eq!(rotation(&d, p2), 90);
        rotate(&mut d, &[1], -180).unwrap();
        assert_eq!(rotation(&d, p2), 270);
        // Al borrar la página del formulario se van sus campos.
        let form = pages(&d).iter().position(|p| *p == p1).unwrap() + 1;
        delete(&mut d, &[form]).unwrap();
        assert_eq!(pages(&d).len(), 2);
        let mut out = Vec::new();
        d.save_to(&mut out).unwrap();
        let again = Document::load_mem(&out).unwrap();
        assert_eq!(pages(&again).len(), 2);
        let ex = extract(&sample(), &[2]).unwrap();
        assert_eq!(pages(&ex).len(), 1);
        // Combinar: las dos del otro, al final.
        let mut d = sample();
        assert_eq!(insert_doc(&mut d, sample(), 2, None).unwrap(), 2);
        assert_eq!(pages(&d).len(), 4);
        let mut out = Vec::new();
        d.save_to(&mut out).unwrap();
        assert_eq!(pages(&Document::load_mem(&out).unwrap()).len(), 4);
    }

    #[test]
    fn juntar_sin_perder_nada() {
        // Un PDF con índice, un destino con nombre, un enlace a él y un adjunto.
        let mut b = sample();
        let bp = pages(&b);
        crate::pdfmeta::write_outline(&mut b, &[crate::pdfmeta::Node { title: "Anexo".into(), dest: Some(Object::Array(vec![bp[1].into(), "Fit".into()])), action: None, open: false, kids: vec![] }]).unwrap();
        crate::pdfmeta::set_names(&mut b, "Dests", vec![(b"fin".to_vec(), Object::Array(vec![bp[1].into(), "Fit".into()]))]).unwrap();
        let link = b.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()], "Dest" => Object::string_literal("fin") });
        push_annot(&mut b, bp[0], link).unwrap();
        crate::pdfmeta::add_attachment(&mut b, "datos.csv", b"a;b").unwrap();
        let d = combine(vec![("uno".into(), sample()), ("dos".into(), b)]).unwrap();
        let all = pages(&d);
        assert_eq!(all.len(), 4);
        let o = crate::pdfmeta::read_outline(&d);
        assert_eq!(o.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), vec!["uno", "dos"]);
        assert_eq!(o[1].kids[0].title, "Anexo");
        // El enlace de la página 3 sigue llevando a la 4.
        let l = annot_refs(&d, all[2]).into_iter().find(|a| d.get_dictionary(*a).unwrap().get(b"Subtype").unwrap().as_name().unwrap() == b"Link").unwrap();
        let to = d.get_dictionary(l).unwrap().get(b"Dest").unwrap().clone();
        assert_eq!(crate::pdfmeta::dest_page(&d, &to, 0), Some(all[3]));
        assert_eq!(crate::pdfmeta::attachments(&d).len(), 1);
        // Al sacar solo la 3, el enlace (a la 4, que no está) se quita; el adjunto se queda.
        let ex = extract(&d, &[3]).unwrap();
        let p = pages(&ex);
        assert!(annot_refs(&ex, p[0]).iter().all(|a| ex.get_dictionary(*a).unwrap().get(b"Subtype").unwrap().as_name().unwrap() != b"Link"));
        assert!(crate::pdfmeta::read_outline(&ex).iter().all(|n| n.title != "Anexo"));
        assert_eq!(crate::pdfmeta::attachments(&ex).len(), 1);
        let mut out = Vec::new();
        ex.clone().save_to(&mut out).unwrap();
        assert!(out.len() < 20_000);
    }

    #[test]
    fn anotar_y_leerlas() {
        let mut d = sample();
        let base = NewAnnot { page: 1, tool: Tool::Highlight, rects: vec![[50.0, 80.0, 120.0, 95.0]], strokes: vec![], color: [1.0, 0.9, 0.2], width: 2.0, text: String::new(), size: 12.0, author: "Ana".into() };
        add_annot(&mut d, &base).unwrap();
        add_annot(&mut d, &NewAnnot { tool: Tool::Note, rects: vec![[200.0, 200.0, 220.0, 220.0]], text: "Revisar «esto»".into(), ..base.clone() }).unwrap();
        let ft = add_annot(&mut d, &NewAnnot { tool: Tool::Text, rects: vec![[60.0, 300.0, 260.0, 330.0]], text: "Hola, señor".into(), ..base.clone() }).unwrap();
        add_annot(&mut d, &NewAnnot { tool: Tool::Ink, rects: vec![], strokes: vec![vec![(10.0, 10.0), (30.0, 40.0), (50.0, 20.0)]], ..base.clone() }).unwrap();
        add_annot(&mut d, &NewAnnot { tool: Tool::Arrow, rects: vec![], strokes: vec![vec![(100.0, 500.0), (200.0, 450.0)]], ..base.clone() }).unwrap();
        let list = read_annots(&d);
        assert_eq!(list.iter().map(|a| a.kind.as_str()).collect::<Vec<_>>(), ["Highlight", "Text", "FreeText", "Ink", "Line"]);
        assert_eq!(list[1].text, "Revisar «esto»");
        assert_eq!(list[1].author, "Ana");
        // El resaltado está donde se puso (la página sin girar: y al revés).
        assert!((list[0].rect[1] - (842.0 - 97.0)).abs() < 0.5, "{:?}", list[0].rect);
        set_annot_text(&mut d, 1, ft, "Otra cosa").unwrap();
        assert_eq!(read_annots(&d)[2].text, "Otra cosa");
        delete_annot(&mut d, 1, list[1].id).unwrap();
        assert_eq!(read_annots(&d).len(), 4);
        let mut out = Vec::new();
        d.save_to(&mut out).unwrap();
        assert_eq!(read_annots(&Document::load_mem(&out).unwrap()).len(), 4);
    }

    #[test]
    fn marcas_y_capa_de_texto() {
        let dir = std::env::temp_dir().join(format!("cid-pdfops-marks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut d = sample();
        let m = Marks { watermark: "BORRADOR".into(), footer: [String::new(), "Página {n} de {total}".into(), "{bates}".into()], bates: "EXP-".into(), ..Default::default() };
        add_marks(&mut d, &m).unwrap();
        add_text_layer(&mut d, 2, &[([100.0, 200.0, 180.0, 214.0], "invisible".into())]).unwrap();
        let p = dir.join("m.pdf");
        write(&mut d, &p).unwrap();
        if std::env::var("CID_KEEP").is_ok() {
            std::fs::copy(&p, "/tmp/claude-1000/s/699290159855/scratchpad/m.pdf").unwrap();
        }
        let text = crate::pdf::plain_text(&p).unwrap();
        // (la marca de agua, en diagonal, sale letra a letra)
        assert!(text.replace(' ', "").contains("BORRADOR") && text.contains("Página 1 de 2") && text.contains("EXP-000002"), "{text}");
        // La palabra invisible se encuentra donde se puso.
        let (_, _, words) = crate::pdf::page_words(&p, 2).unwrap();
        let w = words.iter().find(|w| w.1 == "invisible").expect("la capa de texto");
        assert!((w.0.left() - 100.0).abs() < 1.0 && (w.0.right() - 180.0).abs() < 2.0 && (w.0.top() - 200.0).abs() < 2.0, "{:?}", w.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn guardar_al_final() {
        // Clásico y con tablas en flujo (los PDF modernos).
        for modern in [false, true] {
            let mut d = sample();
            let mut orig = Vec::new();
            if modern { d.save_modern(&mut orig).unwrap() } else { d.save_to(&mut orig).unwrap() }
            #[allow(deprecated)]
            let mut new = Document::load_mem(&orig).unwrap();
            assert!(incremental(&orig, None, &new).unwrap().is_none());
            rotate(&mut new, &[2], 90).unwrap();
            let out = incremental(&orig, None, &new).unwrap().unwrap();
            assert!(out.starts_with(&orig));
            #[allow(deprecated)]
            let back = Document::load_mem(&out).unwrap();
            let p2 = pages(&back)[1];
            assert_eq!(back.get_dictionary(p2).unwrap().get(b"Rotate").unwrap().as_i64().unwrap(), 90);
            let pdf = hayro::hayro_syntax::Pdf::new(out).unwrap();
            assert_eq!(pdf.pages().len(), 2);
        }
    }

    #[test]
    fn proteger_con_contrasena() {
        let mut d = sample();
        protect(&mut d, &Protect { user: "abre".into(), owner: "dueño".into(), print: true, copy: false, edit: false, annotate: true }).unwrap();
        let mut out = Vec::new();
        d.save_to(&mut out).unwrap();
        assert!(Document::load_mem(&out).is_err() || Document::load_mem(&out).is_ok_and(|d| d.is_encrypted()));
        let back = Document::load_mem_with_options(&out, lopdf::LoadOptions::with_password("abre")).unwrap();
        assert_eq!(pages(&back).len(), 2);
    }

    #[test]
    fn datos_del_formulario() {
        let vals = vec![("datos.nombre".to_string(), "Ñandú (sí)".to_string(), false), ("datos.acepto".into(), "Sí".into(), true), ("total".into(), "12,50".into(), false)];
        let x = to_xfdf(&vals, "form.pdf");
        let back = read_form_data(x.as_bytes()).unwrap();
        assert_eq!(back, vec![("datos.nombre".to_string(), "Ñandú (sí)".to_string()), ("datos.acepto".into(), "Sí".into()), ("total".into(), "12,50".into())]);
        let fdf = to_fdf(&vals, "form.pdf");
        let back = read_form_data(&fdf).unwrap();
        assert_eq!(back.len(), 3);
        assert_eq!(back[0], ("datos.nombre".to_string(), "Ñandú (sí)".to_string()));
        assert_eq!(back[1].1, "Sí");
        // Uno de Acrobat, con /Kids.
        let acro = b"%FDF-1.2\n1 0 obj<</FDF<</Fields[<</T(datos)/Kids[<</T(nif)/V(123X)>>]>><</T(ok)/V/On>>]>>>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF";
        assert_eq!(read_form_data(acro).unwrap(), vec![("datos.nif".to_string(), "123X".to_string()), ("ok".into(), "On".into())]);
    }

    #[test]
    fn fechas() {
        assert_eq!(show_date("D:20261213102200+01'00'"), "13/12/2026 10:22");
        assert!(pdf_date().starts_with("D:20"));
        assert_eq!(expand("{n}/{total} {bates}", 3, 9, "A"), "3/9 A000003");
    }
}
