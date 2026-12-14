//! Firmar un PDF con un certificado (la firma electrónica de verdad, la que
//! vale ante la Administración) y comprobar las firmas que ya tiene.
//!
//! La firma es PAdES básica (ETSI.CAdES.detached): un CMS con el resumen
//! SHA-256 del PDF, el certificado y su cadena. Se añade al final del
//! fichero (una actualización incremental), así que las firmas de antes
//! siguen valiendo. El certificado puede ser un .p12 / .pfx (el de la FNMT
//! exportado del navegador) o una tarjeta con PKCS#11 (el DNIe, con OpenSC).
//!
//! El CMS se escribe y se lee a mano, con lo justo de DER.

use crate::pdfops::{pages, pdf_date, show_date, Frame};
use lopdf::{dictionary, Dictionary, Document, IncrementalDocument, Object, ObjectId, StringFormat};
use sha2::Digest;
use std::path::{Path, PathBuf};

// ---- DER, lo justo ------------------------------------------------------------------------

fn der_len(n: usize) -> Vec<u8> {
    if n < 128 {
        return vec![n as u8];
    }
    let b: Vec<u8> = n.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
    let mut out = vec![0x80 | b.len() as u8];
    out.extend(b);
    out
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(der_len(body.len()));
    out.extend_from_slice(body);
    out
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

/// Un SET OF en DER: los elementos ordenados.
fn set(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut p = parts.to_vec();
    p.sort();
    tlv(0x31, &p.concat())
}

fn oid(dotted: &str) -> Vec<u8> {
    let n: Vec<u64> = dotted.split('.').filter_map(|x| x.parse().ok()).collect();
    let mut body = vec![(n[0] * 40 + n[1]) as u8];
    for v in &n[2..] {
        let mut chunk = vec![(v & 0x7f) as u8];
        let mut x = v >> 7;
        while x > 0 {
            chunk.push(0x80 | (x & 0x7f) as u8);
            x >>= 7;
        }
        chunk.reverse();
        body.extend(chunk);
    }
    tlv(0x06, &body)
}

fn int(n: u8) -> Vec<u8> {
    tlv(0x02, &[n])
}

const OID_DATA: &str = "1.2.840.113549.1.7.1";
const OID_SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
const OID_CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
const OID_MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const OID_SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
const OID_SIGNING_CERT_V2: &str = "1.2.840.113549.1.9.16.2.47";
const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";
const OID_RSA: &str = "1.2.840.113549.1.1.1";

/// Un elemento DER: su etiqueta, su contenido y él entero.
#[derive(Clone, Copy, Debug)]
struct Tlv<'a> {
    tag: u8,
    body: &'a [u8],
    raw: &'a [u8],
}

fn read_tlv(b: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *b.first()?;
    let l0 = *b.get(1)? as usize;
    let (len, hl) = if l0 < 0x80 {
        (l0, 2)
    } else {
        let k = l0 & 0x7f;
        if k == 0 || k > 4 {
            return None;
        }
        let mut n = 0usize;
        for i in 0..k {
            n = (n << 8) | *b.get(2 + i)? as usize;
        }
        (n, 2 + k)
    };
    let end = hl.checked_add(len)?;
    if end > b.len() {
        return None;
    }
    Some((Tlv { tag, body: &b[hl..end], raw: &b[..end] }, &b[end..]))
}

fn kids(b: &[u8]) -> Vec<Tlv<'_>> {
    let mut out = Vec::new();
    let mut rest = b;
    while let Some((t, r)) = read_tlv(rest) {
        out.push(t);
        rest = r;
    }
    out
}

fn oid_str(body: &[u8]) -> String {
    let Some(first) = body.first() else { return String::new() };
    let mut parts = vec![(first / 40) as u64, (first % 40) as u64];
    let mut v = 0u64;
    for b in &body[1..] {
        v = (v << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            parts.push(v);
            v = 0;
        }
    }
    parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(".")
}

/// Un texto de un certificado (UTF8String, PrintableString, BMPString…).
fn der_text(t: &Tlv) -> String {
    match t.tag {
        0x1e => String::from_utf16_lossy(&t.body.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>()),
        0x14 => t.body.iter().map(|b| *b as char).collect(),
        _ => String::from_utf8_lossy(t.body).into_owned(),
    }
}

/// Lo que dice un nombre X.509: (OID, valor) de cada parte.
fn name_parts(name: &Tlv) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for rdn in kids(name.body) {
        for atv in kids(rdn.body) {
            let k = kids(atv.body);
            if k.len() >= 2 {
                out.push((oid_str(k[0].body), der_text(&k[1])));
            }
        }
    }
    out
}

/// Lo que se enseña de un nombre: el CN (o la organización).
fn common_name(parts: &[(String, String)]) -> String {
    let get = |o: &str| parts.iter().find(|(k, _)| k == o).map(|(_, v)| v.clone());
    get("2.5.4.3").or_else(|| get("2.5.4.10")).unwrap_or_else(|| parts.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(", "))
}

/// Lo que hace falta de un certificado.
#[derive(Clone, Debug)]
pub struct CertInfo {
    pub der: Vec<u8>,
    pub subject: String,
    pub issuer: String,
    issuer_raw: Vec<u8>,
    subject_raw: Vec<u8>,
    serial_raw: Vec<u8>,
    spki: Vec<u8>,
    /// Hasta cuándo vale (AAAAMMDD).
    pub not_after: String,
}

