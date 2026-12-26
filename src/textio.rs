//! Leer y escribir el texto de un fichero por bloques, directamente a la
//! cuerda (rope) del editor y desde ella: un fichero grande no pasa por copias
//! enteras en memoria (los bytes, el texto, el texto con otros saltos…).
//!
//! Las reglas de codificación son las de `encoding.rs`; aquí solo se aplican
//! por trozos, con cuidado de no partir una letra ni un «\r\n» entre dos.

use crate::encoding::{byte_char, char_byte};
use ropey::{Rope, RopeBuilder};
use std::io::{ErrorKind, Read, Write};

const BLOCK: usize = 1 << 20;

/// Cómo está escrito un fichero, para volver a dejarlo igual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shape {
    pub crlf: bool,
    pub cr_only: bool,
    pub bom: bool,
    pub latin1: bool,
    /// 0 no, 1 little endian, 2 big endian.
    pub utf16: u8,
}

#[derive(Debug)]
pub struct Loaded {
    pub rope: Rope,
    pub shape: Shape,
    /// Los bytes que no eran UTF-8 en un fichero que sí lo es.
    pub repaired: usize,
}

/// Lo que va llegando, con los saltos de línea ya como «\n».
struct Sink {
    rope: RopeBuilder,
    tmp: String,
    /// El trozo anterior acababa en «\r»: falta saber si le sigue «\n».
    cr: bool,
    crlf: usize,
    lf: usize,
    lone_cr: usize,
}

fn newlines(s: &str) -> usize {
    s.bytes().filter(|b| *b == b'\n').count()
}

impl Sink {
    fn new() -> Self {
        Self { rope: RopeBuilder::new(), tmp: String::new(), cr: false, crlf: 0, lf: 0, lone_cr: 0 }
    }

    fn after_cr(&mut self, s: &str) -> usize {
        self.tmp.push('\n');
        if s.starts_with('\n') {
            self.crlf += 1;
            self.lf += 1;
            1
        } else {
            self.lone_cr += 1;
            0
        }
    }

    fn push(&mut self, mut s: &str) {
        if s.is_empty() {
            return;
        }
        if !self.cr && !s.as_bytes().contains(&b'\r') {
            self.lf += newlines(s);
            self.rope.append(s);
            return;
        }
        self.tmp.clear();
        if std::mem::take(&mut self.cr) {
            s = &s[self.after_cr(s)..];
        }
        while let Some(i) = s.find('\r') {
            self.lf += newlines(&s[..i]);
            self.tmp.push_str(&s[..i]);
            s = &s[i + 1..];
            if s.is_empty() {
                self.cr = true;
                break;
            }
            s = &s[self.after_cr(s)..];
        }
        self.lf += newlines(s);
        self.tmp.push_str(s);
        self.rope.append(&self.tmp);
    }

    fn finish(mut self, mut shape: Shape, repaired: usize) -> Loaded {
        if self.cr {
            self.lone_cr += 1;
            self.rope.append("\n");
        }
        // En uno mezclado, como la mayoría.
        shape.crlf = self.crlf > 0 && self.crlf * 2 >= self.lf;
        shape.cr_only = self.lf == 0 && self.lone_cr > 0;
        Loaded { rope: self.rope.finish(), shape, repaired }
    }
}

/// Lee hasta llenar `buf` o llegar al final.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> Result<usize, String> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(n)
}

