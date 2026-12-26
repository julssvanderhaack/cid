//! Pruebas a lo bruto: miles de pulsaciones y cambios al azar (con semillas
//! fijas, para que un fallo se repita) contra el búfer, el editor y el modo
//! Vim. Nada puede hacer caer el programa, el cursor no puede salirse del
//! texto y deshacerlo todo tiene que devolver el texto de partida.

use crate::buffer::Buffer;
use crate::doc::Doc;
use egui::{Event, Key, Modifiers};

/// Un generador pequeño (xorshift): sin dependencias y repetible.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
    pub fn chance(&mut self, pct: usize) -> bool {
        self.below(100) < pct
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

/// Trozos de texto con lo que suele romper: varios bytes por letra, saltos,
/// tabuladores, paréntesis, comillas, emoji compuestos, CRLF.
const BITS: &[&str] = &[
    "a", "b", "x", " ", "  ", "\t", "\n", "\n\n", "\r\n", "ñ", "é", "€", "日本", "👍", "👨‍👩‍👧", "e\u{301}", "(", ")", "{", "}", "[", "]",
    "\"", "'", "`", "<", ">", "/", "*", "#", ";", ":", "fn ", "if ", "let x = 1;", "<div>", "</div>", "//", "\u{200b}", "0", "9",
];

pub fn text(r: &mut Rng, max: usize) -> String {
    let n = r.below(max + 1);
    (0..n).map(|_| *r.pick(BITS)).collect()
}

fn key(key: Key, m: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }
}

/// Un evento cualquiera de los que llegan al editor.
pub fn event(r: &mut Rng, vim_bias: bool) -> Event {
    const KEYS: &[Key] = &[
        Key::Enter, Key::Backspace, Key::Delete, Key::Tab, Key::Escape, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown,
        Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::A, Key::D, Key::Z, Key::Y, Key::X, Key::C, Key::V, Key::L, Key::K,
        Key::Slash, Key::OpenBracket, Key::CloseBracket, Key::R, Key::U, Key::F, Key::B, Key::J, Key::Space,
    ];
    // Letras de órdenes de Vim, para que el modo Vim haga cosas de verdad.
    const VIM: &[&str] = &[
        "h", "j", "k", "l", "w", "b", "e", "W", "B", "E", "0", "^", "$", "g", "G", "f", "t", "F", "T", ";", ",", "%", "{", "}", "d", "c", "y",
        "p", "P", "x", "X", "r", "J", "u", ".", "~", "i", "a", "I", "A", "o", "O", "v", "V", "R", "s", "S", "C", "D", "Y", ">", "<", "=",
        "n", "N", "*", "#", "/", "?", ":", "2", "3", "\"", "q", "@", "m", "'", "`", "z", "Z", "%s/a/b/g", "iw", "aw", "i(", "a{", "i\"",
        "gU", "gu", "g~", "dd", "yy", "cc", "dw", "ciw", "di(", "1", "w\r",
    ];
    let m = Modifiers { ctrl: r.chance(15), shift: r.chance(25), alt: r.chance(3), mac_cmd: false, command: false };
    let m = Modifiers { command: m.ctrl, ..m };
    match r.below(10) {
        0..=3 if vim_bias => Event::Text(r.pick(VIM).to_string()),
        0..=4 => Event::Text(text(r, 3)).clone(),
        5 => Event::Paste(text(r, 12)),
        6 => Event::Copy,
        _ => key(*r.pick(KEYS), m),
    }
}

/// El cursor (y los de más) dentro del texto.
pub fn sane(doc: &Doc) {
    let n = doc.buf.len_chars();
    assert!(doc.caret <= n, "cursor {} fuera del texto ({n})", doc.caret);
    assert!(doc.anchor <= n, "ancla {} fuera del texto ({n})", doc.anchor);
    for (c, a) in &doc.extra {
        assert!(*c <= n && *a <= n, "otro cursor ({c}, {a}) fuera del texto ({n})");
    }
    doc.buf.check();
}