fn der_time(t: &Tlv) -> String {
    let s = String::from_utf8_lossy(t.body);
    match t.tag {
        // UTCTime: AAMMDD…
        0x17 if s.len() >= 6 => {
            let yy: u32 = s[0..2].parse().unwrap_or(0);
            format!("{}{}", if yy >= 50 { 1900 + yy } else { 2000 + yy }, &s[2..6])
        }
        _ if s.len() >= 8 => s[0..8].to_string(),
        _ => String::new(),
    }
}

pub fn cert_info(der: &[u8]) -> Option<CertInfo> {
    let (cert, _) = read_tlv(der)?;
    let tbs = *kids(cert.body).first()?;
    let mut k = kids(tbs.body);
    if k.first()?.tag == 0xa0 {
        k.remove(0);
    }
    let (serial, issuer, validity, subject, spki) = (k.first()?, k.get(2)?, k.get(3)?, k.get(4)?, k.get(5)?);
    let v = kids(validity.body);
    Some(CertInfo {
        der: der[..cert.raw.len()].to_vec(),
        subject: common_name(&name_parts(subject)),
        issuer: common_name(&name_parts(issuer)),
        issuer_raw: issuer.raw.to_vec(),
        subject_raw: subject.raw.to_vec(),
        serial_raw: serial.raw.to_vec(),
        spki: spki.raw.to_vec(),
        not_after: v.get(1).map(der_time).unwrap_or_default(),
    })
}

/// El certificado de firma de una cadena: el que no ha firmado a ningún otro.
fn leaf(chain: &[CertInfo]) -> Option<&CertInfo> {
    chain.iter().find(|c| !chain.iter().any(|o| o.issuer_raw == c.subject_raw && o.subject_raw != c.subject_raw)).or(chain.first())
}

// ---- con qué se firma -------------------------------------------------------------------

/// El certificado con el que firmar.
#[derive(Clone, Debug)]
pub enum Cert {
    /// Un .p12 / .pfx y su contraseña.
    File(PathBuf, String),
    /// Una tarjeta (PKCS#11): la biblioteca y el PIN.
    Card(PathBuf, String),
}

/// La biblioteca de PKCS#11 de OpenSC, si está (para el DNIe y otras tarjetas).
pub fn card_module() -> Option<PathBuf> {
    let list: &[&str] = if cfg!(windows) {
        &["C:\\Windows\\System32\\opensc-pkcs11.dll", "C:\\Program Files\\OpenSC Project\\OpenSC\\pkcs11\\opensc-pkcs11.dll"]
    } else if cfg!(target_os = "macos") {
        &["/Library/OpenSC/lib/opensc-pkcs11.so", "/usr/local/lib/opensc-pkcs11.so"]
    } else {
        &["/usr/lib/opensc-pkcs11.so", "/usr/lib/pkcs11/opensc-pkcs11.so", "/usr/lib/x86_64-linux-gnu/opensc-pkcs11.so", "/usr/lib64/opensc-pkcs11.so", "/usr/lib/libpkcs11-dnie.so"]
    };
    list.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Lo que firma: la cadena de certificados y cómo firmar un resumen.
trait Signer {
    fn chain(&self) -> &[CertInfo];
    /// Firma RSA PKCS#1 v1.5 de un DigestInfo (ya con su prefijo).
    fn sign(&mut self, digest_info: &[u8]) -> Result<Vec<u8>, String>;
}

struct FileSigner {
    key: rsa::PrivateKey,
    chain: Vec<CertInfo>,
}

impl Signer for FileSigner {
    fn chain(&self) -> &[CertInfo] {
        &self.chain
    }
    fn sign(&mut self, digest_info: &[u8]) -> Result<Vec<u8>, String> {
        self.key.sign(rsa::Pkcs1v15Sign::new_unprefixed(), digest_info).map_err(|e| e.to_string())
    }
}

fn open_file(path: &Path, password: &str) -> Result<FileSigner, String> {
    use rsa::pkcs8::DecodePrivateKey;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let ks = p12_keystore::KeyStore::from_pkcs12(&data, password, p12_keystore::Pkcs12ImportPolicy::Relaxed).map_err(|e| {
        let s = e.to_string();
        if s.to_lowercase().contains("mac") || s.to_lowercase().contains("password") || s.to_lowercase().contains("decrypt") {
            crate::i18n::tr("La contraseña del certificado no es esa").into_owned()
        } else {
            s
        }
    })?;
    let (_, kc) = ks.private_key_chain().ok_or_else(|| crate::i18n::tr("El fichero no tiene una clave privada").into_owned())?;
    let key = rsa::PrivateKey::from_pkcs8_der(kc.key().as_der()).map_err(|_| crate::i18n::tr("Solo se pueden usar certificados RSA (como los de la FNMT y el DNIe)").into_owned())?;
    let chain: Vec<CertInfo> = kc.certs().iter().filter_map(|c| cert_info(c.as_der())).collect();
    if chain.is_empty() {
        return Err(crate::i18n::tr("El fichero no tiene el certificado").into_owned());
    }
    Ok(FileSigner { key, chain })
}

struct CardSigner {
    session: cryptoki::session::Session,
    key: cryptoki::object::ObjectHandle,
    chain: Vec<CertInfo>,
    // La biblioteca tiene que vivir mientras se usa la sesión.
    _ctx: cryptoki::context::Pkcs11,
}

impl Signer for CardSigner {
    fn chain(&self) -> &[CertInfo] {
        &self.chain
    }
    fn sign(&mut self, digest_info: &[u8]) -> Result<Vec<u8>, String> {
        self.session.sign(&cryptoki::mechanism::Mechanism::RsaPkcs, self.key, digest_info).map_err(|e| e.to_string())
    }
}

fn open_card(module: &Path, pin: &str) -> Result<CardSigner, String> {
    use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
    use cryptoki::object::{Attribute, AttributeType, ObjectClass};
    use cryptoki::session::UserType;
    let ctx = Pkcs11::new(module).map_err(|e| e.to_string())?;
    ctx.initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK)).map_err(|e| e.to_string())?;
    let slot = *ctx.get_slots_with_token().map_err(|e| e.to_string())?.first().ok_or_else(|| crate::i18n::tr("No hay ninguna tarjeta en el lector").into_owned())?;
    let session = ctx.open_ro_session(slot).map_err(|e| e.to_string())?;
    session.login(UserType::User, Some(&cryptoki::types::AuthPin::from(pin.to_string()))).map_err(|e| format!("{}: {e}", crate::i18n::tr("El PIN no vale")))?;
    // Los certificados de la tarjeta: el de firma (en el DNIe, «CertFirmaDigital»).
    let mut certs: Vec<(Vec<u8>, String, CertInfo)> = Vec::new();
    for h in session.find_objects(&[Attribute::Class(ObjectClass::CERTIFICATE)]).map_err(|e| e.to_string())? {
        let attrs = session.get_attributes(h, &[AttributeType::Value, AttributeType::Id, AttributeType::Label]).map_err(|e| e.to_string())?;
        let (mut value, mut id, mut label) = (None, Vec::new(), String::new());
        for a in attrs {
            match a {
                Attribute::Value(v) => value = Some(v),
                Attribute::Id(i) => id = i,
                Attribute::Label(l) => label = String::from_utf8_lossy(&l).into_owned(),
                _ => {}
            }
        }
        if let Some(info) = value.as_deref().and_then(cert_info) {
            certs.push((id, label, info));
        }
    }
    let pick = certs.iter().position(|(_, l, _)| l.to_lowercase().contains("firma")).or_else(|| certs.iter().position(|(_, l, _)| !l.to_lowercase().contains("autentica"))).ok_or_else(|| crate::i18n::tr("La tarjeta no tiene certificados").into_owned())?;
    let (id, _, info) = certs.remove(pick);
    let key = *session
        .find_objects(&[Attribute::Class(ObjectClass::PRIVATE_KEY), Attribute::Id(id)])
        .map_err(|e| e.to_string())?
        .first()
        .ok_or_else(|| crate::i18n::tr("La tarjeta no tiene la clave de ese certificado").into_owned())?;
    let others: Vec<CertInfo> = certs.into_iter().map(|c| c.2).filter(|c| c.subject_raw != info.subject_raw).collect();
    let mut chain = vec![info];
    chain.extend(others);
    Ok(CardSigner { session, key, chain, _ctx: ctx })
}

