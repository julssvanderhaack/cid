//! Lo que hay dentro de un PDF además de sus páginas, con lopdf: las
//! propiedades (título, autor, fuentes, seguridad), la numeración propia de
//! las páginas (i, ii, 1, 2…), las capas, los adjuntos, el índice y los
//! destinos con nombre. Sirve para enseñarlo y para que al juntar, extraer
//! o borrar páginas no se pierda nada (los enlaces siguen llevando a su
//! sitio, las capas y los adjuntos van con ellas).

use crate::pdfdoc::{deref, dict, name_str, num, text};
use crate::pdfops::pages;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet};

// ---- árboles de nombres --------------------------------------------------------------

fn walk_names(doc: &Document, node: &Dictionary, out: &mut Vec<(Vec<u8>, Object)>, depth: usize) {
    if depth > 30 || out.len() > 100_000 {
        return;
    }
    if let Some(Object::Array(names)) = node.get(b"Names").ok().map(|n| deref(doc, n)) {
        for pair in names.chunks(2) {
            if let [k, v] = pair {
                if let Ok(k) = deref(doc, k).as_str() {
                    out.push((k.to_vec(), v.clone()));
                }
            }
        }
    }
    if let Some(Object::Array(kids)) = node.get(b"Kids").ok().map(|k| deref(doc, k)) {
        for k in kids {
            if let Ok(kd) = deref(doc, k).as_dict() {
                walk_names(doc, kd, out, depth + 1);
            }
        }
    }
}

/// Lo que hay en el árbol de nombres `/Names /<key>` del catálogo (Dests, EmbeddedFiles…).
pub fn name_entries(doc: &Document, key: &[u8]) -> Vec<(Vec<u8>, Object)> {
    let mut out = Vec::new();
    if let Some(tree) = doc.catalog().ok().and_then(|c| dict(doc, c, b"Names")).and_then(|n| dict(doc, n, key)) {
        walk_names(doc, tree, &mut out, 0);
    }
    out
}

/// Pone el árbol `/Names /<key>` con estas entradas (en una sola hoja, ordenadas).
pub fn set_names(doc: &mut Document, key: &str, mut entries: Vec<(Vec<u8>, Object)>) -> Result<(), String> {
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries.dedup_by(|a, b| a.0 == b.0);
    let mut names = doc.catalog().ok().and_then(|c| dict(doc, c, b"Names")).cloned().unwrap_or_default();
    if entries.is_empty() {
        names.remove(key.as_bytes());
    } else {
        let arr: Vec<Object> = entries.into_iter().flat_map(|(k, v)| [Object::String(k, lopdf::StringFormat::Literal), v]).collect();
        names.set(key, Object::Dictionary(dictionary! { "Names" => arr }));
    }
    let cat = doc.catalog_mut().map_err(|e| e.to_string())?;
    if names.is_empty() {
        cat.remove(b"Names");
    } else {
        cat.set("Names", Object::Dictionary(names));
    }
    Ok(())
}

/// La página a la que lleva un destino (o una acción «ir a»).
pub fn dest_page(doc: &Document, o: &Object, depth: usize) -> Option<ObjectId> {
    if depth > 8 {
        return None;
    }
    match deref(doc, o) {
        Object::Array(a) => a.first()?.as_reference().ok(),
        Object::Dictionary(d) => {
            if d.get(b"S").and_then(Object::as_name).ok().is_some_and(|s| s != b"GoTo") {
                return None;
            }
            dest_page(doc, d.get(b"D").ok()?, depth + 1)
        }
        Object::Name(n) => crate::pdfdoc::named_dest(doc, n).and_then(|d| dest_page(doc, &d, depth + 1)),
        Object::String(s, _) => crate::pdfdoc::named_dest(doc, s).and_then(|d| dest_page(doc, &d, depth + 1)),
        _ => None,
    }
}

// ---- el índice ------------------------------------------------------------------------

/// Una entrada del índice, con las de dentro.
#[derive(Clone, Debug)]
pub struct Node {
    pub title: String,
    pub dest: Option<Object>,
    pub action: Option<Object>,
    pub open: bool,
    pub kids: Vec<Node>,
}

impl Node {
    fn page(&self, doc: &Document) -> Option<ObjectId> {
        self.dest.as_ref().or(self.action.as_ref()).and_then(|d| dest_page(doc, d, 0))
    }
}

/// El índice (los marcadores) del PDF.
pub fn read_outline(doc: &Document) -> Vec<Node> {
    let first = doc.catalog().ok().and_then(|c| dict(doc, c, b"Outlines")).and_then(|o| o.get(b"First").ok()).and_then(|f| f.as_reference().ok());
    let mut seen = HashSet::new();
    first.map(|f| read_level(doc, f, &mut seen, 0)).unwrap_or_default()
}

fn read_level(doc: &Document, mut id: ObjectId, seen: &mut HashSet<ObjectId>, depth: usize) -> Vec<Node> {
    let mut out = Vec::new();
    while depth < 40 && seen.len() < 50_000 && seen.insert(id) {
        let Ok(d) = doc.get_dictionary(id) else { break };
        let title = d.get(b"Title").ok().and_then(|t| text(doc, t)).unwrap_or_default();
        let kids = d.get(b"First").ok().and_then(|f| f.as_reference().ok()).map(|f| read_level(doc, f, seen, depth + 1)).unwrap_or_default();
        let open = d.get(b"Count").ok().and_then(|c| num(doc, c)).is_some_and(|c| c > 0.0);
        out.push(Node { title, dest: d.get(b"Dest").ok().cloned(), action: d.get(b"A").ok().cloned(), open, kids });
        match d.get(b"Next").ok().and_then(|n| n.as_reference().ok()) {
            Some(n) => id = n,
            None => break,
        }
    }
    out
}