enum Piece<'a> {
    Text(&'a str),
    Bad(&'a [u8]),
}

/// Recorre un fichero como UTF-8: lo que está bien y los bytes que no lo son.
/// `f` devuelve si se sigue. Un byte nulo es un error: no es texto.
fn walk_utf8(r: &mut impl Read, block: usize, mut f: impl FnMut(Piece) -> bool) -> Result<(), String> {
    let mut buf = vec![0u8; block];
    let mut have = 0; // una letra a medias, del bloque anterior
    loop {
        let n = fill(r, &mut buf[have..])?;
        let end = have + n;
        if buf[have..end].contains(&0) {
            return Err("no es un fichero de texto (tiene bytes nulos)".into());
        }
        let last = end < buf.len();
        let mut at = 0;
        have = 0;
        while at < end {
            match std::str::from_utf8(&buf[at..end]) {
                Ok(s) => {
                    if !f(Piece::Text(s)) {
                        return Ok(());
                    }
                    break;
                }
                Err(e) => {
                    let ok = at + e.valid_up_to();
                    // (hasta `ok` es válido: lo acaba de decir)
                    if ok > at && !f(Piece::Text(std::str::from_utf8(&buf[at..ok]).unwrap_or_default())) {
                        return Ok(());
                    }
                    let bad = match e.error_len() {
                        Some(k) => k,
                        None if last => end - ok,
                        None => {
                            buf.copy_within(ok..end, 0);
                            have = end - ok;
                            break;
                        }
                    };
                    if !f(Piece::Bad(&buf[ok..ok + bad])) {
                        return Ok(());
                    }
                    at = ok + bad;
                }
            }
        }
        if last {
            return Ok(());
        }
    }
}

fn load_utf16(r: &mut impl Read, block: usize, be: bool) -> Result<Sink, String> {
    let bad = || "no es un UTF-16 que se pueda leer".to_string();
    let mut sink = Sink::new();
    let mut buf = vec![0u8; block];
    let mut units: Vec<u16> = Vec::with_capacity(block / 2 + 1);
    let mut text = String::new();
    loop {
        let n = fill(r, &mut buf)?;
        if n % 2 != 0 {
            return Err(bad());
        }
        units.extend(buf[..n].as_chunks::<2>().0.iter().map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }));
        let last = n < buf.len();
        // La primera mitad de una pareja espera a la otra.
        let half = units.last().copied().filter(|u| !last && (0xD800..0xDC00).contains(u));
        if half.is_some() {
            units.pop();
        }
        text.clear();
        for c in char::decode_utf16(units.iter().copied()) {
            text.push(c.map_err(|_| bad())?);
        }
        sink.push(&text);
        units.clear();
        units.extend(half);
        if last {
            return Ok(sink);
        }
    }
}

/// Lee un fichero de texto. `open` lo abre desde el principio (puede hacer
/// falta más de una pasada si no es UTF-8) y `len` es lo que ocupa.
pub fn load<R: Read>(open: impl Fn() -> std::io::Result<R>, len: u64) -> Result<Loaded, String> {
    load_by(open, len, BLOCK)
}

/// `load` con otro tamaño de bloque (par, por UTF-16): las pruebas usan uno pequeño.
fn load_by<R: Read>(open: impl Fn() -> std::io::Result<R>, len: u64, block: usize) -> Result<Loaded, String> {
    let open = || open().map_err(|e| e.to_string());
    let mut head = [0u8; 4];
    let n = fill(&mut open()?, &mut head)?;
    let head = &head[..n];
    let mut shape = Shape::default();
    // (con un número impar de bytes no puede ser UTF-16)
    if len.is_multiple_of(2) {
        shape.utf16 = crate::encoding::utf16_mark(head);
    }
    if shape.utf16 != 0 {
        let mut r = open()?;
        fill(&mut r, &mut [0u8; 2])?;
        return Ok(load_utf16(&mut r, block, shape.utf16 == 2)?.finish(shape, 0));
    }
    shape.bom = head.starts_with(&[0xEF, 0xBB, 0xBF]);
    let body = || -> Result<R, String> {
        let mut r = open()?;
        if shape.bom {
            fill(&mut r, &mut [0u8; 3])?;
        }
        Ok(r)
    };
    // Lo normal: UTF-8, de una pasada.
    let mut sink = Sink::new();
    let mut clean = true;
    walk_utf8(&mut body()?, block, |p| match p {
        Piece::Text(s) => {
            sink.push(s);
            true
        }
        Piece::Bad(_) => {
            clean = false;
            false
        }
    })?;
    if clean {
        return Ok(sink.finish(shape, 0));
    }
    drop(sink);
    // ¿Es UTF-8 con algún byte roto, o Windows-1252? Cuántas letras de varios
    // bytes están bien frente a cuántos bytes no lo están (ver encoding::decode).
    let (mut good, mut bad) = (0usize, 0usize);
    walk_utf8(&mut body()?, block, |p| {
        match p {
            Piece::Text(s) => good += s.bytes().filter(|b| *b >= 0xC0).count(),
            Piece::Bad(b) => bad += b.len(),
        }
        true
    })?;
    let mut sink = Sink::new();
    let mut r = body()?;
    let mut tmp = String::new();
    if good > bad {
        walk_utf8(&mut r, block, |p| {
            match p {
                Piece::Text(s) => sink.push(s),
                Piece::Bad(b) => {
                    tmp.clear();
                    tmp.extend(b.iter().map(|&b| byte_char(b)));
                    sink.push(&tmp);
                }
            }
            true
        })?;
        return Ok(sink.finish(shape, bad));
    }
    shape.latin1 = true;
    let mut buf = vec![0u8; block];
    loop {
        let n = fill(&mut r, &mut buf)?;
        tmp.clear();
        tmp.extend(buf[..n].iter().map(|&b| byte_char(b)));
        sink.push(&tmp);
        if n < buf.len() {
            return Ok(sink.finish(shape, 0));
        }
    }
}