fn open_signer(cert: &Cert) -> Result<Box<dyn Signer>, String> {
    match cert {
        Cert::File(p, pw) => Ok(Box::new(open_file(p, pw)?)),
        Cert::Card(m, pin) => Ok(Box::new(open_card(m, pin)?)),
    }
}

/// A nombre de quién está un certificado (para enseñarlo antes de firmar).
pub fn who(cert: &Cert) -> Result<String, String> {
    let s = open_signer(cert)?;
    Ok(leaf(s.chain()).map(|c| c.subject.clone()).unwrap_or_default())
}

// ---- el CMS -------------------------------------------------------------------------

const SHA256_PREFIX: [u8; 19] = [0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];

/// El CMS de una firma PAdES del resumen `hash` (SHA-256).
fn build_cms(signer: &mut dyn Signer, hash: &[u8]) -> Result<Vec<u8>, String> {
    let chain = signer.chain().to_vec();
    let me = leaf(&chain).ok_or("sin certificado")?.clone();
    let sha = seq(&[&oid(OID_SHA256)]);
    let cert_hash = sha2::Sha256::digest(&me.der);
    let issuer_serial = seq(&[&seq(&[&tlv(0xa4, &me.issuer_raw)]), &me.serial_raw]);
    let ess = seq(&[&seq(&[&seq(&[&tlv(0x04, &cert_hash), &issuer_serial])])]);
    let attrs = vec![
        seq(&[&oid(OID_CONTENT_TYPE), &set(&[oid(OID_DATA)])]),
        seq(&[&oid(OID_MESSAGE_DIGEST), &set(&[tlv(0x04, hash)])]),
        seq(&[&oid(OID_SIGNING_CERT_V2), &set(&[ess])]),
    ];
    let signed = set(&attrs);
    let mut di = SHA256_PREFIX.to_vec();
    di.extend(sha2::Sha256::digest(&signed));
    let sig = signer.sign(&di)?;
    // En la firma, los atributos van como [0] en vez de SET.
    let mut attrs_ctx = signed.clone();
    attrs_ctx[0] = 0xa0;
    let signer_info = seq(&[&int(1), &seq(&[&me.issuer_raw, &me.serial_raw]), &sha, &attrs_ctx, &seq(&[&oid(OID_RSA), &[0x05, 0x00]]), &tlv(0x04, &sig)]);
    let certs: Vec<u8> = chain.iter().flat_map(|c| c.der.clone()).collect();
    let signed_data = seq(&[&int(1), &set(&[sha.clone()]), &seq(&[&oid(OID_DATA)]), &tlv(0xa0, &certs), &set(&[signer_info])]);
    Ok(seq(&[&oid(OID_SIGNED_DATA), &tlv(0xa0, &signed_data)]))
}