/// Pone este índice (sustituye el que hubiera; vacío: ninguno).
pub fn write_outline(doc: &mut Document, nodes: &[Node]) -> Result<(), String> {
    if nodes.is_empty() {
        doc.catalog_mut().map_err(|e| e.to_string())?.remove(b"Outlines");
        return Ok(());
    }
    let root = doc.new_object_id();
    let (first, last, count) = write_level(doc, nodes, root);
    doc.objects.insert(root, Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => first, "Last" => last, "Count" => count }));
    doc.catalog_mut().map_err(|e| e.to_string())?.set("Outlines", root);
    Ok(())
}

fn write_level(doc: &mut Document, nodes: &[Node], parent: ObjectId) -> (ObjectId, ObjectId, i64) {
    let ids: Vec<ObjectId> = nodes.iter().map(|_| doc.new_object_id()).collect();
    let mut visible = 0;
    for (i, n) in nodes.iter().enumerate() {
        let mut d = dictionary! { "Title" => lopdf::text_string(&n.title), "Parent" => parent };
        if i > 0 {
            d.set("Prev", ids[i - 1]);
        }
        if i + 1 < ids.len() {
            d.set("Next", ids[i + 1]);
        }
        if let Some(dest) = &n.dest {
            d.set("Dest", dest.clone());
        } else if let Some(a) = &n.action {
            d.set("A", a.clone());
        }
        visible += 1;
        if !n.kids.is_empty() {
            let (f, l, c) = write_level(doc, &n.kids, ids[i]);
            d.set("First", f);
            d.set("Last", l);
            d.set("Count", if n.open { c } else { -c });
            if n.open {
                visible += c;
            }
        }
        doc.objects.insert(ids[i], Object::Dictionary(d));
    }
    (ids[0], ids[ids.len() - 1], visible)
}

// ---- juntar PDF sin perder nada ----------------------------------------------------

/// Lo que se lleva un PDF al meterlo en otro, además de las páginas.
#[derive(Default)]
pub struct Extras {
    dests: Vec<(Vec<u8>, Object)>,
    old_dests: Vec<(Vec<u8>, Object)>,
    files: Vec<(Vec<u8>, Object)>,
    ocgs: Vec<Object>,
    on: Vec<Object>,
    off: Vec<Object>,
    order: Vec<Object>,
    pub outline: Vec<Node>,
}