pub fn doc(r: &mut Rng, syn: &crate::syntax::Syntaxes) -> Doc {
    let names = ["t.txt", "t.rs", "t.py", "t.md", "t.html", "t.c", "Makefile", "t.json"];
    let name = *r.pick(&names);
    let mut d = Doc::from_text(1, &text(r, 40).replace('\r', ""), None, name.to_string(), syn);
    d.auto_pairs = r.chance(70);
    let at = r.below(d.buf.len_chars() + 1);
    d.set_caret(at, false);
    d
}

/// Cuántas semillas se prueban (`CID_FUZZ=3000 cargo test` para insistir).
#[cfg(test)]
pub fn rounds() -> u64 {
    std::env::var("CID_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(300)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cambios al azar y luego deshacerlo todo: el texto del principio;
    /// rehacerlo todo: el del final.
    #[test]
    fn buffer_deshacer_y_rehacer() {
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            let start = text(&mut r, 30).replace('\r', "");
            let mut b = Buffer::new(&start);
            b.check();
            for _ in 0..r.below(60) {
                let n = b.len_chars();
                if r.chance(55) {
                    b.insert(r.below(n + 1), &text(&mut r, 4));
                } else {
                    let a = r.below(n + 1);
                    b.delete(a, r.below(n + 1));
                }
                if r.chance(30) {
                    b.break_group();
                }
                if r.chance(10) {
                    b.undo();
                }
                if r.chance(5) {
                    b.redo();
                }
                if r.chance(5) {
                    b.mark_saved();
                }
                b.check();
                for l in 0..b.len_lines() {
                    let _ = b.mark(l);
                }
            }
            let end = b.text();
            let mut steps = 0;
            while b.undo().is_some() {
                steps += 1;
                b.check();
            }
            assert_eq!(b.text(), start, "semilla {seed}: deshacerlo todo");
            for _ in 0..steps {
                b.redo();
                b.check();
            }
            assert_eq!(b.text(), end, "semilla {seed}: rehacerlo todo");
        }
    }

    /// Paso a paso: deshacer y rehacer un paso devuelven el mismo texto con su
    /// mismo número, un número es siempre el mismo texto, lo que dice estar
    /// guardado lo está, y el cursor queda donde estaba el cambio.
    #[test]
    fn cada_paso_de_deshacer_y_rehacer() {
        // Lo que cambia de un texto a otro: el trozo del segundo.
        fn changed(a: &str, b: &str) -> (usize, usize) {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            let room = a.len().min(b.len()) - pre;
            (pre, b.len() - a.iter().rev().zip(b.iter().rev()).take(room).take_while(|(x, y)| x == y).count())
        }
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            // Sin repetir ninguna letra se sabe dónde está cada cambio; en la
            // mitad, además, con saltos de línea (y ahí no se mira el sitio).
            let lines = seed % 2 == 1;
            let mut code = 0x4E00;
            let mut letters = |r: &mut Rng, n: usize| -> String {
                let mut s = String::new();
                for _ in 0..1 + r.below(n) {
                    code += 1;
                    s.push(if lines && r.chance(20) { '\n' } else { char::from_u32(code).unwrap() });
                }
                s
            };
            let mut d = Doc::from_text(1, &letters(&mut r, 30), None, "t.txt".into(), syntaxes());
            let mut texts = std::collections::HashMap::from([(d.buf.state(), d.buf.text())]);
            let mut saved = d.buf.text();
            for step in 0..r.below(80) {
                let n = d.buf.len_chars();
                match r.below(14) {
                    0..=3 => d.type_text(&letters(&mut r, 1)),
                    4 => d.backspace(r.chance(30)),
                    5 => d.delete_forward(r.chance(30)),
                    6 => d.insert_text(&letters(&mut r, 6)),
                    7 => d.set_caret(r.below(n + 1), r.chance(60)),
                    8 => d.add_cursor_at(r.below(n + 1)),
                    9 if d.multi() => d.each(|d| d.type_text(&letters(&mut r, 1))),
                    10 => d.undo(),
                    11 => d.redo(),
                    12 => {
                        d.buf.mark_saved();
                        d.buf.break_group();
                        saved = d.buf.text();
                    }
                    _ => d.delete_selected(),
                }
                sane(&d);
                let who = format!("semilla {seed}, paso {step}");
                let now = d.buf.text();
                let same = texts.entry(d.buf.state()).or_insert_with(|| now.clone());
                assert_eq!(*same, now, "{who}: el número {} era otro texto", d.buf.state());
                assert!(d.buf.dirty() || now == saved, "{who}: dice que está guardado y no lo está");
                if !d.buf.can_undo() || !r.chance(40) {
                    continue;
                }
                // Un paso atrás y otro adelante, cada uno con su cursor.
                let state = d.buf.state();
                d.undo();
                sane(&d);
                let back = d.buf.text();
                assert_eq!(texts.get(&d.buf.state()), Some(&back), "{who}: deshacer lleva a un texto que no se ha visto");
                let (undone, repeated) = (d.caret, d.multi() || lines);
                d.redo();
                sane(&d);
                assert_eq!((d.buf.state(), d.buf.text()), (state, now.clone()), "{who}: deshacer y rehacer");
                if back != now && !repeated {
                    let near = |at: usize, (a, b): (usize, usize)| (a..=b).contains(&at);
                    assert!(near(undone, changed(&now, &back)), "{who}: al deshacer, el cursor en {undone}: {now:?} → {back:?}");
                    assert!(near(d.caret, changed(&back, &now)), "{who}: al rehacer, el cursor en {}: {back:?} → {now:?}", d.caret);
                }
            }
        }
    }

    /// Repite unos eventos sobre un texto; `Err` con el mensaje si algo se cae
    /// o el cursor queda fuera.
    fn replay(name: &str, text: &str, pairs: bool, caret: usize, evs: &[Event], vim: bool) -> Result<Doc, String> {
        let syn = syntaxes();
        let ctx = egui::Context::default();
        let mut d = Doc::from_text(1, text, None, name.to_string(), syn);
        d.auto_pairs = pairs;
        d.set_caret(caret, false);
        let mut v = crate::vim::Vim::default();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for ev in evs {
                let pass = if vim {
                    let o = v.handle(&mut d, ev, &ctx, 20, 0);
                    let _ = v.status();
                    o.pass
                } else {
                    true
                };
                if pass {
                    crate::editor::handle_event(&mut d, ev, &ctx, 20);
                }
                sane(&d);
            }
        }))
        .map_err(|e| e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())?;
        Ok(d)
    }

    fn syntaxes() -> &'static crate::syntax::Syntaxes {
        static S: std::sync::OnceLock<crate::syntax::Syntaxes> = std::sync::OnceLock::new();
        S.get_or_init(crate::syntax::Syntaxes::new)
    }

    /// Lo más corto que sigue fallando: quita eventos (y luego letras del
    /// texto) mientras falle.
    fn shrink(name: &str, text: &str, pairs: bool, caret: usize, evs: Vec<Event>, vim: bool) -> String {
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let mut evs = evs;
        let mut text = text.to_string();
        let mut caret = caret;
        let mut changed = true;
        while changed {
            changed = false;
            let mut i = 0;
            while i < evs.len() {
                let mut t = evs.clone();
                t.remove(i);
                if replay(name, &text, pairs, caret, &t, vim).is_err() {
                    evs = t;
                    changed = true;
                } else {
                    i += 1;
                }
            }
            let chars: Vec<char> = text.chars().collect();
            let mut k = 0;
            let mut cs = chars;
            while k < cs.len() {
                let mut t = cs.clone();
                t.remove(k);
                let s: String = t.iter().collect();
                let c = caret.min(t.len());
                if replay(name, &s, pairs, c, &evs, vim).is_err() {
                    cs = t;
                    text = s;
                    caret = c;
                    changed = true;
                } else {
                    k += 1;
                }
            }
        }
        let msg = replay(name, &text, pairs, caret, &evs, vim).err().unwrap_or_default();
        std::panic::set_hook(quiet);
        format!("{msg}\n  fichero {name}, parejas {pairs}, texto {text:?}, cursor {caret}\n  eventos {evs:?}")
    }

    fn keys_at_random(vim: bool) {
        let trace = std::env::var("CID_FUZZ_TRACE").is_ok();
        for seed in 0..rounds() {
            if trace {
                eprintln!("semilla {seed}");
            }
            let mut r = Rng::new(seed);
            let d = doc(&mut r, syntaxes());
            let (name, start, pairs, caret) = (d.name.clone(), d.buf.text(), d.auto_pairs, d.caret);
            let evs: Vec<Event> = (0..r.below(if vim { 120 } else { 80 })).map(|_| event(&mut r, vim)).collect();
            match replay(&name, &start, pairs, caret, &evs, vim) {
                Ok(mut d) => {
                    // Deshacerlo todo devuelve el texto de partida.
                    d.single_cursor();
                    while d.buf.undo().is_some() {}
                    assert_eq!(d.buf.text(), start, "semilla {seed}: deshacer");
                }
                Err(_) => panic!("semilla {seed}: {}", shrink(&name, &start, pairs, caret, evs, vim)),
            }
        }
    }

    /// Para ver qué hace una semilla: CID_FUZZ_SEED=n cargo test ver_semilla -- --ignored --nocapture
    #[test]
    #[ignore]
    fn ver_semilla() {
        let seed: u64 = std::env::var("CID_FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut r = Rng::new(seed);
        let d = doc(&mut r, syntaxes());
        let evs: Vec<Event> = (0..r.below(120)).map(|_| event(&mut r, true)).collect();
        eprintln!("fichero {}, parejas {}, texto {:?}, cursor {}", d.name, d.auto_pairs, d.buf.text(), d.caret);
        for e in &evs {
            eprintln!("  {e:?}");
        }
        if std::env::var("CID_FUZZ_RUN").is_ok() {
            let _ = replay(&d.name, &d.buf.text(), d.auto_pairs, d.caret, &evs, true);
        }
    }

    /// Pulsaciones al azar en el editor normal.
    #[test]
    fn editor_teclas_al_azar() {
        keys_at_random(false);
    }

    /// Pulsaciones al azar en el modo Vim (y lo que deja pasar, al editor).
    #[test]
    fn vim_teclas_al_azar() {
        keys_at_random(true);
    }

    /// Las órdenes de edición (las del menú Edición y otras) mezcladas con
    /// pulsaciones, varios cursores y plegados.
    #[test]
    fn ordenes_de_edicion_al_azar() {
        use crate::tools::Tool as T;
        const TOOLS: &[T] = &[
            T::ToggleComment, T::MoveUp, T::MoveDown, T::SortLines, T::SortReverse, T::Unique, T::Upper, T::Lower, T::Title, T::JoinLines,
            T::TrimTrailing, T::DeleteLine, T::InsertDate, T::TabsToSpaces, T::SpacesToTabs,
        ];
        let ctx = egui::Context::default();
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            let mut d = doc(&mut r, syntaxes());
            let start = d.buf.text();
            let syntax = *r.pick(&["Rust", "Python", "HTML", "C", "Plain Text", "Markdown", "Makefile", "JSON"]);
            let mut log: Vec<String> = Vec::new();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for _ in 0..r.below(60) {
                    let n = d.buf.len_chars();
                    let what = r.below(22);
                    log.push(format!("{what}"));
                    match what {
                        0..=4 => {
                            let t = *r.pick(TOOLS);
                            log.push(format!("{t:?}"));
                            d.apply_tool(t, syntax);
                        }
                        5 => d.select_all(),
                        6 => d.select_word(r.below(n + 1)),
                        7 => d.select_line(r.below(n + 1)),
                        8 => d.expand_selection(),
                        9 => d.shrink_selection(),
                        10 => d.add_cursor_v(r.chance(50)),
                        11 => d.add_cursor_at(r.below(n + 1)),
                        12 => d.column_select(r.below(d.buf.len_lines()), r.below(6)),
                        13 => d.paste(&text(&mut r, 6)),
                        14 => d.move_part(r.chance(50), r.chance(50)),
                        15 => d.toggle_fold(r.below(d.buf.len_lines())),
                        16 => d.fold_all(r.chance(50)),
                        17 => d.goto_line(r.below(d.buf.len_lines() + 3)),
                        18 => {
                            d.undo();
                        }
                        19 => {
                            d.redo();
                        }
                        _ => {
                            let ev = event(&mut r, false);
                            log.push(format!("{ev:?}"));
                            crate::editor::handle_event(&mut d, &ev, &ctx, 20);
                        }
                    }
                    d.fold_refresh();
                    let _ = d.bracket_pair();
                    let _ = d.stats();
                    sane(&d);
                }
            }));
            if let Err(e) = res {
                let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                panic!("semilla {seed} ({}, {syntax}): {msg}\n  texto {start:?}\n  pasos {log:?}", d.name);
            }
            d.single_cursor();
            while d.buf.undo().is_some() {}
            assert_eq!(d.buf.text(), start, "semilla {seed}: deshacer");
        }
    }

    /// Abrir, escribir y guardar una y otra vez, con cualquier codificación y a
    /// veces con el disco lleno: «guardado» es que en el disco está lo que se
    /// ve; si falla, sigue sin guardar y allí está lo de antes.
    #[test]
    fn abrir_escribir_y_guardar() {
        use crate::textio::Shape;
        let f = std::env::temp_dir().join(format!("cid-guardar-{}.txt", std::process::id()));
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            // (con un salto y una letra que no es ASCII se sabe cómo está escrito)
            let mut disk = "año\n".to_string();
            std::fs::write(&f, &disk).unwrap();
            let mut d = Doc::open(1, &f, syntaxes()).unwrap();
            for step in 0..r.below(30) {
                let who = format!("semilla {seed}, paso {step}");
                let end = d.buf.len_chars();
                match r.below(8) {
                    0..=2 => d.insert_text(&text(&mut r, 4)),
                    3 => {
                        d.set_caret(end, false);
                        d.backspace(false);
                    }
                    4 => d.undo(),
                    5 => {
                        let kind = r.below(5);
                        d.set_shape(Shape { crlf: r.chance(50), bom: kind == 1, latin1: kind == 2, utf16: [0, 0, 0, 1, 2][kind], cr_only: false });
                    }
                    _ => {
                        let full = r.chance(25);
                        crate::fsutil::WRITES_LEFT.set(if full { 0 } else { usize::MAX });
                        let res = d.save_to(&f);
                        crate::fsutil::WRITES_LEFT.set(usize::MAX);
                        assert_eq!(res.is_err(), full, "{who}");
                        if full {
                            assert!(d.buf.dirty() || disk == d.buf.text(), "{who}: dice que está guardado y ha fallado");
                        } else {
                            assert!(!d.buf.dirty(), "{who}");
                            disk = d.buf.text();
                        }
                        let back = Doc::open(2, &f, syntaxes()).unwrap();
                        assert_eq!(back.buf.text(), disk, "{who}: en el disco, con {:?}", d.shape());
                        if !full && disk.contains('\n') && disk.contains('ñ') {
                            assert_eq!(back.shape(), d.shape(), "{who}");
                        }
                        if r.chance(20) {
                            d = back;
                        }
                    }
                }
                sane(&d);
            }
        }
        let _ = std::fs::remove_file(&f);
    }

    /// Lo que lee texto de fuera (Markdown, HTML, CSV, emmet, colores,
    /// comparar, colorear…): con cualquier cosa, sin caerse.
    #[test]
    fn analizadores_con_cualquier_texto() {
        const MORE: &[&str] = &[
            "# ", "## ", "- ", "* ", "1. ", "> ", "```", "~~~", "|", "---", "![a](", "[x](", ")", "**", "_", "<table>", "<tr><td>", "</td>",
            "&amp;", "&#x1F600;", "&#99999999;", "&", "<!--", "-->", "<pre>", "</pre>", "<img src=", ">", "#fff", "#12345678", "rgb(", "1,2,3",
            "hsl(", "%", ",", ";", "\"", "\t", "\n", "\r\n", "ul>li*3", "div.a#b", "+", "^", "*", "$", "{x}", "m10", "p5-10", "$$", "@", "1e400",
            "-0", "1/0", "2026-12-15", "\u{feff}", "\\", "$0", "${1:x}",
        ];
        let mix = |r: &mut Rng| -> String {
            let n = r.below(30);
            (0..n).map(|_| if r.chance(50) { *r.pick(MORE) } else { *r.pick(BITS) }).collect()
        };
        let syn = crate::syntax::Syntaxes::new();
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            let a = mix(&mut r);
            let b = mix(&mut r);
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = crate::preview::markdown_blocks(&a);
                let _ = crate::preview::html_blocks(&a);
                let _ = crate::preview::decode_entities(&a);
                let _ = crate::sheet::parse_csv(&a, false);
                let _ = crate::sheet::parse_csv(&a, true);
                let _ = crate::emmet::expand_html(&a);
                assert!(crate::emmet::expand_html("a*500>b*500>c*500").is_none(), "emmet sin límite");
                assert!(crate::emmet::expand_html(&format!("{}a{}", "(".repeat(5000), ")".repeat(5000))).is_none());
                let _ = crate::emmet::expand_css(&a);
                let _ = crate::emmet::abbreviation(&a);
                let chars: Vec<char> = a.chars().collect();
                for (s, e, c) in crate::decor::find_colors(&a) {
                    assert!(s < e && e <= chars.len(), "color fuera de sitio");
                    let _ = crate::decor::format_color(&chars[s..e].iter().collect::<String>(), c);
                }
                let _ = crate::decor::indent_cols(&a);
                let _ = crate::notes::html_tables(&a, "");
                let _ = crate::notes::tsv_table(&a);
                let _ = crate::complete::snippet_items(&a, "Rust", &[]);
                for col in 0..a.chars().count() + 2 {
                    let _ = crate::code::col_chars(&a, col);
                }
                // Aceptarlo todo da el texto de la derecha; rechazarlo todo, el de la izquierda.
                let norm = |s: &str| s.strip_prefix('\u{feff}').unwrap_or(s).replace("\r\n", "\n").replace('\r', "\n");
                let mut d = crate::diff::DiffView::new("a", &a, "b", &b);
                assert_eq!(d.merged(), norm(&a), "sin revisar: la izquierda");
                d.start_review(r.chance(50));
                let _ = d.review_count();
                d.decide_all(true);
                assert_eq!(d.merged(), norm(&b), "todo aceptado: la derecha");
                d.decide_all(false);
                assert_eq!(d.merged(), norm(&a), "todo rechazado: la izquierda");
                let name = *r.pick(&["t.rs", "t.py", "t.md", "t.html", "t.c", "t.tex", "t.adb", "t.json", "t.sh", "t.txt"]);
                let mut ds = crate::syntax::DocSyntax::for_file(&syn, name, a.lines().next().unwrap_or(""));
                let buf = Buffer::new(&a);
                ds.ensure(&syn, &buf, buf.len_lines(), std::time::Duration::from_secs(5));
                let _ = ds.symbols(&buf, 4);
                let mut doc = Doc::from_text(1, &a, None, name.to_string(), &syn);
                doc.set_caret(r.below(doc.buf.len_chars() + 1), false);
                doc.insert_snippet(&b);
                sane(&doc);
                for l in 0..doc.buf.len_lines() {
                    let _ = crate::decor::sticky_lines(&doc, l, 5);
                    let _ = crate::decor::guide_indent(&doc, l);
                }
                let _ = crate::code::word_at(&doc, doc.caret);
            }));
            if res.is_err() {
                panic!("semilla {seed}: a = {a:?}, b = {b:?}");
            }
        }
    }

    /// Unos ajustes rotos a mano no impiden arrancar.
    #[test]
    fn ajustes_rotos() {
        let s = crate::settings::Settings { font_size: f32::NAN, ui_font_size: f32::INFINITY, agent_width: -1.0, ..Default::default() }.clamped_for_test();
        assert!(s.font_size.is_finite() && s.ui_font_size.is_finite() && s.agent_width > 0.0);
    }
}
