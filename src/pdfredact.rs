//! Tachar de verdad (como «Redactar» en Acrobat): lo que hay debajo de las
//! zonas elegidas se borra del PDF, no solo se tapa. Las letras se quitan
//! de lo que dibuja la página (una a una: las de al lado se quedan donde
//! estaban), las imágenes se pintan de negro por dentro (o, si no se pueden
//! abrir, se quitan enteras), y las anotaciones y campos de encima, fuera.
//! Luego, si se pide, un recuadro del color elegido.
//!
//! Lo mismo sirve para «Editar texto»: se borra lo de debajo y se escribe
//! encima lo nuevo (con Helvetica).

use crate::pdfops::{apply, invert, mul, pages, Frame, M};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::HashMap;
use std::rc::Rc;

/// Lo que se ha quitado.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Removed {
    pub glyphs: usize,
    pub images: usize,
    pub annots: usize,
}

/// Lo justo de una fuente para saber dónde va cada letra.
struct FontInfo {
    two_byte: bool,
    /// Ancho de cada código (en milésimas, o en las unidades de su /FontMatrix).
    widths: HashMap<u32, f64>,
    default: f64,
    /// Lo que mide una unidad de ancho (0,001; en las Type3, su /FontMatrix).
    scale: f64,
}

impl FontInfo {
    fn read(doc: &Document, d: &Dictionary) -> FontInfo {
        let deref = |o: &Object| crate::pdfdoc::deref(doc, o).clone();
        let num = |o: &Object| crate::pdfdoc::num(doc, o);
        let sub = d.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
        let mut info = FontInfo { two_byte: false, widths: HashMap::new(), default: 500.0, scale: 0.001 };
        if sub == b"Type0" {
            info.two_byte = true;
            let desc = d.get(b"DescendantFonts").ok().map(deref).and_then(|a| a.as_array().ok().and_then(|a| a.first().cloned())).map(|o| deref(&o));
            if let Some(Object::Dictionary(cid)) = desc {
                info.default = cid.get(b"DW").ok().and_then(num).unwrap_or(1000.0);
                if let Ok(w) = cid.get(b"W").map(deref) {
                    let list = w.as_array().cloned().unwrap_or_default();
                    let mut k = 0;
                    while k < list.len() {
                        let Some(c0) = num(&list[k]) else { break };
                        match list.get(k + 1).map(deref) {
                            Some(Object::Array(ws)) => {
                                for (j, w) in ws.iter().enumerate() {
                                    if let Some(w) = num(w) {
                                        info.widths.insert(c0 as u32 + j as u32, w);
                                    }
                                }
                                k += 2;
                            }
                            Some(o) => {
                                let (Some(c1), Some(w)) = (num(&o), list.get(k + 2).and_then(num)) else { break };
                                for c in c0 as u32..=(c1 as u32).min(c0 as u32 + 65535) {
                                    info.widths.insert(c, w);
                                }
                                k += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
            return info;
        }
        if sub == b"Type3" {
            if let Some(m) = d.get(b"FontMatrix").ok().map(deref).and_then(|a| a.as_array().ok().and_then(|a| a.first().and_then(num))) {
                info.scale = m;
            }
        }
        let first = d.get(b"FirstChar").ok().and_then(num).unwrap_or(0.0) as u32;
        if let Some(ws) = d.get(b"Widths").ok().map(deref).and_then(|a| a.as_array().ok().cloned()) {
            for (j, w) in ws.iter().enumerate() {
                if let Some(w) = num(w) {
                    info.widths.insert(first + j as u32, w);
                }
            }
        }
        let missing = d.get(b"FontDescriptor").ok().map(deref).and_then(|fd| fd.as_dict().ok().and_then(|fd| fd.get(b"MissingWidth").ok().and_then(num)));
        let base = d.get(b"BaseFont").and_then(Object::as_name).map(crate::pdfdoc::name_str).unwrap_or_default();
        if info.widths.is_empty() {
            // Una de las 14 de siempre sin anchos: Courier es fija; las demás, como Helvetica.
            if base.contains("Courier") {
                info.default = 600.0;
            } else {
                for c in 32u32..256 {
                    let w = crate::pdfdoc::width(&char::from_u32(c).map(String::from).unwrap_or_default());
                    info.widths.insert(c, w);
                }
            }
        }
        if let Some(m) = missing {
            info.default = m;
        }
        info
    }

    fn width(&self, code: u32) -> f64 {
        self.widths.get(&code).copied().unwrap_or(self.default) * self.scale
    }
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    font: Option<Rc<FontInfo>>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
}

/// Las zonas en el espacio del PDF: [x0, y0, x1, y1].
type Areas = [[f64; 4]];

fn hits(areas: &Areas, b: [f64; 4]) -> bool {
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let area = ((b[2] - b[0]) * (b[3] - b[1])).max(1e-9);
    areas.iter().any(|a| {
        if cx >= a[0] && cx <= a[2] && cy >= a[1] && cy <= a[3] {
            return true;
        }
        let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
        let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
        w * h / area > 0.5
    })
}

fn bbox(m: &M, pts: &[(f64, f64)]) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in pts {
        let (a, c) = apply(m, *x, *y);
        b = [b[0].min(a), b[1].min(c), b[2].max(a), b[3].max(c)];
    }
    b
}

fn overlaps(areas: &Areas, b: [f64; 4]) -> bool {
    areas.iter().any(|a| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
}

fn real(x: f64) -> Object {
    Object::Real(x as _)
}

fn nums(ops: &[Object]) -> Vec<f64> {
    ops.iter().filter_map(|o| o.as_float_f64().ok()).collect()
}

struct Redactor<'a> {
    doc: &'a mut Document,
    areas: Vec<[f64; 4]>,
    removed: Removed,
    fonts: HashMap<ObjectId, Rc<FontInfo>>,
}

impl Redactor<'_> {
    fn font(&mut self, res: &Dictionary, name: &[u8]) -> Option<Rc<FontInfo>> {
        let fonts = res.get(b"Font").ok().map(|f| crate::pdfdoc::deref(self.doc, f).clone())?;
        let o = fonts.as_dict().ok()?.get(name).ok()?.clone();
        if let Ok(id) = o.as_reference() {
            if let Some(f) = self.fonts.get(&id) {
                return Some(f.clone());
            }
            let d = self.doc.get_dictionary(id).ok()?.clone();
            let f = Rc::new(FontInfo::read(self.doc, &d));
            self.fonts.insert(id, f.clone());
            return Some(f);
        }
        Some(Rc::new(FontInfo::read(self.doc, o.as_dict().ok()?)))
    }

    /// Lo que dibuja `content` con sus recursos `res`, sin lo que cae en las
    /// zonas. Devuelve lo nuevo (si ha cambiado algo) y los recursos que
    /// hay que cambiar (XObject → otro objeto).
    fn run(&mut self, content: &[u8], res: &mut Dictionary, ctm0: M, depth: usize) -> Result<Option<Vec<u8>>, String> {
        let ops = Content::decode(content).map_err(|e| format!("no se pudo leer lo que dibuja la página: {e}"))?.operations;
        let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
        let mut changed = false;
        let mut gs = Gs { ctm: ctm0, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0 };
        let mut stack: Vec<Gs> = Vec::new();
        let (mut tm, mut tlm): (M, M) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let xobjects = res.get(b"XObject").ok().map(|x| crate::pdfdoc::deref(self.doc, x).clone()).and_then(|x| x.as_dict().ok().cloned()).unwrap_or_default();
        let mut new_xobjects: Vec<(Vec<u8>, Option<ObjectId>)> = Vec::new();
        for op in ops {
            let n = nums(&op.operands);
            match op.operator.as_str() {
                "q" => stack.push(gs.clone()),
                "Q" => {
                    if let Some(g) = stack.pop() {
                        gs = g;
                    }
                }
                "cm" if n.len() == 6 => gs.ctm = mul(&[n[0], n[1], n[2], n[3], n[4], n[5]], &gs.ctm),
                "BT" => {
                    tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                    tlm = tm;
                }
                "Tf" => {
                    if let Some(Object::Name(fname)) = op.operands.first() {
                        gs.font = self.font(res, fname);
                    }
                    gs.size = n.last().copied().unwrap_or(gs.size);
                }
                "Tc" if !n.is_empty() => gs.tc = n[0],
                "Tw" if !n.is_empty() => gs.tw = n[0],
                "Tz" if !n.is_empty() => gs.th = n[0] / 100.0,
                "TL" if !n.is_empty() => gs.tl = n[0],
                "Ts" if !n.is_empty() => gs.rise = n[0],
                "Td" | "TD" if n.len() == 2 => {
                    if op.operator == "TD" {
                        gs.tl = -n[1];
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, n[0], n[1]], &tlm);
                    tm = tlm;
                }
                "Tm" if n.len() == 6 => {
                    tlm = [n[0], n[1], n[2], n[3], n[4], n[5]];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.tl], &tlm);
                    tm = tlm;
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if op.operator == "'" || op.operator == "\"" {
                        if op.operator == "\"" && n.len() >= 2 {
                            gs.tw = n[0];
                            gs.tc = n[1];
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.tl], &tlm);
                        tm = tlm;
                    }
                    let items: Vec<Object> = match op.operator.as_str() {
                        "TJ" => op.operands.first().and_then(|a| a.as_array().ok()).cloned().unwrap_or_default(),
                        _ => op.operands.last().cloned().into_iter().collect(),
                    };
                    let (new_items, any) = self.show(&items, &gs, &mut tm);
                    if any {
                        changed = true;
                        // Lo de «'» y «"» (pasar de línea, espacios) se hace aparte.
                        if op.operator == "\"" && n.len() >= 2 {
                            out.push(Operation::new("Tw", vec![real(n[0])]));
                            out.push(Operation::new("Tc", vec![real(n[1])]));
                        }
                        if op.operator == "'" || op.operator == "\"" {
                            out.push(Operation::new("T*", vec![]));
                        }
                        out.push(Operation::new("TJ", vec![Object::Array(new_items)]));
                        continue;
                    }
                }
                "Do" => {
                    if let Some(Object::Name(xname)) = op.operands.first() {
                        let Some(xref) = xobjects.get(xname).ok().cloned() else {
                            out.push(op);
                            continue;
                        };
                        let xid = xref.as_reference().ok();
                        let Some(Object::Stream(st)) = xid.and_then(|id| self.doc.get_object(id).ok()).cloned().or_else(|| matches!(xref, Object::Stream(_)).then(|| xref.clone())) else {
                            out.push(op);
                            continue;
                        };
                        let sub = st.dict.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"").to_vec();
                        if sub == b"Image" {
                            let b = bbox(&gs.ctm, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
                            if overlaps(&self.areas, b) {
                                changed = true;
                                self.removed.images += 1;
                                match self.mask_image(&st, &gs.ctm) {
                                    Some(new) => {
                                        let id = self.doc.add_object(Object::Stream(new));
                                        new_xobjects.push((xname.clone(), Some(id)));
                                    }
                                    // No se puede abrir: fuera entera.
                                    None => continue,
                                }
                            }
                        } else if sub == b"Form" && depth < 4 {
                            let m = st.dict.get(b"Matrix").ok().and_then(|a| a.as_array().ok()).map(|a| nums(a)).filter(|v| v.len() == 6).map(|v| [v[0], v[1], v[2], v[3], v[4], v[5]]).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                            let ctm = mul(&m, &gs.ctm);
                            let bb = st.dict.get(b"BBox").ok().and_then(|a| a.as_array().ok()).map(|a| nums(a)).filter(|v| v.len() == 4);
                            let inside = bb.map(|v| overlaps(&self.areas, bbox(&ctm, &[(v[0], v[1]), (v[2], v[1]), (v[0], v[3]), (v[2], v[3])]))).unwrap_or(true);
                            if inside {
                                let data = st.decompressed_content().unwrap_or_else(|_| st.content.clone());
                                let mut fres = st.dict.get(b"Resources").ok().map(|r| crate::pdfdoc::deref(self.doc, r).clone()).and_then(|r| r.as_dict().ok().cloned()).unwrap_or_else(|| res.clone());
                                if let Some(new) = self.run(&data, &mut fres, ctm, depth + 1)? {
                                    changed = true;
                                    let mut d = st.dict.clone();
                                    d.remove(b"Filter");
                                    d.remove(b"DecodeParms");
                                    d.remove(b"Length");
                                    d.set("Resources", Object::Dictionary(fres));
                                    let mut s = Stream::new(d, new);
                                    let _ = s.compress();
                                    let id = self.doc.add_object(Object::Stream(s));
                                    new_xobjects.push((xname.clone(), Some(id)));
                                }
                            }
                        }
                    }
                }
                "BI" => {
                    // Una imagen metida en lo que se dibuja: si cae en la zona, fuera.
                    let b = bbox(&gs.ctm, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
                    if overlaps(&self.areas, b) {
                        changed = true;
                        self.removed.images += 1;
                        continue;
                    }
                }
                _ => {}
            }
            out.push(op);
        }
        if !new_xobjects.is_empty() {
            let mut xo = xobjects;
            for (k, v) in new_xobjects {
                if let Some(id) = v {
                    xo.set(k, Object::Reference(id));
                }
            }
            res.set("XObject", Object::Dictionary(xo));
        }
        if !changed {
            return Ok(None);
        }
        Content { operations: out }.encode().map(Some).map_err(|e| e.to_string())
    }