// ---- firmar el PDF -----------------------------------------------------------------------

/// Cómo se firma.
#[derive(Clone, Debug, Default)]
pub struct SignOpts {
    pub reason: String,
    pub location: String,
    pub contact: String,
    /// Que se vea: la página (desde 1) y el sitio (como se ve, y hacia abajo).
    pub visible: Option<(usize, [f64; 4])>,
    /// Un hueco de firma que ya tiene el PDF (su campo): ahí va.
    pub field: Option<ObjectId>,
    /// La imagen de la firma, para ponerla al lado del texto.
    pub image: Option<PathBuf>,
}

const BYTE_RANGE_HOLE: i64 = 9_999_999_999;

/// Firma `input` y deja el resultado en `output`. Devuelve a nombre de quién.
pub fn sign_pdf(input: &Path, output: &Path, cert: &Cert, opts: &SignOpts) -> Result<String, String> {
    let mut signer = open_signer(cert)?;
    let who = leaf(signer.chain()).map(|c| c.subject.clone()).unwrap_or_default();
    let space = signer.chain().iter().map(|c| c.der.len()).sum::<usize>() + 6000;
    let bytes = std::fs::read(input).map_err(|e| e.to_string())?;
    let prev = Document::load_mem(&bytes).map_err(|e| e.to_string())?;
    let mut inc = IncrementalDocument::create_from(bytes, prev);
    let now = pdf_date();
    let mut v = lopdf::dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "ETSI.CAdES.detached",
        "ByteRange" => vec![Object::Integer(0), Object::Integer(BYTE_RANGE_HOLE), Object::Integer(BYTE_RANGE_HOLE), Object::Integer(BYTE_RANGE_HOLE)],
        "Contents" => Object::String(vec![0u8; space], StringFormat::Hexadecimal),
        "M" => Object::string_literal(now.clone()),
        "Name" => lopdf::text_string(&who),
    };
    for (k, s) in [("Reason", &opts.reason), ("Location", &opts.location), ("ContactInfo", &opts.contact)] {
        if !s.trim().is_empty() {
            v.set(k, lopdf::text_string(s));
        }
    }
    let vid = inc.new_document.add_object(v);
    let prev_doc = inc.get_prev_documents().clone();
    let all = pages(&prev_doc);
    // El hueco: el que ya había o uno nuevo (invisible o donde se ha dicho).
    let (wid, page) = match opts.field {
        Some(fid) => {
            inc.opt_clone_object_to_new_document(fid).map_err(|e| e.to_string())?;
            let d = inc.new_document.get_dictionary_mut(fid).map_err(|e| e.to_string())?;
            d.set("V", Object::Reference(vid));
            // El hueco puede ser el mismo campo o su primer hijo.
            let wid = match d.get(b"Kids").ok().and_then(|k| k.as_array().ok()).and_then(|k| k.first()).and_then(|k| k.as_reference().ok()) {
                Some(w) => w,
                None => fid,
            };
            let page = prev_doc.get_dictionary(wid).ok().and_then(|w| w.get(b"P").ok()).and_then(|p| p.as_reference().ok()).and_then(|p| all.iter().position(|x| *x == p)).map(|i| i + 1).or_else(|| {
                all.iter().position(|p| prev_doc.get_dictionary(*p).ok().and_then(|d| d.get(b"Annots").ok()).map(|a| crate::pdfdoc::deref(&prev_doc, a)).and_then(|a| a.as_array().ok()).is_some_and(|a| a.iter().any(|o| o.as_reference().ok() == Some(wid)))).map(|i| i + 1)
            });
            (wid, page.unwrap_or(1))
        }
        None => {
            let page = opts.visible.map(|v| v.0).unwrap_or(1).clamp(1, all.len().max(1));
            let pid = *all.get(page - 1).ok_or("el PDF no tiene páginas")?;
            let fr = Frame::of(&prev_doc, pid);
            let rect = opts.visible.map(|(_, r)| fr.rect(r)).unwrap_or([0.0; 4]);
            let n = count_sigs(&prev_doc) + 1;
            let w = inc.new_document.add_object(lopdf::dictionary! {
                "Type" => "Annot",
                "Subtype" => "Widget",
                "FT" => "Sig",
                "T" => lopdf::text_string(&format!("Firma{n}")),
                "F" => 132,
                "Rect" => rect.iter().map(|x| Object::Real(*x as _)).collect::<Vec<_>>(),
                "P" => pid,
                "V" => vid,
            });
            // En la página y en el formulario.
            add_to_page(&mut inc, pid, w)?;
            add_to_form(&mut inc, w)?;
            (w, page)
        }
    };
    set_sig_flags(&mut inc)?;
    // Lo que se ve de la firma.
    if opts.visible.is_some() || opts.field.is_some() {
        let pid = all[page.clamp(1, all.len()) - 1];
        let fr = Frame::of(&prev_doc, pid);
        let rect = inc.new_document.get_dictionary(wid).ok().and_then(|d| crate::pdfdoc::rect(&inc.new_document, d)).or_else(|| prev_doc.get_dictionary(wid).ok().and_then(|d| crate::pdfdoc::rect(&prev_doc, d)));
        if let Some(rect) = rect.filter(|r| r[2] - r[0] > 2.0 && r[3] - r[1] > 2.0) {
            let ap = appearance(&mut inc.new_document, &fr, rect, &who, &now, &opts.reason, opts.image.as_deref());
            inc.opt_clone_object_to_new_document(wid).map_err(|e| e.to_string())?;
            inc.new_document.get_dictionary_mut(wid).map_err(|e| e.to_string())?.set("AP", lopdf::dictionary! { "N" => ap });
        }
    }
    let mut out = Vec::new();
    inc.save_to(&mut out).map_err(|e| e.to_string())?;
    // Los huecos de /ByteRange y /Contents, en lo que se ha añadido.
    let hole = format!("{BYTE_RANGE_HOLE} {BYTE_RANGE_HOLE} {BYTE_RANGE_HOLE}");
    let br = rfind(&out, hole.as_bytes()).ok_or("no se encuentra el hueco de la firma")?;
    let br_start = out[..br].iter().rposition(|b| *b == b'[').ok_or("sin /ByteRange")? + 1;
    let br_end = br + out[br..].iter().position(|b| *b == b']').ok_or("sin /ByteRange")?;
    let zeros = vec![b'0'; space * 2];
    let c = rfind(&out, &zeros).ok_or("no se encuentra el hueco de la firma")?;
    let (a, b) = (c - 1, c + space * 2 + 1);
    if out.get(a) != Some(&b'<') || out.get(b - 1) != Some(&b'>') {
        return Err("el hueco de la firma no está como debe".into());
    }
    let ranges = format!("0 {a} {b} {}", out.len() - b);
    let width = br_end - br_start;
    if ranges.len() > width {
        return Err("el PDF es demasiado grande para firmarlo".into());
    }
    out[br_start..br_end].copy_from_slice(format!("{ranges:<width$}").as_bytes());
    let mut h = sha2::Sha256::new();
    h.update(&out[..a]);
    h.update(&out[b..]);
    let cms = build_cms(signer.as_mut(), &h.finalize())?;
    let hex: String = cms.iter().map(|x| format!("{x:02X}")).collect();
    if hex.len() > space * 2 {
        return Err("la firma no cabe en su hueco".into());
    }
    out[c..c + hex.len()].copy_from_slice(hex.as_bytes());
    crate::fsutil::write_atomic(output, &out).map_err(|e| e.to_string())?;
    Ok(who)
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).rev().find(|i| &hay[*i..*i + needle.len()] == needle)
}

