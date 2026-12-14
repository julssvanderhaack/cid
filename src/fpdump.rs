//! Los volcados de plan de vuelo (`.fp`) que escribe p_show_fp. No son un
//! lenguaje de la lista: se reconocen solo por la extensión, al abrirlos.
//!
//! Se colorean como en el visor fpview (`src/ui/syntax.c`): cada línea se
//! reparte en clases (el título de una sección, la raya de una tabla, los
//! títulos de sus columnas, una clave y su valor, un campo ADEXP, una fecha y
//! hora, un enumerado, una posición, lo que ha ido mal…). Sus secciones, las
//! que reconoce fpview (`src/core/fp.c`), son los marcadores del fichero, y se
//! llaman como la opción del menú de p_show_fp que las saca.

use crate::buffer::Buffer;
use crate::syntax::{Class, Span, Symbol};
use crate::theme::Theme;
use egui::Color32;

/// Las líneas de debajo que se miran para saber si una es de los títulos de
/// las columnas de una tabla: las que puede tener una tabla sobre su raya.
pub const HEADER_REACH: usize = 3;
const STAMP_HALF: usize = 6; // las cifras de la fecha y las de la hora de «261201-095000»
const STAMP_LEN: usize = 13;
const KEY_MAX: usize = 48; // lo más que mide la clave de una línea «clave : valor»
const STARS_MIN: usize = 3; // los asteriscos con los que empieza, al menos, el título de una sección
const RULE_MIN: usize = 3; // los signos que tiene, al menos, la raya de una tabla
const SUBHEAD_MIN: usize = 4; // los signos de igual con los que empieza, al menos, el título de un apartado
const ICAO_TITLE: usize = 3; // las letras del título de un mensaje ICAO: «(ABI…»
const BANNER_MIN_STARS: usize = 40; // lo que mide, como poco, la línea de asteriscos de un recuadro
const TITLE_MIN_STARS: usize = 6; // los asteriscos con los que empieza la línea del título

/// Los títulos de las secciones que conoce fpview, con el número y el nombre
/// de su opción en el menú de p_show_fp (0 las que no están en él).
const SECTIONS: &[(&str, u32, &str)] = &[
    ("FP IDENTIFICATION DATA", 4, "Identification"),
    ("FP HISTORY DATA", 3, "History"),
    ("FP INITIAL DATA", 5, "Initial"),
    ("FP ATSU LIST", 0, ""),
    ("FP CONSTRAINTS DATA", 1, "Constraint"),
    ("EXTRA FP COORDINATION DATA", 23, "Extra Coordination Data"),
    ("FP COORDINATION DATA", 9, "Coordination"),
    ("FP PROGRESSION DATA", 2, "Progression"),
    ("FP ROUTE DATA", 6, "Route"),
    ("FP SEGMENTS DATA", 7, "Segments"),
    ("FP SSR DATA", 8, "SSR"),
    ("FP CLEARANCES", 10, "Clearances"),
    ("FP WHAT_IF DATA", 11, "What if"),
    ("FP SECTORS DATA", 17, "Sector table"),
    ("FP COORDINATION RELEASES", 15, "Coordination Releases"),
    ("FP OCEANIC CLEARANCES", 19, "Oceanic Clearances"),
    ("AMAN INFORMATION", 20, "AMAN information"),
    ("FP UDF DATA", 21, "UDF info"),
    ("INSERTED COPS IN ROUTE LIST", 22, "Cleared route info"),
    ("FP MSO FREE TEXT DATA", 24, "MSO Free Text"),
    ("TWR data exchange", 25, "TWR data exchange"),
    ("XADM INFORMATION", 26, "XADM information"),
    ("XAMA INFORMATION", 27, "XAMA information"),
    ("XAMA DATASET INFORMATION", 0, ""),
    ("FP FFICE DATA", 29, "FFICE information"),
];

/// Si el fichero es un volcado de p_show_fp, por su nombre.
pub fn is_fp(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("fp"))
}

/// Los volcados traen ceros y otros bytes de control: se cambian por espacios,
/// como hace fpview, para que se puedan abrir y las columnas sigan en su
/// sitio. Los retornos de carro sueltos (las líneas de un mensaje acaban en
/// «\r\r\n») también, salvo en un fichero que va todo con CRLF.
pub fn clean(bytes: &mut [u8]) {
    let lines = bytes.iter().filter(|b| **b == b'\n').count();
    let crlf = bytes.windows(2).filter(|w| *w == b"\r\n").count();
    let keep_crlf = lines > 0 && crlf * 2 > lines;
    for i in 0..bytes.len() {
        let b = bytes[i];
        let keep = b == b'\n' || b == b'\t' || (keep_crlf && b == b'\r' && bytes.get(i + 1) == Some(&b'\n'));
        if (b < b' ' || b == 0x7f) && !keep {
            bytes[i] = b' ';
        }
    }
}