    /// Las letras de un Tj/TJ: lo que queda (con huecos donde estaban las
    /// que se quitan) y si se ha quitado alguna. Mueve la matriz del texto.
    fn show(&mut self, items: &[Object], gs: &Gs, tm: &mut M) -> (Vec<Object>, bool) {
        let mut out: Vec<Object> = Vec::new();
        let mut cur: Vec<u8> = Vec::new();
        let mut any = false;
        let Some(font) = gs.font.clone() else {
            return (items.to_vec(), false);
        };
        let flush = |cur: &mut Vec<u8>, out: &mut Vec<Object>| {
            if !cur.is_empty() {
                out.push(Object::String(std::mem::take(cur), StringFormat::Hexadecimal));
            }
        };
        for it in items {
            match it {
                Object::String(bytes, _) => {
                    let step = if font.two_byte { 2 } else { 1 };
                    for chunk in bytes.chunks(step) {
                        let code = chunk.iter().fold(0u32, |a, b| (a << 8) | *b as u32);
                        let w0 = font.width(code);
                        let trm = mul(&[gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise], &mul(tm, &gs.ctm));
                        let b = bbox(&trm, &[(0.0, -0.2), (w0, -0.2), (0.0, 0.8), (w0, 0.8)]);
                        let space = if step == 1 && code == 32 { gs.tw } else { 0.0 };
                        let tx = (w0 * gs.size + gs.tc + space) * gs.th;
                        if gs.size.abs() > 1e-9 && hits(&self.areas, b) {
                            flush(&mut cur, &mut out);
                            // El hueco de la letra quitada, para que las demás no se muevan.
                            out.push(real(-(w0 * gs.size + gs.tc + space) / gs.size * 1000.0));
                            self.removed.glyphs += 1;
                            any = true;
                        } else {
                            cur.extend_from_slice(chunk);
                        }
                        *tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], tm);
                    }
                }
                o => {
                    if let Ok(adj) = o.as_float_f64() {
                        flush(&mut cur, &mut out);
                        out.push(o.clone());
                        *tm = mul(&[1.0, 0.0, 0.0, 1.0, -adj / 1000.0 * gs.size * gs.th, 0.0], tm);
                    }
                }
            }
        }
        flush(&mut cur, &mut out);
        (out, any)
    }

    /// La imagen con lo de las zonas en negro (o nada, si no se sabe abrir).
    fn mask_image(&self, st: &Stream, ctm: &M) -> Option<Stream> {
        let d = &st.dict;
        let w = d.get(b"Width").ok()?.as_i64().ok()? as usize;
        let h = d.get(b"Height").ok()?.as_i64().ok()? as usize;
        if w == 0 || h == 0 || d.get(b"ImageMask").and_then(Object::as_bool).unwrap_or(false) {
            return None;
        }
        // Las zonas, en píxeles de la imagen (la imagen va de 0 a 1, de abajo arriba).
        let inv = invert(ctm);
        let rects: Vec<(usize, usize, usize, usize)> = self
            .areas
            .iter()
            .map(|a| {
                let b = bbox(&inv, &[(a[0], a[1]), (a[2], a[1]), (a[0], a[3]), (a[2], a[3])]);
                let x0 = (b[0].clamp(0.0, 1.0) * w as f64).floor() as usize;
                let x1 = (b[2].clamp(0.0, 1.0) * w as f64).ceil() as usize;
                let y0 = ((1.0 - b[3].clamp(0.0, 1.0)) * h as f64).floor() as usize;
                let y1 = ((1.0 - b[1].clamp(0.0, 1.0)) * h as f64).ceil() as usize;
                (x0, y0, x1.min(w), y1.min(h))
            })
            .filter(|r| r.2 > r.0 && r.3 > r.1)
            .collect();
        let filters: Vec<Vec<u8>> = match d.get(b"Filter") {
            Ok(Object::Name(n)) => vec![n.clone()],
            Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_name().ok().map(|n| n.to_vec())).collect(),
            _ => vec![],
        };
        if filters.as_slice() == [b"DCTDecode".to_vec()] {
            let img = image::load_from_memory_with_format(&st.content, image::ImageFormat::Jpeg).ok()?;
            let mut rgb = img.to_rgb8();
            for (x0, y0, x1, y1) in &rects {
                for y in *y0..*y1 {
                    for x in *x0..*x1 {
                        if (x as u32) < rgb.width() && (y as u32) < rgb.height() {
                            rgb.put_pixel(x as u32, y as u32, image::Rgb([0, 0, 0]));
                        }
                    }
                }
            }
            let mut jpg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 90).encode_image(&rgb).ok()?;
            let mut nd = d.clone();
            nd.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            nd.set("BitsPerComponent", Object::Integer(8));
            nd.set("Width", Object::Integer(rgb.width() as i64));
            nd.set("Height", Object::Integer(rgb.height() as i64));
            nd.remove(b"Decode");
            nd.remove(b"DecodeParms");
            nd.remove(b"Length");
            return Some(Stream::new(nd, jpg).with_compression(false));
        }
        if !(filters.is_empty() || filters.as_slice() == [b"FlateDecode".to_vec()]) || d.get(b"BitsPerComponent").ok().and_then(|b| b.as_i64().ok()) != Some(8) {
            return None;
        }
        let cs = d.get(b"ColorSpace").ok().map(|c| crate::pdfdoc::deref(self.doc, c).clone());
        let comps = match &cs {
            Some(Object::Name(n)) if n == b"DeviceGray" || n == b"CalGray" => 1,
            Some(Object::Name(n)) if n == b"DeviceRGB" || n == b"CalRGB" => 3,
            Some(Object::Name(n)) if n == b"DeviceCMYK" => 4,
            Some(Object::Array(a)) if a.first().and_then(|o| o.as_name().ok()) == Some(b"ICCBased") => {
                let icc = a.get(1).map(|o| crate::pdfdoc::deref(self.doc, o).clone());
                match icc {
                    Some(Object::Stream(s)) => s.dict.get(b"N").ok().and_then(|n| n.as_i64().ok()).unwrap_or(3) as usize,
                    _ => 3,
                }
            }
            _ => return None,
        };
        let mut data = if filters.is_empty() { st.content.clone() } else { st.decompressed_content().ok()? };
        if data.len() < w * h * comps {
            return None;
        }
        let black: Vec<u8> = if comps == 4 { vec![0, 0, 0, 255] } else { vec![0; comps] };
        for (x0, y0, x1, y1) in &rects {
            for y in *y0..*y1 {
                for x in *x0..*x1 {
                    let i = (y * w + x) * comps;
                    data[i..i + comps].copy_from_slice(&black);
                }
            }
        }
        let mut nd = d.clone();
        nd.remove(b"Filter");
        nd.remove(b"DecodeParms");
        nd.remove(b"Length");
        let mut s = Stream::new(nd, data);
        let _ = s.compress();
        Some(s)
    }
}