fn count_sigs(doc: &Document) -> usize {
    crate::pdfdoc::read_sig_fields(doc).len()
}

fn add_to_page(inc: &mut IncrementalDocument, pid: ObjectId, w: ObjectId) -> Result<(), String> {
    inc.opt_clone_object_to_new_document(pid).map_err(|e| e.to_string())?;
    let cur = inc.new_document.get_dictionary(pid).map_err(|e| e.to_string())?.get(b"Annots").ok().cloned();
    match cur {
        Some(Object::Reference(aid)) => {
            inc.opt_clone_object_to_new_document(aid).map_err(|e| e.to_string())?;
            if let Ok(Object::Array(a)) = inc.new_document.get_object_mut(aid) {
                a.push(Object::Reference(w));
            }
        }
        Some(Object::Array(mut a)) => {
            a.push(Object::Reference(w));
            inc.new_document.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(a));
        }
        _ => inc.new_document.get_dictionary_mut(pid).map_err(|e| e.to_string())?.set("Annots", Object::Array(vec![Object::Reference(w)])),
    }
    Ok(())
}

/// El diccionario del formulario, en el documento nuevo (copiado si hace falta).
fn with_form(inc: &mut IncrementalDocument, f: impl FnOnce(&mut Dictionary)) -> Result<(), String> {
    let root = inc.get_prev_documents().trailer.get(b"Root").and_then(Object::as_reference).map_err(|e| e.to_string())?;
    inc.opt_clone_object_to_new_document(root).map_err(|e| e.to_string())?;
    let form = inc.new_document.get_dictionary(root).map_err(|e| e.to_string())?.get(b"AcroForm").ok().cloned();
    match form {
        Some(Object::Reference(id)) => {
            inc.opt_clone_object_to_new_document(id).map_err(|e| e.to_string())?;
            f(inc.new_document.get_dictionary_mut(id).map_err(|e| e.to_string())?);
        }
        Some(Object::Dictionary(mut d)) => {
            f(&mut d);
            inc.new_document.get_dictionary_mut(root).map_err(|e| e.to_string())?.set("AcroForm", Object::Dictionary(d));
        }
        _ => {
            let mut d = Dictionary::new();
            f(&mut d);
            let id = inc.new_document.add_object(d);
            inc.new_document.get_dictionary_mut(root).map_err(|e| e.to_string())?.set("AcroForm", Object::Reference(id));
        }
    }
    Ok(())
}

fn add_to_form(inc: &mut IncrementalDocument, w: ObjectId) -> Result<(), String> {
    // La lista de campos puede estar en otro objeto.
    let prev = inc.get_prev_documents().clone();
    with_form(inc, |d| {
        let mut fields = d.get(b"Fields").ok().map(|x| crate::pdfdoc::deref(&prev, x).clone()).and_then(|a| a.as_array().ok().cloned()).unwrap_or_default();
        fields.push(Object::Reference(w));
        d.set("Fields", Object::Array(fields));
    })
}

fn set_sig_flags(inc: &mut IncrementalDocument) -> Result<(), String> {
    with_form(inc, |d| {
        d.set("SigFlags", Object::Integer(3));
        // Con NeedAppearances, Acrobat rehace lo que se ve y avisa de cambios.
        d.remove(b"NeedAppearances");
    })
}

