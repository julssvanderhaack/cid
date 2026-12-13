//! Los caracteres que no se ven o que engañan: espacios de anchura cero,
//! controles de dirección (bidi, el ataque «Trojan Source»), espacios raros y
//! letras cirílicas o griegas que parecen latinas metidas en un texto latino.
//! El editor les pone un recuadro y, al pasar el ratón, dice cuál es.

/// Por qué se marca un carácter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Why {
    /// No se ve (anchura cero, control).
    Invisible,
    /// Cambia el sentido del texto.
    Bidi,
    /// Un espacio que no es el normal.
    Space,
    /// Una letra de otro alfabeto que parece latina.
    Confusable,
}

fn bidi(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

fn invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}' | '\u{180E}' | '\u{2028}' | '\u{2029}')
        || (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
}

fn odd_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// Letras cirílicas y griegas que se confunden con latinas.
const LOOKALIKES: &str = "аеорсуххіјѕԁһԛԝӏАВЕЅІЈКМНОРСТХҮУԜαονρτυχιΑΒΕΖΗΙΚΜΝΟΡΤΥΧ";

/// Lo que hay que marcar en una línea: (posición del carácter, carácter, por qué).
pub fn marks(text: &str) -> Vec<(usize, char, Why)> {
    if text.is_ascii() {
        return Vec::new();
    }
    // Para las letras parecidas: solo si en la línea manda el alfabeto latino.
    let latin = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let other = text.chars().filter(|c| c.is_alphabetic() && !c.is_ascii()).count();
    let mostly_latin = latin >= 3 && latin > other * 2;
    let mut out = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let why = if bidi(c) {
            Why::Bidi
        } else if invisible(c) {
            Why::Invisible
        } else if odd_space(c) {
            Why::Space
        } else if mostly_latin && LOOKALIKES.contains(c) {
            Why::Confusable
        } else {
            continue;
        };
        out.push((i, c, why));
    }
    out
}

/// El nombre que se enseña al pasar el ratón.
pub fn describe(c: char, why: Why) -> String {
    let name = match c {
        '\u{200B}' => "espacio de anchura cero",
        '\u{200C}' => "separador de anchura cero",
        '\u{200D}' => "unión de anchura cero",
        '\u{2060}' => "unión de palabra",
        '\u{FEFF}' => "marca de orden de bytes (BOM)",
        '\u{00AD}' => "guion opcional",
        '\u{2028}' => "separador de línea",
        '\u{2029}' => "separador de párrafo",
        '\u{202A}' => "empieza de izquierda a derecha (LRE)",
        '\u{202B}' => "empieza de derecha a izquierda (RLE)",
        '\u{202C}' => "fin del cambio de sentido (PDF)",
        '\u{202D}' => "fuerza izquierda a derecha (LRO)",
        '\u{202E}' => "fuerza derecha a izquierda (RLO)",
        '\u{2066}' => "aislado de izquierda a derecha (LRI)",
        '\u{2067}' => "aislado de derecha a izquierda (RLI)",
        '\u{2068}' => "aislado según el texto (FSI)",
        '\u{2069}' => "fin del aislado (PDI)",
        '\u{200E}' => "marca de izquierda a derecha",
        '\u{200F}' => "marca de derecha a izquierda",
        '\u{00A0}' => "espacio duro (no separable)",
        '\u{202F}' => "espacio duro estrecho",
        '\u{3000}' => "espacio ideográfico",
        _ => match why {
            Why::Invisible => "carácter invisible",
            Why::Bidi => "control de dirección",
            Why::Space => "espacio especial",
            Why::Confusable => "",
        },
    };
    if why == Why::Confusable {
        let alpha = if ('\u{0370}'..='\u{03FF}').contains(&c) { "griega" } else { "cirílica" };
        return format!("U+{:04X} «{c}»: {} {alpha}, parece latina", c as u32, crate::i18n::tr("letra"));
    }
    format!("U+{:04X}: {}", c as u32, crate::i18n::tr(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marca_lo_que_engaña() {
        assert!(marks("let x = 1;").is_empty());
        let m = marks("let a\u{200B}b = \"\u{202E}txt\";");
        assert_eq!(m.iter().map(|x| x.2).collect::<Vec<_>>(), vec![Why::Invisible, Why::Bidi]);
        assert_eq!(m[0].0, 5);
        // Una «а» cirílica en medio de un nombre latino.
        let m = marks("if usuаrio == admin {");
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].2, Why::Confusable);
        // Un texto en ruso no se marca entero.
        assert!(marks("привет мир, как дела").is_empty());
        assert!(marks("precio:\u{00A0}10").iter().all(|m| m.2 == Why::Space));
        assert!(describe('\u{202E}', Why::Bidi).contains("U+202E"));
    }
}