/// Borra lo que hay en las zonas `areas` de la página `page` (desde 1; las
/// zonas como se ve la página, y hacia abajo) y, con `fill`, las tapa de
/// ese color.
pub fn redact(doc: &mut Document, page: usize, areas: &[[f64; 4]], fill: Option<[f32; 3]>) -> Result<Removed, String> {
    let pid = *pages(doc).get(page.wrapping_sub(1)).ok_or("no existe la página")?;
    let fr = Frame::of(doc, pid);
    let pdf_areas: Vec<[f64; 4]> = areas.iter().map(|a| fr.rect(*a)).collect();
    let content = doc.get_page_content(pid);
    // Los recursos de la página (los suyos o heredados), en una copia suya.
    let mut res = page_resources(doc, pid);
    let mut r = Redactor { doc, areas: pdf_areas.clone(), removed: Removed::default(), fonts: HashMap::new() };
    let new = r.run(&content, &mut res, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0)?;
    let mut removed = r.removed;
    if let Some(new) = new {
        doc.change_page_content(pid, new).map_err(|e| e.to_string())?;
        doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Resources", Object::Dictionary(res));
    }
    // Las anotaciones y campos de encima, fuera.
    let annots: Vec<ObjectId> = doc.get_dictionary(pid).ok().and_then(|d| d.get(b"Annots").ok()).map(|a| crate::pdfdoc::deref(doc, a).clone()).and_then(|a| a.as_array().ok().cloned()).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default();
    let mut keep = Vec::new();
    for id in annots {
        let gone = doc.get_dictionary(id).ok().and_then(|d| crate::pdfdoc::rect(doc, d)).is_some_and(|b| overlaps(&pdf_areas, b));
        if gone {
            removed.annots += 1;
        } else {
            keep.push(Object::Reference(id));
        }
    }
    if removed.annots > 0 {
        doc.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(keep));
    }
    if let Some(c) = fill {
        let mut ops = format!("q {} {} {} rg\n", c[0], c[1], c[2]);
        for a in &pdf_areas {
            ops.push_str(&format!("{} {} {} {} re f\n", crate::pdfdoc::f(a[0]), crate::pdfdoc::f(a[1]), crate::pdfdoc::f(a[2] - a[0]), crate::pdfdoc::f(a[3] - a[1])));
        }
        ops.push('Q');
        crate::pdfdoc::wrap_contents(doc, pid, ops.into_bytes())?;
    }
    Ok(removed)
}