/// Lo que se ve de la firma: la imagen (si la hay) y el texto con quién y cuándo.
fn appearance(doc: &mut Document, fr: &Frame, rect: [f64; 4], who: &str, date: &str, reason: &str, image: Option<&Path>) -> ObjectId {
    use crate::pdfdoc::{escape, f, width};
    let seen = fr.seen(rect);
    let (x0, y0, w, h) = (seen[0], fr.h - seen[3], seen[2] - seen[0], seen[3] - seen[1]);
    let mut res = Dictionary::new();
    res.set("Font", lopdf::dictionary! { "CidHelv" => crate::pdfops::helv() });
    let mut ops = format!("q {}\n", fr.cm());
    let mut tx = x0 + 3.0;
    if let Some(img) = image.and_then(|p| crate::pdfdoc::image_xobject(doc, p, true).ok().map(|id| (p, id))) {
        let (dims_w, dims_h) = image::image_dimensions(img.0).unwrap_or((2, 1));
        let iw = (w * 0.45).min(h * dims_w as f64 / dims_h.max(1) as f64);
        let ih = iw * dims_h as f64 / dims_w.max(1) as f64;
        res.set("XObject", lopdf::dictionary! { "CidFirma" => img.1 });
        ops.push_str(&format!("q {} 0 0 {} {} {} cm /CidFirma Do Q\n", f(iw), f(ih), f(x0 + 2.0), f(y0 + (h - ih) / 2.0)));
        tx = x0 + iw + 6.0;
    }
    let tr = |s: &str| crate::i18n::tr(s).into_owned();
    let mut lines = vec![tr("Firmado digitalmente por"), who.to_string(), format!("{} {}", tr("Fecha:"), show_date(date))];
    if !reason.trim().is_empty() {
        lines.push(format!("{} {reason}", tr("Motivo:")));
    }
    let room = (x0 + w - tx - 3.0).max(10.0);
    let longest = lines.iter().map(|l| width(l) / 1000.0).fold(0.0, f64::max).max(0.1);
    let size = (room / longest).min((h - 4.0) / (lines.len() as f64 * 1.2)).clamp(3.0, 11.0);
    let top = y0 + h - 3.0 - size * 0.8;
    ops.push_str(&format!("BT /CidHelv {} Tf 0 g\n", f(size)));
    for (i, l) in lines.iter().enumerate() {
        ops.push_str(&format!("1 0 0 1 {} {} Tm ({}) Tj\n", f(tx), f(top - i as f64 * size * 1.2), escape(l)));
    }
    ops.push_str("ET Q");
    let d = lopdf::dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => rect.iter().map(|x| Object::Real(*x as _)).collect::<Vec<_>>(),
        "Resources" => res,
    };
    let mut s = lopdf::Stream::new(d, ops.into_bytes());
    let _ = s.compress();
    doc.add_object(Object::Stream(s))
}

// ---- comprobar las firmas ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// La firma corresponde a lo firmado.
    Valid,
    /// Lo firmado se ha cambiado, o la firma no es de ese certificado.
    Broken(String),
    /// No se ha podido comprobar (un formato que Cid no sabe mirar).
    Unknown(String),
}

/// Una firma del PDF y lo que se ha visto al comprobarla.
#[derive(Clone, Debug)]
pub struct SigInfo {
    pub field: String,
    pub signer: String,
    pub issuer: String,
    pub date: String,
    pub reason: String,
    pub location: String,
    pub status: Status,
    /// Cubre el documento entero (no se ha añadido nada después).
    pub whole: bool,
    /// El certificado había caducado al firmar (o ya ha caducado).
    pub expired: bool,
    pub page: Option<usize>,
    /// El sitio del hueco, en puntos de PDF (si se ve).
    pub rect: Option<[f64; 4]>,
}

fn digest(alg: &str, parts: &[&[u8]]) -> Option<(Vec<u8>, Vec<u8>)> {
    // (el resumen, el prefijo del DigestInfo)
    macro_rules! run {
        ($t:ty, $prefix:expr) => {{
            let mut h = <$t>::new();
            for p in parts {
                h.update(p);
            }
            Some((h.finalize().to_vec(), $prefix.to_vec()))
        }};
    }
    match alg {
        "1.3.14.3.2.26" => run!(sha1::Sha1, [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14]),
        OID_SHA256 => run!(sha2::Sha256, SHA256_PREFIX),
        "2.16.840.1.101.3.4.2.2" => run!(sha2::Sha384, [0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30]),
        "2.16.840.1.101.3.4.2.3" => run!(sha2::Sha512, [0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40]),
        _ => None,
    }
}