/// Si todas sus letras caben en Windows-1252.
pub fn fits_latin1(rope: &Rope) -> bool {
    rope.chunks().all(|c| c.is_ascii() || c.chars().all(|c| char_byte(c).is_some()))
}

/// Escribe el texto como dice `shape`. Con `latin1` hay que haber mirado antes
/// si cabe: una letra que no cabe es un error, y no se inventa otra.
pub fn write(rope: &Rope, shape: &Shape, w: &mut dyn Write) -> std::io::Result<()> {
    match shape.utf16 {
        1 => w.write_all(&[0xFF, 0xFE])?,
        2 => w.write_all(&[0xFE, 0xFF])?,
        _ if shape.bom => w.write_all(&[0xEF, 0xBB, 0xBF])?,
        _ => {}
    }
    let eol = if shape.cr_only {
        "\r"
    } else if shape.crlf {
        "\r\n"
    } else {
        "\n"
    };
    let (mut text, mut out) = (String::new(), Vec::new());
    for chunk in rope.chunks() {
        let s = if eol == "\n" {
            chunk
        } else {
            text.clear();
            for (i, l) in chunk.split('\n').enumerate() {
                if i > 0 {
                    text.push_str(eol);
                }
                text.push_str(l);
            }
            &text
        };
        if shape.utf16 != 0 {
            out.clear();
            for u in s.encode_utf16() {
                out.extend(if shape.utf16 == 2 { u.to_be_bytes() } else { u.to_le_bytes() });
            }
            w.write_all(&out)?;
        } else if shape.latin1 && !s.is_ascii() {
            out.clear();
            for c in s.chars() {
                out.push(char_byte(c).ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, "hay letras que no caben en Latin-1"))?);
            }
            w.write_all(&out)?;
        } else {
            w.write_all(s.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const SMALL: usize = 4096;
    use crate::encoding::{decode, decode_utf16, encode_latin1, encode_utf16, mostly_crlf, Read as How};

    /// Un lector que entrega `k` bytes cada vez.
    struct Drip<'a>(&'a [u8], usize);
    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.1.min(buf.len()).min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn load_bytes(b: &[u8]) -> Result<Loaded, String> {
        load_by(|| Ok(Drip(b, 701)), b.len() as u64, SMALL)
    }

    /// Lo que se leía de una vez, para comparar.
    fn whole(b: &[u8]) -> (String, bool, bool, How) {
        let (text, how) = match crate::encoding::utf16_kind(b) {
            0 => decode(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)),
            _ => (decode_utf16(b).unwrap(), How::Utf8),
        };
        let (crlf, cr) = (mostly_crlf(&text), !text.contains('\n') && text.contains('\r'));
        (text.replace("\r\n", "\n").replace('\r', "\n"), crlf, cr, how)
    }

    #[test]
    fn por_bloques_igual_que_de_una_vez() {
        let base = "año, 日本語, 👍🚀 y Быстрая\r\nuna línea\notra\rfin\r\n";
        // Con un relleno distinto, cada letra y cada «\r\n» cae alguna vez en
        // el límite entre dos bloques.
        for pad in 0..base.len() + 2 {
            let mut text = "x".repeat(SMALL - pad);
            text.push_str(base);
            text.push_str(&"ñ\r\n".repeat(50));
            let mut broken = text.clone().into_bytes();
            broken.push(0x92);
            broken.extend(b"s\xE2\x82");
            for bytes in [text.clone().into_bytes(), broken] {
                let got = load_bytes(&bytes).unwrap();
                let (t, crlf, cr, how) = whole(&bytes);
                assert!(got.rope == t, "relleno {pad}");
                assert_eq!((got.shape.crlf, got.shape.cr_only), (crlf, cr));
                assert_eq!(got.repaired, if let How::Repaired(n) = how { n } else { 0 });
            }
        }
        for pad in 0..12 {
            let text = "x".repeat(SMALL / 2 - pad) + "a👍ñ\r\n👍👍\r\n";
            for be in [false, true] {
                let b = encode_utf16(&text, be);
                let got = load_bytes(&b).unwrap();
                assert!(got.rope == whole(&b).0, "UTF-16, relleno {pad}");
                assert_eq!(got.shape.utf16, 1 + be as u8);
            }
        }
    }

    #[test]
    fn guardar_sin_tocar_deja_los_mismos_bytes() {
        let texts = ["", "a", "año\nmás\n", "año\r\nmás\r\n", "año\rmás\r", "sin salto\nal final"];
        let mut cases: Vec<Vec<u8>> = Vec::new();
        for t in texts {
            cases.push(t.into());
            cases.push([&[0xEF, 0xBB, 0xBF], t.as_bytes()].concat());
            cases.push(encode_latin1(t).unwrap());
            cases.push(encode_utf16(t, false));
            cases.push(encode_utf16(t, true));
        }
        // Un bloque entero de letras de 2 bytes con saltos de Windows.
        cases.push("canción\r\n".repeat(2_000).into_bytes());
        cases.push(encode_latin1(&"canción\r\n".repeat(2_000)).unwrap());
        for b in cases {
            let got = load_bytes(&b).unwrap();
            assert_eq!(got.repaired, 0);
            let mut out = Vec::new();
            write(&got.rope, &got.shape, &mut out).unwrap();
            assert!(out == b, "{:?} → {:?}", &b[..b.len().min(40)], &out[..out.len().min(40)]);
        }
    }

    #[test]
    fn lo_que_no_es_texto() {
        assert!(load_bytes(b"ELF\0\x01").unwrap_err().contains("bytes nulos"));
        // También si antes hay bytes que no son UTF-8, o está más allá del primer bloque.
        assert!(load_bytes(b"\xff\xfa\0").unwrap_err().contains("bytes nulos"));
        let mut far = vec![b'a'; SMALL + 10];
        far.push(0);
        assert!(load_bytes(&far).unwrap_err().contains("bytes nulos"));
        // Media pareja de UTF-16.
        assert!(load_bytes(&[0xFF, 0xFE, 0x3D, 0xD8]).unwrap_err().contains("UTF-16"));
        assert!(write(&Rope::from_str("日"), &Shape { latin1: true, ..Default::default() }, &mut Vec::new()).is_err());
        assert!(!fits_latin1(&Rope::from_str("日")) && fits_latin1(&Rope::from_str("€ñ")));
    }

    use crate::fuzz::{rounds, Rng};

    /// Un texto al azar. Con `narrow`, solo letras de Windows-1252, y cada una
    /// seguida de una normal (dos seguidas pueden ser una letra de UTF-8, y
    /// entonces nadie sabe cuál de las dos cosas es).
    fn any_text(r: &mut Rng, narrow: bool) -> String {
        const WIDE: &[&str] = &["ñ", "€", "日本", "👍", "👨‍👩‍👧", "e\u{301}", "\u{7f}", "\u{feff}", "\u{2028}", "\u{85}"];
        const NARROW: &[&str] = &["ña", "é ", "€5", "“a", "\u{81}x", "ÿ."];
        let mut s = String::from("a");
        for _ in 0..r.below(120) {
            match r.below(8) {
                0 | 1 => s.push('\n'),
                2 | 3 => s.push_str(r.pick::<&str>(if narrow { NARROW } else { WIDE })),
                4 => s.push_str(&"x".repeat(r.below(40))),
                _ => s.push_str(r.pick::<&str>(&["a", " ", "\t", "fn ", "9"])),
            }
        }
        s
    }

    /// Cualquier texto, con cualquier codificación y salto de línea, se lee
    /// igual que se escribió, y guardarlo otra vez deja los mismos bytes.
    #[test]
    fn ida_y_vuelta_al_azar() {
        for seed in 0..rounds() * 3 {
            let mut r = Rng::new(seed);
            let utf16 = if r.chance(30) { 1 + r.below(2) as u8 } else { 0 };
            let latin1 = utf16 == 0 && r.chance(40);
            let text = any_text(&mut r, latin1);
            let eol = r.below(3);
            let shape = Shape { crlf: eol == 1, cr_only: eol == 2, bom: utf16 == 0 && !latin1 && r.chance(30), latin1, utf16 };
            let mut bytes = Vec::new();
            write(&Rope::from_str(&text), &shape, &mut bytes).unwrap();
            let block = 16 << r.below(9);
            let who = format!("semilla {seed}, bloques de {block}, {shape:?}, {text:?}");
            let got = load_by(|| Ok(Drip(&bytes, 1 + (seed as usize % 97))), bytes.len() as u64, block).unwrap();
            assert!(got.rope == text.as_str(), "{who}: se lee {:?}", got.rope.to_string());
            assert_eq!(got.repaired, 0, "{who}");
            // Sin saltos no se sabe cuál era, ni sin letras raras la codificación.
            let seen =
                Shape { crlf: shape.crlf && text.contains('\n'), cr_only: shape.cr_only && text.contains('\n'), latin1: latin1 && !text.is_ascii(), ..shape };
            assert_eq!(got.shape, seen, "{who}");
            let mut again = Vec::new();
            write(&got.rope, &got.shape, &mut again).unwrap();
            assert!(again == bytes, "{who}: guardar sin tocar cambia el fichero");
        }
    }

    /// Unos bytes cualesquiera: no se cae, da igual de qué tamaño sean los
    /// bloques, y lo que se guarda se vuelve a leer igual.
    #[test]
    fn bytes_al_azar() {
        const BITS: &[&[u8]] = &[
            b"a",
            b"\n",
            b"\r\n",
            b"\r",
            "ñ".as_bytes(),
            "👍".as_bytes(),
            b"\xE2\x82",
            b"\xF0\x9F",
            b"\x92",
            b"\xFF",
            b"\xC3",
            b"\xED\xA0\x80",
            b" fin ",
            b"\xEF\xBB\xBF",
        ];
        for seed in 0..rounds() * 3 {
            let mut r = Rng::new(seed);
            let mut bytes: Vec<u8> = match r.below(6) {
                0 => vec![0xEF, 0xBB, 0xBF],
                1 => vec![0xFF, 0xFE],
                2 => vec![0xFE, 0xFF],
                _ => vec![],
            };
            for _ in 0..r.below(60) {
                match r.below(10) {
                    0 => bytes.push(r.next() as u8),
                    1 => bytes.extend(std::iter::repeat_n(b'x', r.below(50))),
                    _ => bytes.extend_from_slice(r.pick::<&[u8]>(BITS)),
                }
            }
            let read = |b: &[u8], block: usize| load_by(|| Ok(Drip(b, 61)), b.len() as u64, block);
            let (a, b) = (read(&bytes, SMALL), read(&bytes, 16 << r.below(7)));
            let who = format!("semilla {seed}: {bytes:?}");
            let (Ok(a), Ok(b)) = (&a, &b) else {
                assert_eq!(a.err(), b.err(), "{who}");
                continue;
            };
            assert!(a.rope == b.rope && a.shape == b.shape && a.repaired == b.repaired, "{who}: según los bloques, {a:?} o {b:?}");
            if a.shape.utf16 == 0 && crate::encoding::utf16_mark(&bytes) != 0 {
                continue; // un UTF-16 al que le falta medio carácter: no se sabe qué es
            }
            // Se guarda y se vuelve a leer: el mismo texto, y ya no cambia más.
            let mut one = Vec::new();
            write(&a.rope, &a.shape, &mut one).unwrap();
            let c = read(&one, SMALL).unwrap();
            assert!(c.rope == a.rope, "{who}: se guarda {one:?} y se lee {:?}", c.rope.to_string());
            let mut two = Vec::new();
            write(&c.rope, &c.shape, &mut two).unwrap();
            assert!(two == one, "{who}: {one:?} → {two:?}");
        }
    }
}