/// Lo de `other` (ya renumerado para meterlo en otro) que hay que llevarse.
pub fn take_extras(other: &Document) -> Extras {
    let mut ex = Extras { dests: name_entries(other, b"Dests"), files: name_entries(other, b"EmbeddedFiles"), outline: read_outline(other), ..Default::default() };
    // Los nombres como valores de dentro (los que estaban por referencia en `other` pueden ser objetos sueltos).
    let cat = other.catalog().ok();
    if let Some(d) = cat.and_then(|c| dict(other, c, b"Dests")) {
        ex.old_dests = d.iter().map(|(k, v)| (k.clone(), deref(other, v).clone())).collect();
    }
    if let Some(oc) = cat.and_then(|c| dict(other, c, b"OCProperties")) {
        let arr = |d: &Dictionary, k: &[u8]| d.get(k).ok().map(|a| deref(other, a)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
        ex.ocgs = arr(oc, b"OCGs");
        if let Some(d) = dict(other, oc, b"D") {
            ex.on = arr(d, b"ON");
            ex.off = arr(d, b"OFF");
            ex.order = arr(d, b"Order");
        }
    }
    ex
}

/// Pone en `doc` lo que trae otro PDF: sus destinos con nombre, sus
/// adjuntos, sus capas y su índice (dentro de una entrada `title` que
/// lleva a su primera página, si se da).
pub fn put_extras(doc: &mut Document, ex: Extras, title: Option<&str>, first: Option<ObjectId>) -> Result<(), String> {
    if !ex.dests.is_empty() {
        let mut mine = name_entries(doc, b"Dests");
        let have: HashSet<Vec<u8>> = mine.iter().map(|e| e.0.clone()).collect();
        mine.extend(ex.dests.into_iter().filter(|e| !have.contains(&e.0)));
        set_names(doc, "Dests", mine)?;
    }
    if !ex.old_dests.is_empty() {
        let mut d = doc.catalog().ok().and_then(|c| dict(doc, c, b"Dests")).cloned().unwrap_or_default();
        for (k, v) in ex.old_dests {
            if !d.has(&k) {
                d.set(k, v);
            }
        }
        doc.catalog_mut().map_err(|e| e.to_string())?.set("Dests", Object::Dictionary(d));
    }
    if !ex.files.is_empty() {
        let mut mine = name_entries(doc, b"EmbeddedFiles");
        let mut have: HashSet<Vec<u8>> = mine.iter().map(|e| e.0.clone()).collect();
        for (mut k, v) in ex.files {
            let base = k.clone();
            let mut n = 2;
            while have.contains(&k) {
                k = [base.clone(), format!(" ({n})").into_bytes()].concat();
                n += 1;
            }
            have.insert(k.clone());
            mine.push((k, v));
        }
        set_names(doc, "EmbeddedFiles", mine)?;
    }
    if !ex.ocgs.is_empty() {
        let mut oc = doc.catalog().ok().and_then(|c| dict(doc, c, b"OCProperties")).cloned().unwrap_or_default();
        let mut d = dict(doc, &oc, b"D").cloned().unwrap_or_default();
        let add = |dd: &mut Dictionary, k: &str, more: Vec<Object>| {
            if more.is_empty() {
                return;
            }
            let mut a = dd.get(k.as_bytes()).ok().map(|a| deref(doc, a)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
            a.extend(more);
            dd.set(k, Object::Array(a));
        };
        add(&mut oc, "OCGs", ex.ocgs);
        add(&mut d, "ON", ex.on);
        add(&mut d, "OFF", ex.off);
        add(&mut d, "Order", ex.order);
        oc.set("D", Object::Dictionary(d));
        doc.catalog_mut().map_err(|e| e.to_string())?.set("OCProperties", Object::Dictionary(oc));
    }
    let mut outline = read_outline(doc);
    match (title, first) {
        (Some(t), Some(p)) => outline.push(Node { title: t.to_string(), dest: Some(Object::Array(vec![p.into(), "Fit".into()])), action: None, open: false, kids: ex.outline }),
        _ => outline.extend(ex.outline),
    }
    write_outline(doc, &outline)
}

/// Lo que queda de un PDF al quitarle las páginas `gone`: fuera las
/// entradas del índice, los destinos y los enlaces que llevaban a ellas, y
/// las referencias que las mantendrían dentro del fichero sin verse.
pub fn forget_pages(doc: &mut Document, gone: &HashSet<ObjectId>) -> Result<(), String> {
    if gone.is_empty() {
        return Ok(());
    }
    // El índice: las entradas de esas páginas se van; las de dentro suben.
    fn keep(doc: &Document, nodes: Vec<Node>, gone: &HashSet<ObjectId>) -> Vec<Node> {
        let mut out = Vec::new();
        for mut n in nodes {
            n.kids = keep(doc, std::mem::take(&mut n.kids), gone);
            if n.page(doc).is_some_and(|p| gone.contains(&p)) {
                out.extend(n.kids);
            } else {
                out.push(n);
            }
        }
        out
    }
    // Los enlaces de las páginas que quedan a las que se van.
    for pid in pages(doc) {
        let list = crate::pdfops::annot_refs(doc, pid);
        let kept: Vec<ObjectId> = list
            .iter()
            .copied()
            .filter(|a| {
                let Ok(d) = doc.get_dictionary(*a) else { return true };
                if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Link") {
                    return true;
                }
                let to = d.get(b"Dest").ok().or_else(|| d.get(b"A").ok());
                !to.and_then(|t| dest_page(doc, t, 0)).is_some_and(|p| gone.contains(&p))
            })
            .collect();
        if kept.len() != list.len() {
            crate::pdfops::set_annot_refs(doc, pid, kept)?;
        }
    }
    let outline = read_outline(doc);
    if !outline.is_empty() {
        let kept = keep(doc, outline, gone);
        write_outline(doc, &kept)?;
    }
    let dests = name_entries(doc, b"Dests");
    if !dests.is_empty() {
        let kept: Vec<_> = dests.into_iter().filter(|(_, v)| !dest_page(doc, v, 0).is_some_and(|p| gone.contains(&p))).collect();
        set_names(doc, "Dests", kept)?;
    }
    if let Some(d) = doc.catalog().ok().and_then(|c| dict(doc, c, b"Dests")).cloned() {
        let kept: Dictionary = d.into_iter().filter(|(_, v)| !dest_page(doc, v, 0).is_some_and(|p| gone.contains(&p))).collect();
        doc.catalog_mut().map_err(|e| e.to_string())?.set("Dests", Object::Dictionary(kept));
    }
    // Lo demás que las nombre (la estructura de accesibilidad, hilos…), a nada.
    fn null(o: &mut Object, gone: &HashSet<ObjectId>) {
        match o {
            Object::Reference(id) if gone.contains(id) => *o = Object::Null,
            Object::Array(a) => a.iter_mut().for_each(|x| null(x, gone)),
            Object::Dictionary(d) => d.iter_mut().for_each(|(_, x)| null(x, gone)),
            Object::Stream(s) => s.dict.iter_mut().for_each(|(_, x)| null(x, gone)),
            _ => {}
        }
    }
    for (id, o) in doc.objects.iter_mut() {
        if !gone.contains(id) {
            null(o, gone);
        }
    }
    Ok(())
}

// ---- la numeración de las páginas ---------------------------------------------------

fn roman(mut n: i64) -> String {
    const R: [(i64, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    if !(1..=4999).contains(&n) {
        return n.to_string();
    }
    for (v, r) in R {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

fn letters(n: i64) -> String {
    if n < 1 {
        return n.to_string();
    }
    let c = (b'a' + ((n - 1) % 26) as u8) as char;
    c.to_string().repeat(((n - 1) / 26 + 1).min(100) as usize)
}

/// Cómo se llama cada página según el PDF (i, ii, 1, 2, A-1…); vacío si no lo dice.
pub fn page_labels(doc: &Document) -> Vec<String> {
    let Some(tree) = doc.catalog().ok().and_then(|c| dict(doc, c, b"PageLabels")) else { return Vec::new() };
    let mut ranges: Vec<(i64, Dictionary)> = Vec::new();
    fn walk(doc: &Document, node: &Dictionary, out: &mut Vec<(i64, Dictionary)>, depth: usize) {
        if depth > 30 {
            return;
        }
        if let Some(Object::Array(nums)) = node.get(b"Nums").ok().map(|n| deref(doc, n)) {
            for pair in nums.chunks(2) {
                if let [k, v] = pair {
                    if let (Ok(k), Ok(v)) = (deref(doc, k).as_i64(), deref(doc, v).as_dict()) {
                        out.push((k, v.clone()));
                    }
                }
            }
        }
        if let Some(Object::Array(kids)) = node.get(b"Kids").ok().map(|k| deref(doc, k)) {
            for k in kids {
                if let Ok(kd) = deref(doc, k).as_dict() {
                    walk(doc, kd, out, depth + 1);
                }
            }
        }
    }
    walk(doc, tree, &mut ranges, 0);
    ranges.sort_by_key(|r| r.0);
    let n = pages(doc).len();
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n as i64 {
        let Some((start, d)) = ranges.iter().rev().find(|r| r.0 <= i) else {
            out.push((i + 1).to_string());
            continue;
        };
        let st = d.get(b"St").ok().and_then(|s| num(doc, s)).unwrap_or(1.0) as i64;
        let k = st + (i - start);
        let prefix = d.get(b"P").ok().and_then(|p| text(doc, p)).unwrap_or_default();
        let body = match d.get(b"S").and_then(Object::as_name).ok() {
            Some(b"D") => k.to_string(),
            Some(b"r") => roman(k),
            Some(b"R") => roman(k).to_uppercase(),
            Some(b"a") => letters(k),
            Some(b"A") => letters(k).to_uppercase(),
            _ => String::new(),
        };
        out.push(format!("{prefix}{body}"));
    }
    out
}

// ---- las capas -----------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: ObjectId,
    pub name: String,
    /// Encendida al abrir el PDF.
    pub on: bool,
    /// Cuánto va metida en el árbol de capas (para dibujarlo).
    pub level: usize,
}

/// Las capas del PDF (contenido opcional), en el orden en que las enseña.
pub fn layers(doc: &Document) -> Vec<Layer> {
    let Some(oc) = doc.catalog().ok().and_then(|c| dict(doc, c, b"OCProperties")) else { return Vec::new() };
    let arr = |d: &Dictionary, k: &[u8]| d.get(k).ok().map(|a| deref(doc, a)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
    let ids = |a: Vec<Object>| a.iter().filter_map(|o| o.as_reference().ok()).collect::<Vec<_>>();
    let all = ids(arr(oc, b"OCGs"));
    let d = dict(doc, oc, b"D").cloned().unwrap_or_default();
    let base_off = d.get(b"BaseState").and_then(Object::as_name).ok() == Some(b"OFF");
    let (on, off): (HashSet<ObjectId>, HashSet<ObjectId>) = (ids(arr(&d, b"ON")).into_iter().collect(), ids(arr(&d, b"OFF")).into_iter().collect());
    let state = |id: &ObjectId| if base_off { on.contains(id) } else { !off.contains(id) };
    let name = |id: ObjectId| doc.get_dictionary(id).ok().and_then(|d| d.get(b"Name").ok()).and_then(|n| text(doc, n)).unwrap_or_else(|| format!("{} {}", crate::i18n::tr("Capa"), id.0));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    fn walk(doc: &Document, a: &[Object], level: usize, out: &mut Vec<(ObjectId, usize)>, seen: &mut HashSet<ObjectId>) {
        for o in a {
            match o {
                Object::Reference(id) if matches!(doc.get_object(*id), Ok(Object::Array(_))) => {
                    if let Ok(Object::Array(sub)) = doc.get_object(*id) {
                        if level < 10 {
                            walk(doc, sub, level + 1, out, seen);
                        }
                    }
                }
                Object::Reference(id) => {
                    if seen.insert(*id) {
                        out.push((*id, level));
                    }
                }
                Object::Array(sub) if level < 10 => walk(doc, sub, level + 1, out, seen),
                _ => {}
            }
        }
    }
    let mut ordered = Vec::new();
    walk(doc, &arr(&d, b"Order"), 0, &mut ordered, &mut seen);
    let set: HashSet<ObjectId> = all.iter().copied().collect();
    for (id, level) in ordered.into_iter().filter(|(id, _)| set.contains(id)) {
        out.push(Layer { id, name: name(id), on: state(&id), level });
    }
    for id in all {
        if !out.iter().any(|l| l.id == id) {
            out.push(Layer { id, name: name(id), on: state(&id), level: 0 });
        }
    }
    out
}

/// El PDF `bytes` con estas capas apagadas y las demás encendidas (para
/// dibujarlo así; el fichero no cambia).
#[allow(deprecated)]
pub fn with_layers(bytes: &[u8], off: &HashSet<ObjectId>) -> Result<Vec<u8>, String> {
    let mut doc = Document::load_mem(bytes).map_err(|e| e.to_string())?;
    let all: Vec<ObjectId> = layers(&doc).into_iter().map(|l| l.id).collect();
    let mut oc = doc.catalog().ok().and_then(|c| dict(&doc, c, b"OCProperties")).cloned().ok_or("sin capas")?;
    let mut d = dict(&doc, &oc, b"D").cloned().unwrap_or_default();
    d.set("BaseState", "ON");
    d.set("ON", all.iter().filter(|i| !off.contains(i)).map(|i| Object::Reference(*i)).collect::<Vec<_>>());
    d.set("OFF", all.iter().filter(|i| off.contains(i)).map(|i| Object::Reference(*i)).collect::<Vec<_>>());
    oc.set("D", Object::Dictionary(d));
    doc.catalog_mut().map_err(|e| e.to_string())?.set("OCProperties", Object::Dictionary(oc));
    if let Some(state) = doc.encryption_state.clone() {
        doc.encrypt(&state).map_err(|e| e.to_string())?;
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

// ---- los adjuntos --------------------------------------------------------------------

/// Dónde está un adjunto: en la lista del documento o en una nota de una página.
#[derive(Clone, Debug, PartialEq)]
pub enum AttAt {
    Names(Vec<u8>),
    Annot(ObjectId),
}

#[derive(Clone, Debug)]
pub struct Attachment {
    pub name: String,
    pub desc: String,
    pub size: Option<u64>,
    /// La página, si va en una nota de adjunto.
    pub page: Option<usize>,
    pub at: AttAt,
}

fn filespec_name(doc: &Document, fs: &Dictionary) -> String {
    [b"UF".as_slice(), b"F", b"Unix", b"DOS", b"Mac"].iter().find_map(|k| fs.get(k).ok().and_then(|o| text(doc, o))).map(|n| n.rsplit(['/', '\\']).next().unwrap_or(&n).to_string()).unwrap_or_default()
}

fn embedded_stream<'a>(doc: &'a Document, fs: &'a Dictionary) -> Option<&'a Stream> {
    let ef = dict(doc, fs, b"EF")?;
    [b"UF".as_slice(), b"F"].iter().find_map(|k| ef.get(k).ok().map(|o| deref(doc, o)).and_then(|o| o.as_stream().ok()))
}

/// Los ficheros que lleva dentro el PDF.
pub fn attachments(doc: &Document) -> Vec<Attachment> {
    let mut out = Vec::new();
    let size = |doc: &Document, fs: &Dictionary| {
        let st = embedded_stream(doc, fs)?;
        dict(doc, &st.dict, b"Params").and_then(|p| p.get(b"Size").ok()).and_then(|s| num(doc, s)).map(|s| s as u64).or(Some(st.content.len() as u64))
    };
    for (k, v) in name_entries(doc, b"EmbeddedFiles") {
        let Ok(fs) = deref(doc, &v).as_dict() else { continue };
        let mut name = filespec_name(doc, fs);
        if name.is_empty() {
            name = lopdf::decode_text_string(&Object::String(k.clone(), lopdf::StringFormat::Literal)).unwrap_or_else(|_| name_str(&k));
        }
        let desc = fs.get(b"Desc").ok().and_then(|o| text(doc, o)).unwrap_or_default();
        out.push(Attachment { name, desc, size: size(doc, fs), page: None, at: AttAt::Names(k) });
    }
    for (i, pid) in pages(doc).into_iter().enumerate() {
        for id in crate::pdfops::annot_refs(doc, pid) {
            let Ok(d) = doc.get_dictionary(id) else { continue };
            if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"FileAttachment") {
                continue;
            }
            let Some(fs) = d.get(b"FS").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok()) else { continue };
            let desc = d.get(b"Contents").ok().and_then(|o| text(doc, o)).unwrap_or_default();
            out.push(Attachment { name: filespec_name(doc, fs), desc, size: size(doc, fs), page: Some(i + 1), at: AttAt::Annot(id) });
        }
    }
    out
}

/// Lo que hay dentro de un adjunto.
pub fn attachment_bytes(doc: &Document, at: &AttAt) -> Result<Vec<u8>, String> {
    let fs = match at {
        AttAt::Names(k) => name_entries(doc, b"EmbeddedFiles").into_iter().find(|(n, _)| n == k).map(|(_, v)| v),
        AttAt::Annot(id) => doc.get_dictionary(*id).ok().and_then(|d| d.get(b"FS").ok()).cloned(),
    }
    .ok_or("no está el adjunto")?;
    let fs = deref(doc, &fs).as_dict().map_err(|e| e.to_string())?;
    let st = embedded_stream(doc, fs).ok_or("el adjunto no va dentro del PDF")?;
    Ok(if st.dict.has(b"Filter") { st.decompressed_content().map_err(|e| e.to_string())? } else { st.content.clone() })
}

/// Mete un fichero en el PDF (en su lista de adjuntos).
pub fn add_attachment(doc: &mut Document, name: &str, bytes: &[u8]) -> Result<(), String> {
    let date = crate::pdfops::pdf_date();
    let mut st = Stream::new(dictionary! { "Type" => "EmbeddedFile", "Params" => dictionary! { "Size" => bytes.len() as i64, "ModDate" => Object::string_literal(date) } }, bytes.to_vec());
    let _ = st.compress();
    let sid = doc.add_object(Object::Stream(st));
    let fs = doc.add_object(dictionary! { "Type" => "Filespec", "F" => Object::string_literal(name.as_bytes().to_vec()), "UF" => lopdf::text_string(name), "EF" => dictionary! { "F" => sid, "UF" => sid } });
    let mut list = name_entries(doc, b"EmbeddedFiles");
    let mut key = name.to_string();
    let mut n = 2;
    while list.iter().any(|(k, _)| k == key.as_bytes()) {
        key = format!("{name} ({n})");
        n += 1;
    }
    list.push((key.into_bytes(), Object::Reference(fs)));
    set_names(doc, "EmbeddedFiles", list)
}

/// Quita un adjunto de la lista del documento.
pub fn remove_attachment(doc: &mut Document, key: &[u8]) -> Result<(), String> {
    let list: Vec<_> = name_entries(doc, b"EmbeddedFiles").into_iter().filter(|(k, _)| k != key).collect();
    set_names(doc, "EmbeddedFiles", list)
}

// ---- las propiedades -----------------------------------------------------------------

/// Lo que se puede cambiar de la descripción.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
}

#[derive(Clone, Debug, Default)]
pub struct Props {
    pub info: Info,
    pub creator: String,
    pub producer: String,
    pub created: String,
    pub modified: String,
    pub version: String,
    pub pages: usize,
    pub page_size: String,
    pub file_size: u64,
    /// Cuántas veces se ha guardado añadiendo al final.
    pub revisions: usize,
    pub linearized: bool,
    pub tagged: bool,
    pub fields: usize,
    pub layers: usize,
    pub attachments: usize,
    pub signatures: usize,
    /// Nombre, tipo e incrustada.
    pub fonts: Vec<(String, String, bool)>,
    /// Lo de la seguridad: qué y cómo.
    pub security: Vec<(String, String)>,
}

fn paper(w: f64, h: f64) -> String {
    let (a, b) = (w.min(h), w.max(h));
    let names = [(595.0, 842.0, "A4"), (842.0, 1191.0, "A3"), (420.0, 595.0, "A5"), (612.0, 792.0, "Carta"), (612.0, 1008.0, "Legal"), (499.0, 709.0, "B5")];
    let mm = |p: f64| (p / 72.0 * 25.4).round();
    let name = names.iter().find(|(x, y, _)| (a - x).abs() < 3.0 && (b - y).abs() < 3.0).map(|n| format!("{}, ", crate::i18n::tr(n.2))).unwrap_or_default();
    let orient = if w > h { crate::i18n::tr("apaisada").into_owned() } else { crate::i18n::tr("vertical").into_owned() };
    format!("{name}{} × {} mm ({orient})", mm(w), mm(h))
}

/// Las fuentes que usan las páginas (también dentro de sus dibujos).
fn fonts(doc: &Document) -> Vec<(String, String, bool)> {
    let mut seen: HashMap<String, (String, bool)> = HashMap::new();
    fn res(doc: &Document, r: &Dictionary, seen: &mut HashMap<String, (String, bool)>, depth: usize, visited: &mut HashSet<ObjectId>) {
        if let Some(fd) = dict(doc, r, b"Font") {
            for (_, f) in fd.iter() {
                let Ok(f) = deref(doc, f).as_dict() else { continue };
                let base = f.get(b"BaseFont").ok().and_then(|n| text(doc, n)).unwrap_or_else(|| "(sin nombre)".into());
                let sub = f.get(b"Subtype").and_then(Object::as_name).map(name_str).unwrap_or_default();
                let desc = if sub == "Type0" {
                    f.get(b"DescendantFonts").ok().map(|d| deref(doc, d)).and_then(|d| d.as_array().ok()).and_then(|a| a.first()).map(|d| deref(doc, d)).and_then(|d| d.as_dict().ok()).and_then(|d| dict(doc, d, b"FontDescriptor"))
                } else {
                    dict(doc, f, b"FontDescriptor")
                };
                let embedded = sub == "Type3" || desc.is_some_and(|d| d.has(b"FontFile") || d.has(b"FontFile2") || d.has(b"FontFile3"));
                // Los subconjuntos (ABCDEF+Nombre), por su nombre.
                let shown = match base.split_once('+') {
                    Some((tag, rest)) if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) => rest.to_string(),
                    _ => base,
                };
                let e = seen.entry(shown).or_insert((sub, embedded));
                e.1 |= embedded;
            }
        }
        if depth < 4 {
            if let Some(xo) = dict(doc, r, b"XObject") {
                for (_, x) in xo.iter() {
                    let Ok(id) = x.as_reference() else { continue };
                    if !visited.insert(id) {
                        continue;
                    }
                    if let Ok(Object::Stream(s)) = doc.get_object(id) {
                        if let Some(r2) = dict(doc, &s.dict, b"Resources") {
                            res(doc, r2, seen, depth + 1, visited);
                        }
                    }
                }
            }
        }
    }
    let mut visited = HashSet::new();
    for pid in pages(doc) {
        if let Some(r) = crate::pdfops::inherited(doc, pid, b"Resources") {
            if let Ok(r) = deref(doc, &r).as_dict() {
                res(doc, r, &mut seen, 0, &mut visited);
            }
        }
    }
    let mut out: Vec<(String, String, bool)> = seen.into_iter().map(|(n, (s, e))| (n, s, e)).collect();
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

/// Las propiedades del PDF: `doc` es lo de ahora; `orig`, los bytes del
/// fichero (para su tamaño, sus versiones guardadas y su cifrado).
pub fn props(doc: &Document, orig: &[u8], state: Option<&lopdf::EncryptionState>, password: Option<&str>) -> Props {
    let info = doc.trailer.get(b"Info").ok().map(|i| deref(doc, i)).and_then(|i| i.as_dict().ok()).cloned().unwrap_or_default();
    let get = |k: &[u8]| info.get(k).ok().and_then(|o| text(doc, o)).unwrap_or_default().trim().to_string();
    let all = pages(doc);
    let mut p = Props {
        info: Info { title: get(b"Title"), author: get(b"Author"), subject: get(b"Subject"), keywords: get(b"Keywords") },
        creator: get(b"Creator"),
        producer: get(b"Producer"),
        created: crate::pdfops::show_date(&get(b"CreationDate")),
        modified: crate::pdfops::show_date(&get(b"ModDate")),
        pages: all.len(),
        file_size: orig.len() as u64,
        ..Default::default()
    };
    // La versión: la del principio del fichero o la del catálogo, la mayor.
    let head = orig.get(..1024).and_then(|h| std::str::from_utf8(&h[..h.iter().position(|b| *b == b'\n' || *b == b'\r').unwrap_or(h.len().min(16))]).ok()).and_then(|h| h.strip_prefix("%PDF-")).map(|v| v.trim().to_string()).unwrap_or_default();
    let cat_v = doc.catalog().ok().and_then(|c| c.get(b"Version").ok()).and_then(|v| text(doc, v)).unwrap_or_default();
    p.version = if cat_v > head { cat_v } else { head };
    p.revisions = orig.windows(5).filter(|w| w == b"%%EOF").count().max(1);
    p.linearized = orig.get(..1024).is_some_and(|h| h.windows(11).any(|w| w == b"/Linearized"));
    if let Some(first) = all.first() {
        let f = crate::pdfops::Frame::of(doc, *first);
        p.page_size = paper(f.w, f.h);
    }
    let cat = doc.catalog().ok();
    p.tagged = cat.is_some_and(|c| c.has(b"StructTreeRoot") || dict(doc, c, b"MarkInfo").and_then(|m| m.get(b"Marked").ok()).and_then(|m| m.as_bool().ok()).unwrap_or(false));
    if let Some(form) = cat.and_then(|c| dict(doc, c, b"AcroForm")) {
        fn count(doc: &Document, a: &[Object], depth: usize, sig: &mut usize) -> usize {
            a.iter()
                .map(|o| {
                    let Ok(d) = deref(doc, o).as_dict() else { return 0 };
                    match d.get(b"Kids").ok().map(|k| deref(doc, k)).and_then(|k| k.as_array().ok()) {
                        Some(kids) if depth < 20 && kids.iter().any(|k| deref(doc, k).as_dict().is_ok_and(|kd| kd.has(b"T"))) => count(doc, kids, depth + 1, sig),
                        _ => {
                            if d.get(b"FT").and_then(Object::as_name).ok() == Some(b"Sig") {
                                *sig += 1;
                            }
                            1
                        }
                    }
                })
                .sum()
        }
        let roots = form.get(b"Fields").ok().map(|f| deref(doc, f)).and_then(|a| a.as_array().ok()).cloned().unwrap_or_default();
        p.fields = count(doc, &roots, 0, &mut p.signatures);
    }
    p.layers = layers(doc).len();
    p.attachments = attachments(doc).len();
    p.fonts = fonts(doc);
    let tr = |s: &str| crate::i18n::tr(s).into_owned();
    match state {
        None => p.security.push((tr("Cifrado"), tr("No, cualquiera puede abrirlo"))),
        Some(st) => {
            let stream_cf = st.default_stream_filter().to_vec();
            let method = st.crypt_filters().get(&stream_cf).map(|f| name_str(f.method())).unwrap_or_default();
            let bits = st.key_length().map(|b| if b <= 32 { b * 8 } else { b }).unwrap_or(match st.revision() {
                2 => 40,
                5 | 6 => 256,
                _ => 128,
            });
            let how = match (st.revision(), method.as_str()) {
                (5 | 6, _) | (_, "AESV3") => "AES de 256 bits".to_string(),
                (_, "AESV2") => "AES de 128 bits".to_string(),
                _ => format!("RC4 de {bits} bits"),
            };
            p.security.push((tr("Cifrado"), format!("{} ({} {}, R{})", tr(&how), tr("revisión"), st.version(), st.revision())));
            p.security.push((tr("Abierto"), if password.is_some() { tr("Con la contraseña") } else { tr("Sin contraseña (solo limita lo que se puede hacer)") }));
            let perm = st.permissions();
            use lopdf::Permissions as P;
            for (flag, what) in [(P::PRINTABLE, "Imprimir"), (P::PRINTABLE_IN_HIGH_QUALITY, "Imprimir en alta calidad"), (P::MODIFIABLE, "Cambiar el documento"), (P::COPYABLE, "Copiar el texto y las imágenes"), (P::COPYABLE_FOR_ACCESSIBILITY, "Copiar para la accesibilidad"), (P::ANNOTABLE, "Comentar"), (P::FILLABLE, "Rellenar formularios"), (P::ASSEMBLABLE, "Ordenar las páginas")] {
                p.security.push((tr(what), if perm.contains(flag) { tr("Sí") } else { tr("No") }));
            }
        }
    }
    p
}

/// Cambia el título, el autor, el asunto y las palabras clave (en /Info y
/// en los metadatos XMP, si los hay, que es lo que miran algunos lectores).
pub fn set_info(doc: &mut Document, i: &Info) -> Result<(), String> {
    let mut info = doc.trailer.get(b"Info").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok()).cloned().unwrap_or_default();
    for (k, v) in [("Title", &i.title), ("Author", &i.author), ("Subject", &i.subject), ("Keywords", &i.keywords)] {
        if v.trim().is_empty() {
            info.remove(k.as_bytes());
        } else {
            info.set(k, lopdf::text_string(v.trim()));
        }
    }
    info.set("ModDate", Object::string_literal(crate::pdfops::pdf_date()));
    let id = match doc.trailer.get(b"Info").ok().and_then(|o| o.as_reference().ok()) {
        Some(id) => id,
        None => doc.new_object_id(),
    };
    doc.objects.insert(id, Object::Dictionary(info));
    doc.trailer.set("Info", id);
    // Los XMP: se cambia lo que ya está; si no está, se deja.
    let Some(mid) = doc.catalog().ok().and_then(|c| c.get(b"Metadata").ok()).and_then(|m| m.as_reference().ok()) else { return Ok(()) };
    let Ok(Object::Stream(st)) = doc.get_object(mid) else { return Ok(()) };
    let xml = if st.dict.has(b"Filter") { st.decompressed_content().ok() } else { Some(st.content.clone()) };
    let Some(xml) = xml.and_then(|x| String::from_utf8(x).ok()) else { return Ok(()) };
    let esc = |s: &str| s.trim().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = xml.clone();
    for (tag, v) in [("dc:title", &i.title), ("dc:creator", &i.author), ("dc:description", &i.subject)] {
        let re = regex::Regex::new(&format!(r"(?s)(<{tag}>.*?<rdf:li[^>]*>)(.*?)(</rdf:li>)")).map_err(|e| e.to_string())?;
        out = re.replace(&out, |c: &regex::Captures| format!("{}{}{}", &c[1], esc(v), &c[3])).into_owned();
    }
    let re = regex::Regex::new(r"(?s)(<pdf:Keywords>)(.*?)(</pdf:Keywords>)").map_err(|e| e.to_string())?;
    out = re.replace(&out, |c: &regex::Captures| format!("{}{}{}", &c[1], esc(&i.keywords), &c[3])).into_owned();
    if out != xml {
        let mut d = st.dict.clone();
        d.remove(b"Filter");
        d.remove(b"DecodeParms");
        doc.objects.insert(mid, Object::Stream(Stream::new(d, out.into_bytes())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Document {
        #[allow(deprecated)]
        Document::load_mem(&crate::pdfdoc::tests::sample()).unwrap()
    }

    #[test]
    fn numeracion_de_paginas() {
        let mut d = sample();
        let tree = dictionary! { "Nums" => vec![0.into(), Object::Dictionary(dictionary! { "S" => "r" }), 1.into(), Object::Dictionary(dictionary! { "S" => "D", "P" => Object::string_literal("A-"), "St" => 7 })] };
        d.catalog_mut().unwrap().set("PageLabels", Object::Dictionary(tree));
        assert_eq!(page_labels(&d), vec!["i", "A-7"]);
        assert!(page_labels(&sample()).is_empty());
        assert_eq!(roman(1994), "mcmxciv");
        assert_eq!(letters(28), "bb");
    }

    #[test]
    fn indice_adjuntos_y_capas() {
        let mut d = sample();
        let p = pages(&d);
        let nodes = vec![Node { title: "Uno".into(), dest: Some(Object::Array(vec![p[0].into(), "Fit".into()])), action: None, open: true, kids: vec![Node { title: "Dos".into(), dest: Some(Object::Array(vec![p[1].into(), "Fit".into()])), action: None, open: false, kids: vec![] }] }];
        write_outline(&mut d, &nodes).unwrap();
        let back = read_outline(&d);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].kids[0].title, "Dos");
        // Al quitar la página 1, «Dos» sube y «Uno» se va.
        let gone: HashSet<ObjectId> = [p[0]].into();
        forget_pages(&mut d, &gone).unwrap();
        let back = read_outline(&d);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].title, "Dos");
        // Adjuntos.
        add_attachment(&mut d, "notas.txt", b"hola").unwrap();
        add_attachment(&mut d, "notas.txt", b"adios").unwrap();
        let a = attachments(&d);
        assert_eq!(a.len(), 2);
        assert_eq!(attachment_bytes(&d, &a[1].at).unwrap(), b"adios");
        remove_attachment(&mut d, b"notas.txt").unwrap();
        assert_eq!(attachments(&d).len(), 1);
        // Capas.
        let l1 = d.add_object(dictionary! { "Type" => "OCG", "Name" => lopdf::text_string("Borrador") });
        let l2 = d.add_object(dictionary! { "Type" => "OCG", "Name" => lopdf::text_string("Notas") });
        d.catalog_mut().unwrap().set("OCProperties", dictionary! { "OCGs" => vec![l1.into(), l2.into()], "D" => dictionary! { "OFF" => vec![l2.into()] } });
        let ls = layers(&d);
        assert_eq!(ls.iter().map(|l| (l.name.as_str(), l.on)).collect::<Vec<_>>(), vec![("Borrador", true), ("Notas", false)]);
        let mut bytes = Vec::new();
        d.save_to(&mut bytes).unwrap();
        let flipped = with_layers(&bytes, &[l1].into()).unwrap();
        #[allow(deprecated)]
        let d2 = Document::load_mem(&flipped).unwrap();
        assert_eq!(layers(&d2).iter().map(|l| l.on).collect::<Vec<_>>(), vec![false, true]);
    }

    #[test]
    fn propiedades() {
        let mut d = sample();
        set_info(&mut d, &Info { title: "Informe".into(), author: "Ana".into(), subject: String::new(), keywords: "a, b".into() }).unwrap();
        let mut bytes = Vec::new();
        d.save_to(&mut bytes).unwrap();
        let p = props(&d, &bytes, None, None);
        assert_eq!(p.info.title, "Informe");
        assert_eq!(p.info.author, "Ana");
        assert_eq!(p.pages, 2);
        assert!(p.page_size.contains("210 × 297"));
        assert!(p.fields >= 1);
        assert_eq!(p.revisions, 1);
    }
}