/// Comprueba la firma de un CMS sobre `data`. Devuelve el estado, el
/// firmante, quién emitió su certificado, su caducidad y la hora firmada.
fn check_cms(cms: &[u8], data: &[&[u8]], sha1_sub: bool) -> (Status, Option<CertInfo>, Option<String>) {
    let unknown = |s: &str| (Status::Unknown(crate::i18n::tr(s).into_owned()), None, None);
    let Some((ci, _)) = read_tlv(cms) else { return unknown("La firma está vacía o rota") };
    let ck = kids(ci.body);
    let Some(sd) = ck.get(1).and_then(|t| kids(t.body).into_iter().next()) else { return unknown("La firma está vacía o rota") };
    let sk = kids(sd.body);
    // version, digestAlgorithms, encapContentInfo, [certificates], [crls], signerInfos
    let econtent = sk.get(2).and_then(|e| kids(e.body).get(1).copied()).and_then(|x| kids(x.body).into_iter().next()).map(|o| o.body.to_vec());
    let certs: Vec<CertInfo> = sk.iter().find(|t| t.tag == 0xa0).map(|c| kids(c.body).iter().filter_map(|x| cert_info(x.raw)).collect()).unwrap_or_default();
    let Some(si_set) = sk.iter().rev().find(|t| t.tag == 0x31) else { return unknown("La firma está vacía o rota") };
    let Some(si) = kids(si_set.body).into_iter().next() else { return unknown("La firma está vacía o rota") };
    let f = kids(si.body);
    let (Some(sid), Some(dalg)) = (f.get(1), f.get(2)) else { return unknown("La firma está vacía o rota") };
    let alg = kids(dalg.body).first().map(|o| oid_str(o.body)).unwrap_or_default();
    let mut k = 3;
    let attrs = f.get(k).filter(|t| t.tag == 0xa0).copied();
    if attrs.is_some() {
        k += 1;
    }
    let sig_alg = f.get(k).and_then(|a| kids(a.body).first().map(|o| oid_str(o.body))).unwrap_or_default();
    let Some(sig) = f.get(k + 1).filter(|t| t.tag == 0x04) else { return unknown("La firma está vacía o rota") };
    // El firmante: por emisor y número de serie.
    let me = match kids(sid.body).as_slice() {
        [iss, ser] => certs.iter().find(|c| c.issuer_raw == iss.raw && c.serial_raw == ser.raw).cloned(),
        _ => None,
    }
    .or_else(|| leaf(&certs).cloned());
    // Lo firmado: el PDF (o, en las viejas adbe.pkcs7.sha1, su resumen SHA-1).
    let content: Vec<Vec<u8>> = match &econtent {
        Some(e) if sha1_sub => {
            let (h, _) = digest("1.3.14.3.2.26", data).unwrap_or_default();
            if h != *e {
                return (Status::Broken(crate::i18n::tr("El documento ha cambiado después de firmarlo").into_owned()), me, None);
            }
            vec![e.clone()]
        }
        Some(e) => vec![e.clone()],
        None => data.iter().map(|d| d.to_vec()).collect(),
    };
    let parts: Vec<&[u8]> = content.iter().map(|v| v.as_slice()).collect();
    let Some((h, _)) = digest(&alg, &parts) else { return (Status::Unknown(format!("{} {alg}", crate::i18n::tr("Un resumen que Cid no sabe comprobar:"))), me, None) };
    let mut when = None;
    let to_check: Vec<u8> = match attrs {
        Some(a) => {
            let mut md = None;
            for at in kids(a.body) {
                let x = kids(at.body);
                let (Some(o), Some(v)) = (x.first(), x.get(1)) else { continue };
                let val = kids(v.body).into_iter().next();
                match oid_str(o.body).as_str() {
                    OID_MESSAGE_DIGEST => md = val.map(|t| t.body.to_vec()),
                    OID_SIGNING_TIME => when = val.map(|t| der_time(&t)),
                    _ => {}
                }
            }
            if md.as_deref() != Some(&h[..]) {
                return (Status::Broken(crate::i18n::tr("El documento ha cambiado después de firmarlo").into_owned()), me, when);
            }
            let mut s = a.raw.to_vec();
            s[0] = 0x31;
            s
        }
        None => content.concat(),
    };
    let Some(cert) = &me else { return (Status::Unknown(crate::i18n::tr("La firma no trae el certificado").into_owned()), None, when) };
    let rsa_algs = ["1.2.840.113549.1.1.1", "1.2.840.113549.1.1.5", "1.2.840.113549.1.1.11", "1.2.840.113549.1.1.12", "1.2.840.113549.1.1.13"];
    if !rsa_algs.contains(&sig_alg.as_str()) {
        return (Status::Unknown(format!("{} {sig_alg}", crate::i18n::tr("Una firma que Cid no sabe comprobar (no es RSA):"))), me, when);
    }
    use rsa::pkcs8::DecodePublicKey;
    let Ok(key) = rsa::PublicKey::from_public_key_der(&cert.spki) else { return (Status::Unknown(crate::i18n::tr("No se puede leer la clave del certificado").into_owned()), me, when) };
    let Some((h2, prefix)) = digest(&alg, &[&to_check]) else { return unknown("La firma está vacía o rota") };
    let mut di = prefix;
    di.extend(h2);
    match key.verify(rsa::Pkcs1v15Sign::new_unprefixed(), &di, sig.body) {
        Ok(()) => (Status::Valid, me, when),
        Err(_) => (Status::Broken(crate::i18n::tr("La firma no corresponde al certificado").into_owned()), me, when),
    }
}