// ---- los colores --------------------------------------------------------

/// Lo que brilla un color, de 0 (negro) a 1 (blanco).
fn luma(c: Color32) -> f32 {
    let ch = |v: u8| (v as f32 / 255.0).powf(2.2);
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luma(a), luma(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// El color del tema que más resalta sobre el fondo: de los más claros y los
/// más oscuros que tiene, el que más contraste da (en fpview, `ui_ink_on`).
pub fn strong(t: &Theme) -> Color32 {
    [t.fg, t.on_accent, t.bg, t.ansi[0]].into_iter().fold(t.ansi[15], |best, c| if contrast(c, t.bg) > contrast(best, t.bg) { c } else { best })
}

// ---- el coloreado -------------------------------------------------------

/// El byte `i` de `s`, o 0 pasado el final (como el fin de una cadena de C).
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Si puede ir dentro de una palabra: una letra, una cifra o un guion bajo.
fn wordy(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Si puede ir en un nombre en mayúsculas: una mayúscula, una cifra o un guion bajo.
fn upper(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'
}

fn digits(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

fn fill(kinds: &mut [Class], from: usize, to: usize, c: Class) {
    let to = to.min(kinds.len());
    if from < to {
        kinds[from..to].fill(c);
    }
}

/// Lo que mide la fecha y hora («261201-095000») con la que empieza `s`, o 0.
fn stamp(s: &[u8]) -> usize {
    let ok = digits(s) == STAMP_HALF && at(s, STAMP_HALF) == b'-' && digits(s.get(STAMP_HALF + 1..).unwrap_or(&[])) == STAMP_HALF;
    if ok {
        STAMP_LEN
    } else {
        0
    }
}

/// Lo que mide la posición («402800N0044500W», «4028N00445W») con la que empieza `s`, o 0.
fn geo(s: &[u8]) -> usize {
    let lat = digits(s);
    if !((lat == 6 || lat == 4) && matches!(at(s, lat), b'N' | b'S')) {
        return 0;
    }
    let lon = digits(&s[lat + 1..]);
    if lon == lat + 1 && matches!(at(s, lat + 1 + lon), b'E' | b'W') {
        lat + lon + 2
    } else {
        0
    }
}

/// Lo que mide el enumerado («E_SFPL») con el que empieza `s`, o 0.
fn enumerated(s: &[u8]) -> usize {
    if at(s, 0) != b'E' || at(s, 1) != b'_' {
        return 0;
    }
    let n = 2 + s[2..].iter().take_while(|b| upper(**b)).count();
    if n > 2 {
        n
    } else {
        0
    }
}

/// Lo que mide la palabra de `words` con la que empieza `s`, si está entera; 0 si no.
fn word(s: &[u8], words: &[&str]) -> usize {
    words.iter().find(|w| s.starts_with(w.as_bytes()) && !wordy(at(s, w.len()))).map_or(0, |w| w.len())
}

/// Lo que mide la tira de guiones que dice «sin valor» (la sigue un espacio,
/// una barra o el final); 0 si no lo es.
fn dashes(s: &[u8]) -> usize {
    let n = s.iter().take_while(|b| **b == b'-').count();
    if matches!(at(s, n), 0 | b' ' | b'|') {
        n
    } else {
        0
    }
}

/// Lo que tiene color propio vaya donde vaya (una fecha y hora, una posición,
/// un enumerado, TRUE o FALSE, una palabra de alarma o unos guiones sin
/// valor), en ese orden: cuánto mide y su clase; 0 si no es nada de eso.
fn token(s: &[u8]) -> (usize, Class) {
    const ALERTS: &[&str] = &["not SENT", "TIMEOUT", "OFFLINE", "ERROR", "REJECTED", "FAILED"];
    let tries: [(&dyn Fn(&[u8]) -> usize, Class); 7] = [
        (&stamp, Class::Stamp),
        (&geo, Class::Geo),
        (&enumerated, Class::Type),
        (&|s| word(s, &["TRUE"]), Class::Added),
        (&|s| word(s, &["FALSE"]), Class::Removed),
        (&|s| word(s, ALERTS), Class::Alert),
        (&dashes, Class::Dim),
    ];
    tries.iter().find_map(|(f, c)| Some((f(s), *c)).filter(|(n, _)| *n > 0)).unwrap_or((0, Class::Text))
}

/// Marca lo que tiene color propio allí donde empieza una palabra.
fn tokens(line: &[u8], kinds: &mut [Class]) {
    let mut i = 0;
    while i < line.len() {
        let start = i == 0 || !wordy(line[i - 1]);
        let (run, c) = if start { token(&line[i..]) } else { (0, Class::Text) };
        if run > 0 {
            fill(kinds, i, i + run, c);
            i += run;
        } else {
            i += 1;
        }
    }
}

/// Si la línea no tiene más que caracteres de `set` y espacios y, de los primeros, al menos `least`.
fn only(line: &[u8], set: &[u8], least: usize) -> bool {
    let mut count = 0;
    for b in line.iter().filter(|b| **b != b' ') {
        if !set.contains(b) {
            return false;
        }
        count += 1;
    }
    count >= least
}

/// Dónde está, entre `from` y `to`, el signo de dos puntos que separa una
/// clave de su valor: el primero al que sigue un espacio o el final del trozo
/// y que tiene delante una clave con alguna letra y no demasiado larga. `to`
/// si no lo hay.
fn colon(line: &[u8], from: usize, to: usize) -> usize {
    let mut first = from;
    while first < to && line[first] == b' ' {
        first += 1;
    }
    let mut letters = false;
    let mut i = first;
    while i < to && i - first <= KEY_MAX {
        if line[i] == b':' && letters && (i + 1 == to || line[i + 1] == b' ') {
            return i;
        }
        letters |= line[i].is_ascii_alphabetic();
        i += 1;
    }
    to
}

/// Marca las claves y los valores de una línea «clave : valor» (puede traer
/// varias parejas, separadas por «|») y dice si tenía alguna. Sin `kinds`, solo lo dice.
fn pairs(line: &[u8], mut kinds: Option<&mut [Class]>) -> bool {
    let mut any = false;
    let mut from = 0;
    while from < line.len() {
        let mut to = from;
        while to < line.len() && line[to] != b'|' {
            to += 1;
        }
        let c = colon(line, from, to);
        if c < to {
            any = true;
            if let Some(k) = kinds.as_deref_mut() {
                fill(k, from, c, Class::Key);
                fill(k, c, c + 1, Class::Dim);
                fill(k, c + 1, to, Class::Value);
            }
        }
        from = to + 1;
    }
    any
}

/// Lo que mide el nombre del campo ADEXP («-ARCID») con el que empieza `s`, con su guion; 0 si no lo es.
fn field(s: &[u8]) -> usize {
    if at(s, 0) != b'-' || !at(s, 1).is_ascii_uppercase() {
        return 0;
    }
    let mut n = 1;
    while upper(at(s, n)) {
        n += 1;
    }
    if n > 2 && matches!(at(s, n), b' ' | 0) {
        n
    } else {
        0
    }
}

/// Marca los campos de un mensaje ADEXP: sus nombres, sus valores y, más
/// fuerte, el título del mensaje. Lo de antes del primer campo se queda como está.
fn adexp(line: &[u8], kinds: &mut [Class]) {
    let mut value = Class::Text;
    let mut i = 0;
    while i < line.len() {
        let start = i == 0 || matches!(line[i - 1], b' ' | b':');
        let name = if start { field(&line[i..]) } else { 0 };
        if name > 0 {
            fill(kinds, i, i + name, Class::Key);
            value = if line[i..].starts_with(b"-TITLE ") { Class::Heading } else { Class::Value };
            i += name;
        } else {
            kinds[i] = value;
            i += 1;
        }
    }
}

fn lead(line: &[u8]) -> usize {
    line.iter().take_while(|b| **b == b' ').count()
}

/// Si la línea empieza por `least` o más signos `frame` (los asteriscos del
/// título de una sección, los signos de igual del de un apartado), los marca
/// como adorno, a los dos lados, y de la clase `c` el texto que encierran.
fn framed(line: &[u8], kinds: &mut [Class], frame: u8, least: usize, c: Class) -> bool {
    let lead = lead(line);
    let run = line[lead..].iter().take_while(|b| **b == frame).count();
    if run < least {
        return false;
    }
    let mut first = lead + run;
    while first < line.len() && line[first] == b' ' {
        first += 1;
    }
    let mut last = line.len();
    while last > first && (line[last - 1] == frame || line[last - 1] == b' ') {
        last -= 1;
    }
    fill(kinds, 0, line.len(), Class::Dim);
    fill(kinds, first, last, c);
    true
}

/// Si la línea puede ser de los títulos de una tabla: tiene texto, no es un
/// adorno ni «clave : valor» y no empieza por una cifra, como sus filas.
fn texty(line: &[u8]) -> bool {
    let first = at(line, lead(line));
    first != 0 && !first.is_ascii_digit() && !only(line, b"=-|*", 1) && !pairs(line, None)
}

/// Si la línea es de los títulos de las columnas de una tabla: debajo, a no
/// más de HEADER_REACH líneas y sin nada que no sean más títulos por medio,
/// está la raya de signos de igual de la tabla.
fn header(line: &[u8], next: &[String]) -> bool {
    if !texty(line) {
        return false;
    }
    for n in next.iter().take(HEADER_REACH).map(|n| n.as_bytes()) {
        if only(n, b"=-|", RULE_MIN) && n.contains(&b'=') {
            return true;
        }
        if !texty(n) {
            return false;
        }
    }
    false
}

/// Los trozos de color de una línea; `next` son las de debajo (hasta
/// HEADER_REACH), que dicen si esta es de los títulos de una tabla.
pub fn spans(line: &str, next: &[String]) -> Vec<Span> {
    let b = line.as_bytes();
    let mut kinds = vec![Class::Text; b.len()];
    if framed(b, &mut kinds, b'*', STARS_MIN, Class::Heading) {
        // El título de una sección, o una de las líneas de asteriscos que lo rodean.
    } else if only(b, b"=-|", RULE_MIN) {
        fill(&mut kinds, 0, b.len(), Class::Dim);
    } else if framed(b, &mut kinds, b'=', SUBHEAD_MIN, Class::Subhead) {
        // El título de un apartado.
    } else {
        if header(b, next) {
            fill(&mut kinds, 0, b.len(), Class::Header);
        } else if line.contains("-TITLE ") {
            adexp(b, &mut kinds);
        } else {
            pairs(b, Some(&mut kinds));
        }
        // El título de un mensaje ICAO: «(ABI-…».
        let l = lead(b);
        if at(b, l) == b'(' && b[l + 1..].iter().take_while(|c| c.is_ascii_uppercase()).count() >= ICAO_TITLE {
            fill(&mut kinds, l + 1, l + 1 + ICAO_TITLE, Class::Heading);
        }
        tokens(b, &mut kinds);
    }
    // Los trozos seguidos de la misma clase, sin los de texto normal. Todos
    // empiezan y acaban junto a un carácter ASCII: no parten ninguno.
    let mut out = Vec::new();
    let mut i = 0;
    while i < kinds.len() {
        let c = kinds[i];
        let mut j = i + 1;
        while j < kinds.len() && kinds[j] == c {
            j += 1;
        }
        if c != Class::Text {
            out.push(Span { start: i as u32, end: j as u32, cls: c, def: 0 });
        }
        i = j;
    }
    out
}

// ---- las secciones ------------------------------------------------------

/// Si la línea es de asteriscos y nada más: la de arriba o la de abajo del recuadro de una sección.
fn star_line(line: &str) -> bool {
    let n = line.bytes().take_while(|b| *b == b'*').count();
    n >= BANNER_MIN_STARS && line[n..].trim().is_empty()
}

/// El título, si la línea es la del título de un recuadro («******   TÍTULO   ******»).
fn banner_title(line: &str) -> Option<&str> {
    let n = line.bytes().take_while(|b| *b == b'*').count();
    if n < TITLE_MIN_STARS || line.as_bytes().get(n) != Some(&b' ') {
        return None;
    }
    let title = line[n..].trim_end_matches(|c: char| c == '*' || c.is_whitespace()).trim();
    (!title.is_empty()).then_some(title)
}

/// El número y el nombre de la opción del menú de p_show_fp que saca la
/// sección con ese título; None si no está en él.
pub fn menu_option(title: &str) -> Option<(u32, &'static str)> {
    SECTIONS.iter().find(|(t, n, _)| *t == title && *n > 0).map(|(_, n, name)| (*n, *name))
}

/// Cómo se llama una sección: como su opción del menú de p_show_fp
/// («3 History») o, si no está en él, con el título que trae el volcado.
fn label(title: &str) -> String {
    match menu_option(title) {
        Some((n, name)) => format!("{n} {name}"),
        None => title.to_string(),
    }
}

/// Por dónde va una sección en el orden del menú de p_show_fp: por su número
/// de opción (el de delante de su nombre) y, las que no están en él, al final;
/// a igualdad, por su sitio en el fichero.
pub fn menu_key(section: &Symbol) -> (u32, usize) {
    let option = section.name.split(' ').next().and_then(|n| n.parse::<u32>().ok());
    (option.unwrap_or(u32::MAX), section.line)
}

/// Las secciones del volcado: la línea de su título (la de en medio de su
/// recuadro) y su nombre. Dentro de una sección hay recuadros de segundo nivel
/// que no llevan encima la línea de asteriscos: esos no la parten.
pub fn sections(buf: &Buffer) -> Vec<Symbol> {
    let mut out = Vec::new();
    let mut above = buf.line_text(0);
    for line in 1..buf.len_lines() {
        let text = buf.line_text(line);
        if star_line(&above) {
            if let Some(title) = banner_title(&text) {
                out.push(Symbol { line, name: label(title), kind: 4, depth: 0 });
            }
        }
        above = text;
    }
    out
}

/// Si `line` es el título de una sección, hasta dónde llega: la última línea
/// con algo antes del recuadro de la siguiente (lo que se pliega).
pub fn section_end(buf: &Buffer, line: usize) -> Option<usize> {
    if line == 0 || !star_line(&buf.line_text(line - 1)) || banner_title(&buf.line_text(line)).is_none() {
        return None;
    }
    let n = buf.len_lines();
    let mut end = line;
    for j in line + 1..n {
        let text = buf.line_text(j);
        if j > line + 1 && star_line(&text) && banner_title(&buf.line_text(j + 1)).is_some() {
            break;
        }
        if !text.trim().is_empty() {
            end = j;
        }
    }
    (end > line).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un volcado inventado, con lo que hay en uno de verdad.
    const DUMP: &str = "\
****************************************************************************
******                    FP IDENTIFICATION DATA                      ******
****************************************************************************
ACID           : INVEN01
State          : E_ACTUAL        Valid : TRUE    Sent : FALSE
****************************************************************************
******                       FP HISTORY DATA                          ******
****************************************************************************
261201-095000 ABI to LEXB not SENT (LINK OFFLINE)
-TITLE ABI -ARCID INVEN01 -ADEP LEXA
(ABI-INVEN01-LEXA)
****************************************************************************
******                       FP ATSU LIST                             ******
****************************************************************************
====== LOCAL ======
POINT  | LEVEL | TIME
=======|=======|=====
402800N0044500W | 350 | --
";

    fn kinds_of(line: &str, next: &[&str]) -> Vec<(String, Class)> {
        let next: Vec<String> = next.iter().map(|s| s.to_string()).collect();
        spans(line, &next).into_iter().map(|s| (line[s.start as usize..s.end as usize].to_string(), s.cls)).collect()
    }

    #[test]
    fn reconoce_los_fp() {
        assert!(is_fp("26.12.01_095000_vuelo.fp") && is_fp("A.FP"));
        assert!(!is_fp("fp") && !is_fp(".fp") && !is_fp("a.fpx") && !is_fp("a.f"));
        let syn = crate::syntax::Syntaxes::new();
        // Ninguna gramática se lo queda: va aparte.
        assert_eq!(syn.detect("vuelo.fp", ""), syn.plain);
        let ds = crate::syntax::DocSyntax::for_file(&syn, "vuelo.fp", "");
        assert!(ds.fp && ds.syntax == syn.plain);
        assert!(!crate::syntax::DocSyntax::for_file(&syn, "vuelo.c", "").fp);
    }

    #[test]
    fn limpia_los_bytes_de_control() {
        let mut b = b"A\0\0B\r\r\nC\tD\n".to_vec();
        clean(&mut b);
        assert_eq!(b, b"A  B  \nC\tD\n");
        // Todo con CRLF: se queda (y se guarda) así.
        let mut b = b"A\r\nB\0\r\n".to_vec();
        clean(&mut b);
        assert_eq!(b, b"A\r\nB \r\n");
    }

    #[test]
    fn colorea_como_fpview() {
        let title = "******                    FP IDENTIFICATION DATA                      ******";
        assert_eq!(kinds_of(title, &[]).iter().map(|(_, c)| *c).collect::<Vec<_>>(), vec![Class::Dim, Class::Heading, Class::Dim]);
        assert!(kinds_of(title, &[]).iter().any(|(t, c)| t == "FP IDENTIFICATION DATA" && *c == Class::Heading));
        let k = kinds_of("State          : E_ACTUAL        Valid : TRUE    Sent : FALSE", &[]);
        assert!(k.contains(&("State          ".into(), Class::Key)));
        assert!(k.contains(&("E_ACTUAL".into(), Class::Type)));
        assert!(k.contains(&("TRUE".into(), Class::Added)) && k.contains(&("FALSE".into(), Class::Removed)));
        let k = kinds_of("261201-095000 ABI to LEXB not SENT (LINK OFFLINE)", &[]);
        assert!(k.contains(&("261201-095000".into(), Class::Stamp)));
        assert!(k.contains(&("not SENT".into(), Class::Alert)) && k.contains(&("OFFLINE".into(), Class::Alert)));
        let k = kinds_of("-TITLE ABI -ARCID INVEN01 -ADEP LEXA", &[]);
        assert!(k.contains(&("-TITLE".into(), Class::Key)) && k.contains(&(" ABI ".into(), Class::Heading)));
        assert!(k.contains(&("-ARCID".into(), Class::Key)) && k.contains(&(" INVEN01 ".into(), Class::Value)));
        assert!(kinds_of("(ABI-INVEN01-LEXA)", &[]).contains(&("ABI".into(), Class::Heading)));
        assert!(kinds_of("====== LOCAL ======", &[]).contains(&("LOCAL".into(), Class::Subhead)));
        // Los títulos de una tabla, por la raya de debajo.
        assert_eq!(kinds_of("POINT  | LEVEL | TIME", &["=======|=======|====="]), vec![("POINT  | LEVEL | TIME".into(), Class::Header)]);
        assert!(!kinds_of("POINT  | LEVEL | TIME", &["", "=======|=======|====="]).iter().any(|(_, c)| *c == Class::Header));
        assert_eq!(kinds_of("=======|=======|=====", &[]), vec![("=======|=======|=====".into(), Class::Dim)]);
        let k = kinds_of("402800N0044500W | 350 | --", &[]);
        assert!(k.contains(&("402800N0044500W".into(), Class::Geo)) && k.contains(&("--".into(), Class::Dim)));
        // Un carácter de fuera de ASCII no se parte.
        for s in spans("260717-091543 °   ° ", &[]) {
            assert!("260717-091543 °   ° ".is_char_boundary(s.start as usize) && "260717-091543 °   ° ".is_char_boundary(s.end as usize));
        }
    }

    #[test]
    fn secciones_como_en_p_show_fp() {
        let buf = Buffer::new(DUMP);
        let secs: Vec<(usize, String)> = sections(&buf).into_iter().map(|s| (s.line, s.name)).collect();
        assert_eq!(secs, vec![(1, "4 Identification".into()), (6, "3 History".into()), (12, "FP ATSU LIST".into())]);
        // En Navegar, por el número de su opción; las que no están en el menú, al final.
        let mut sorted = sections(&buf);
        sorted.sort_by_key(menu_key);
        assert_eq!(sorted.iter().map(|s| s.line).collect::<Vec<_>>(), vec![6, 1, 12]);
        assert_eq!(section_end(&buf, 1), Some(4));
        assert_eq!(section_end(&buf, 6), Some(10));
        assert_eq!(section_end(&buf, 2), None);
    }

    #[test]
    fn al_abrirlo_sus_secciones_son_los_marcadores() {
        let dir = std::env::temp_dir().join(format!("cid-fp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vuelo_inventado.fp");
        // Con ceros y «\r\r\n», como los de verdad.
        let raw = DUMP.replace("LEXA)", "LEXA)\0\0").replace("-ADEP LEXA\n", "-ADEP LEXA\r\r\n");
        std::fs::write(&path, raw).unwrap();
        let syn = crate::syntax::Syntaxes::new();
        let mut d = crate::doc::Doc::open(1, &path, &syn).unwrap();
        assert!(d.syn.fp && !d.crlf);
        assert_eq!(d.buf.len_lines(), Buffer::new(DUMP).len_lines());
        assert_eq!(d.folds.marks, vec![1, 6, 12]);
        assert_eq!(d.tab_kind(), 2);
        // Se pliega por secciones y se navega por ellas.
        assert_eq!(d.fold_end(6), Some(10));
        assert!(d.syn.ensure(&syn, &d.buf, d.buf.len_lines() - 1, std::time::Duration::from_secs(5)));
        assert_eq!(d.syn.symbols(&d.buf, 4).len(), 3);
        assert_eq!(d.syn.depth(3), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
