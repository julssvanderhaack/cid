//! Leer y escribir el texto de los ficheros que no son UTF-8.
//!
//! Lo que no es UTF-8 se lee como Windows-1252 (Latin-1 con las comillas,
//! el € y los guiones de Windows en 0x80–0x9F) y se guarda igual, byte a
//! byte. Un UTF-8 con algún byte suelto roto (lo típico al pegar de Word)
//! no se toma por Latin-1 (se verían todas las «ñ» como «Ã±» y, al guardar,
//! se estropearían): se lee como UTF-8 y solo los bytes rotos se leen como
//! Windows-1252.

/// Las letras de 0x80–0x9F en Windows-1252 (las que no existen, como en
/// Latin-1: el mismo código de control).
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š',
    '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub(crate) fn byte_char(b: u8) -> char {
    if (0x80..0xA0).contains(&b) {
        CP1252[(b - 0x80) as usize]
    } else {
        b as char
    }
}

/// La letra como byte de Windows-1252, si cabe.
pub(crate) fn char_byte(c: char) -> Option<u8> {
    match c as u32 {
        0..=0x7F | 0xA0..=0xFF => Some(c as u8),
        _ => CP1252.iter().position(|&x| x == c).map(|i| 0x80 + i as u8),
    }
}

#[cfg(test)]
/// Cómo se ha leído.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    Utf8,
    /// Windows-1252 / Latin-1: se guardará igual.
    Latin1,
    /// UTF-8 con estos bytes rotos (leídos como Windows-1252): se guardará en UTF-8.
    Repaired(usize),
}

/// Lee un texto entero de una vez: es la regla con la que las pruebas comparan
/// lo que `textio.rs` lee por bloques.
#[cfg(test)]
pub fn decode(bytes: &[u8]) -> (String, Read) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), Read::Utf8);
    }
    // ¿Es UTF-8 con algún byte roto? Cuántas letras de varios bytes están
    // bien frente a cuántos bytes no lo están.
    let (mut good, mut bad) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| c.len_utf8() > 1).count();
        bad += chunk.invalid().len();
    }
    if good > bad {
        let mut out = String::with_capacity(bytes.len());
        for chunk in bytes.utf8_chunks() {
            out.push_str(chunk.valid());
            out.extend(chunk.invalid().iter().map(|&b| byte_char(b)));
        }
        return (out, Read::Repaired(bad));
    }
    (bytes.iter().map(|&b| byte_char(b)).collect(), Read::Latin1)
}

/// Los bytes como Windows-1252, sin más (para «Volver a abrir como Latin-1»).
pub fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| byte_char(b)).collect()
}

#[cfg(test)]
/// El texto en Windows-1252; `None` si tiene letras que no caben.
pub fn encode_latin1(text: &str) -> Option<Vec<u8>> {
    text.chars().map(char_byte).collect()
}

/// La marca de UTF-16 con que empieza: 0 ninguna, 1 little endian, 2 big endian.
pub fn utf16_mark(head: &[u8]) -> u8 {
    // (FF FE 00 00 sería UTF-32: no se lee como UTF-16)
    if head.starts_with(&[0xFF, 0xFE]) && !head.starts_with(&[0xFF, 0xFE, 0, 0]) {
        1
    } else if head.starts_with(&[0xFE, 0xFF]) {
        2
    } else {
        0
    }
}

/// Si es UTF-16 con marca (y un número par de bytes): como `utf16_mark`.
#[cfg(test)]
pub fn utf16_kind(bytes: &[u8]) -> u8 {
    if bytes.len().is_multiple_of(2) {
        utf16_mark(bytes)
    } else {
        0
    }
}

#[cfg(test)]
/// El texto de un UTF-16 con marca (sin ella); `None` si está roto.
pub fn decode_utf16(bytes: &[u8]) -> Option<String> {
    let be = utf16_kind(bytes) == 2;
    let units: Vec<u16> =
        bytes[2..].as_chunks::<2>().0.iter().map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16(&units).ok()
}

#[cfg(test)]
/// El texto en UTF-16, con su marca.
pub fn encode_utf16(text: &str, be: bool) -> Vec<u8> {
    let mut out = if be { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
    for u in text.encode_utf16() {
        out.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
    }
    out
}

/// Si el fichero usa «\r\n»: cuando es lo que más hay (en uno mezclado, se
/// guarda como la mayoría).
pub fn mostly_crlf(text: &str) -> bool {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count();
    crlf > 0 && crlf * 2 >= lf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        // Todos los bytes de un Windows-1252 vuelven a ser los mismos.
        let all: Vec<u8> = (1..=255u8).filter(|b| *b != b'\r').collect();
        let (text, how) = decode(&all);
        assert_eq!(how, Read::Latin1);
        assert_eq!(encode_latin1(&text).unwrap(), all);
        // Las comillas de Windows y el €.
        assert_eq!(decode(b"\x93hola\x94 \x80").0, "“hola” €");
        assert!(encode_latin1("日本").is_none());
    }

    #[test]
    fn utf8_con_un_byte_roto() {
        let bytes = "año, canción, pingüino ".bytes().chain([0x92]).chain("s".bytes()).collect::<Vec<u8>>();
        let (text, how) = decode(&bytes);
        assert_eq!(how, Read::Repaired(1));
        assert_eq!(text, "año, canción, pingüino ’s");
        // Un Latin-1 de verdad sigue siéndolo.
        let (text, how) = decode(b"a\xf1o, canci\xf3n");
        assert_eq!(how, Read::Latin1);
        assert_eq!(text, "año, canción");
    }

    #[test]
    fn utf16_ida_y_vuelta() {
        for be in [false, true] {
            let b = encode_utf16("hola ñ 👍\r\n", be);
            assert_eq!(utf16_kind(&b), if be { 2 } else { 1 });
            assert_eq!(decode_utf16(&b).unwrap(), "hola ñ 👍\r\n");
        }
        assert_eq!(utf16_kind(b"hola"), 0);
    }

    #[test]
    fn finales_de_linea() {
        assert!(mostly_crlf("a\r\nb\r\n"));
        assert!(!mostly_crlf("a\nb\nc\r\n"));
        assert!(!mostly_crlf("a\nb"));
    }
}