/// Las firmas de un PDF, comprobadas.
pub fn verify(path: &Path) -> Result<Vec<SigInfo>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let doc = Document::load_mem(&bytes).map_err(|e| e.to_string())?;
    let all = pages(&doc);
    let (y, mo, d, ..) = crate::pdfops::now_local();
    let today = format!("{y:04}{mo:02}{d:02}");
    let mut out = Vec::new();
    for (name, wid, v) in crate::pdfdoc::read_sig_fields(&doc) {
        let get = |k: &[u8]| v.get(k).ok().and_then(|o| crate::pdfdoc::text(&doc, o)).unwrap_or_default();
        let br: Vec<usize> = v.get(b"ByteRange").ok().and_then(|a| crate::pdfdoc::deref(&doc, a).as_array().ok()).map(|a| a.iter().filter_map(|o| o.as_i64().ok()).map(|x| x.max(0) as usize).collect()).unwrap_or_default();
        let contents = match v.get(b"Contents") {
            Ok(Object::String(c, _)) => c.clone(),
            _ => Vec::new(),
        };
        let sub = v.get(b"SubFilter").and_then(Object::as_name).map(crate::pdfdoc::name_str).unwrap_or_default();
        let mut info = SigInfo {
            field: name,
            signer: get(b"Name"),
            issuer: String::new(),
            date: show_date(&get(b"M")),
            reason: get(b"Reason"),
            location: get(b"Location"),
            status: Status::Unknown(String::new()),
            whole: false,
            expired: false,
            page: None,
            rect: None,
        };
        if let Ok(w) = doc.get_dictionary(wid) {
            info.rect = crate::pdfdoc::rect(&doc, w).filter(|r| r[2] - r[0] > 1.0 && r[3] - r[1] > 1.0);
            info.page = w.get(b"P").ok().and_then(|p| p.as_reference().ok()).and_then(|p| all.iter().position(|x| *x == p)).map(|i| i + 1);
        }
        if br.len() != 4 || br[0] + br[1] > bytes.len() || br[2] + br[3] > bytes.len() {
            info.status = Status::Broken(crate::i18n::tr("La firma no dice bien qué firma").into_owned());
            out.push(info);
            continue;
        }
        info.whole = br[2] + br[3] >= bytes.len() - trailing_ws(&bytes);
        let data = [&bytes[br[0]..br[0] + br[1]], &bytes[br[2]..br[2] + br[3]]];
        let cms_len = read_tlv(&contents).map(|(t, _)| t.raw.len()).unwrap_or(contents.len());
        let (status, cert, when) = check_cms(&contents[..cms_len], &data, sub == "adbe.pkcs7.sha1");
        info.status = status;
        if let Some(c) = cert {
            if info.signer.is_empty() {
                info.signer = c.subject.clone();
            } else if c.subject != info.signer {
                info.signer = c.subject.clone();
            }
            info.issuer = c.issuer.clone();
            info.expired = !c.not_after.is_empty() && c.not_after < today;
        }
        if info.date.is_empty() {
            if let Some(w) = when.filter(|w| w.len() == 8) {
                info.date = format!("{}/{}/{}", &w[6..8], &w[4..6], &w[0..4]);
            }
        }
        out.push(info);
    }
    Ok(out)
}

fn trailing_ws(b: &[u8]) -> usize {
    b.iter().rev().take_while(|c| c.is_ascii_whitespace()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn der_de_ida_y_vuelta() {
        assert_eq!(oid(OID_SHA256), [0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01]);
        assert_eq!(oid_str(&oid(OID_SIGNING_CERT_V2)[2..]), OID_SIGNING_CERT_V2);
        let big = tlv(0x04, &[7u8; 300]);
        let (t, rest) = read_tlv(&big).unwrap();
        assert_eq!((t.tag, t.body.len(), rest.len()), (0x04, 300, 0));
        // Un SET OF, ordenado.
        assert_eq!(set(&[vec![2], vec![1]]), [0x31, 2, 1, 2]);
    }

    /// Firmar de verdad con un certificado hecho con openssl (si está):
    /// `cargo test firmar_con_p12 -- --ignored`, y luego `pdfsig` para mirarlo.
    #[test]
    #[ignore]
    fn firmar_con_p12() {
        let dir = std::env::temp_dir().join(format!("cid-sign-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p12 = dir.join("yo.p12");
        let ok = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!(
                "cd {} && openssl req -x509 -newkey rsa:2048 -nodes -keyout k.pem -out c.pem -days 30 -subj '/CN=Ana Prueba/O=Cid' 2>/dev/null && openssl pkcs12 -export -inkey k.pem -in c.pem -out yo.p12 -passout pass:clave 2>/dev/null",
                dir.display()
            ))
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        let src = dir.join("a.pdf");
        std::fs::write(&src, crate::pdfdoc::tests::sample()).unwrap();
        let out = dir.join("b.pdf");
        let opts = SignOpts { reason: "Conforme".into(), visible: Some((1, [300.0, 600.0, 520.0, 660.0])), ..Default::default() };
        assert_eq!(sign_pdf(&src, &out, &Cert::File(p12.clone(), "clave".into()), &opts).unwrap(), "Ana Prueba");
        let v = verify(&out).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].status, Status::Valid, "{v:?}");
        assert!(v[0].whole);
        assert_eq!(v[0].signer, "Ana Prueba");
        // Una segunda firma deja bien la primera (pero ya no cubre todo).
        let out2 = dir.join("c.pdf");
        sign_pdf(&out, &out2, &Cert::File(p12, "clave".into()), &SignOpts::default()).unwrap();
        let v = verify(&out2).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|s| s.status == Status::Valid), "{v:?}");
        assert!(!v[0].whole && v[1].whole);
        // Cambiar un byte de lo firmado la rompe.
        let mut bad = std::fs::read(&out).unwrap();
        let i = bad.windows(6).position(|w| w == b"Nombre").unwrap();
        bad[i] = b'X';
        std::fs::write(dir.join("d.pdf"), &bad).unwrap();
        assert!(matches!(verify(&dir.join("d.pdf")).unwrap()[0].status, Status::Broken(_)));
        eprintln!("firmado en {}", out2.display());
    }
}