fn page_resources(doc: &Document, pid: ObjectId) -> Dictionary {
    let mut id = Some(pid);
    for _ in 0..40 {
        let Some(d) = id.and_then(|i| doc.get_dictionary(i).ok()) else { break };
        if let Ok(r) = d.get(b"Resources") {
            return crate::pdfdoc::deref(doc, r).as_dict().cloned().unwrap_or_default();
        }
        id = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
    }
    Dictionary::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tachar_quita_las_letras_de_debajo() {
        let dir = std::env::temp_dir().join(format!("cid-redact-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut d = Document::load_mem(&crate::pdfdoc::tests::sample()).unwrap();
        // La línea «Nombre:» de la página 1 (50, 750 en el PDF): en la pantalla, arriba.
        let src = dir.join("a.pdf");
        crate::pdfops::write(&mut d, &src).unwrap();
        let (_, _, words) = crate::pdf::page_words(&src, 1).unwrap();
        let w = &words.iter().find(|w| w.1 == "Nombre:").unwrap().0;
        // Solo la primera mitad de la palabra.
        let half = [w.left() as f64 - 1.0, w.top() as f64, (w.left() + w.width() * 0.45) as f64, w.bottom() as f64];
        let r = redact(&mut d, 1, &[half], Some([0.0, 0.0, 0.0])).unwrap();
        assert!(r.glyphs >= 2 && r.glyphs <= 4, "{r:?}");
        let out = dir.join("b.pdf");
        crate::pdfops::write(&mut d, &out).unwrap();
        let (_, _, after) = crate::pdf::page_words(&out, 1).unwrap();
        let rest = after.iter().find(|x| x.1.ends_with("re:")).expect("lo de al lado se queda");
        assert!(!after.iter().any(|x| x.1.starts_with("Nom")), "{after:?}");
        // Y en su sitio.
        assert!((rest.0.right() - w.right()).abs() < 0.5, "{:?} {:?}", rest.0, w);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
