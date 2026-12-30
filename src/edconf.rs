//! `.editorconfig`: cómo quiere el proyecto sus ficheros (la sangría, el fin de
//! línea, los espacios del final y la codificación). Manda sobre los ajustes
//! de Cid, que solo valen para lo que el proyecto no dice.

use crate::doc::Doc;
use std::collections::HashMap;
use std::path::Path;

/// Lo que pide el proyecto para un fichero; `None`, lo que no dice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conf {
    /// Con tabuladores o con espacios.
    tabs: Option<bool>,
    size: Option<usize>,
    /// `lf`, `crlf` o `cr`.
    eol: Option<String>,
    pub trim: Option<bool>,
    newline: Option<bool>,
    charset: Option<String>,
}

impl Conf {
    /// Los de la carpeta del fichero y las de encima, hasta uno con
    /// `root = true`; el más cercano manda.
    pub fn of(path: &Path) -> Self {
        let mut found = Vec::new();
        for dir in path.ancestors().skip(1) {
            let Ok(bytes) = std::fs::read(dir.join(".editorconfig")) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let Ok(rel) = path.strip_prefix(dir) else { continue };
            let (root, props) = read(&text, &rel.to_string_lossy().replace('\\', "/"));
            found.push(props);
            if root {
                break;
            }
        }
        let mut all = HashMap::new();
        for p in found.into_iter().rev() {
            all.extend(p);
        }
        Self::from_props(&all)
    }

    fn from_props(p: &HashMap<String, String>) -> Self {
        let get = |k: &str| p.get(k).map(String::as_str).filter(|v| *v != "unset");
        let yes = |k: &str| get(k).and_then(|v| v.parse::<bool>().ok());
        let num = |k: &str| get(k).and_then(|v| v.parse::<usize>().ok()).filter(|n| (1..=16).contains(n));
        let among = |k: &str, all: &[&str]| get(k).filter(|v| all.contains(v)).map(str::to_string);
        Conf {
            tabs: among("indent_style", &["tab", "space"]).map(|v| v == "tab"),
            size: num("indent_size").or_else(|| num("tab_width")),
            eol: among("end_of_line", &["lf", "crlf", "cr"]),
            trim: yes("trim_trailing_whitespace"),
            newline: yes("insert_final_newline"),
            charset: among("charset", &["utf-8", "utf-8-bom", "latin1", "utf-16le", "utf-16be"]),
        }
    }

    /// La sangría, sabiendo la que ya tiene el fichero.
    pub fn indent(&self, now: &str) -> String {
        let spaces = |n: usize| " ".repeat(n);
        match (self.tabs, self.size) {
            (Some(true), _) => "\t".into(),
            (Some(false), Some(n)) => spaces(n),
            (Some(false), None) if now == "\t" => spaces(4),
            (None, Some(n)) if now != "\t" => spaces(n),
            _ => now.into(),
        }
    }

    /// Antes de guardar: el salto del final, el fin de línea y la codificación.
    /// (`insert_final_newline = false` no quita el que haya: casi siempre
    /// quiere decir «me da igual», y así lo leen los demás editores.)
    pub fn prepare(&self, doc: &mut Doc) {
        let end = doc.buf.len_chars();
        if self.newline == Some(true) && end > 0 && doc.buf.char_at(end - 1) != Some('\n') {
            let (caret, anchor) = (doc.caret, doc.anchor);
            doc.buf.break_group();
            doc.replace_range(end, end, "\n");
            doc.buf.break_group();
            (doc.caret, doc.anchor) = (caret, anchor);
        }
        let mut s = doc.shape();
        if let Some(eol) = &self.eol {
            (s.crlf, s.cr_only) = (eol == "crlf", eol == "cr");
        }
        if let Some(c) = &self.charset {
            let utf16 = match c.as_str() {
                "utf-16le" => 1,
                "utf-16be" => 2,
                _ => 0,
            };
            // Si algo no cabe en Latin-1, se queda como estaba.
            if c != "latin1" || crate::textio::fits_latin1(doc.buf.rope()) {
                (s.bom, s.latin1, s.utf16) = (c == "utf-8-bom", c == "latin1", utf16);
            }
        }
        doc.set_shape(s);
    }
}

/// Lo que dice un `.editorconfig` para un fichero (con su ruta desde ahí), y si es el de arriba del todo.
fn read(text: &str, rel: &str) -> (bool, HashMap<String, String>) {
    let (mut root, mut props) = (false, HashMap::new());
    // Antes de la primera sección solo vale `root`.
    let mut on: Option<bool> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(glob) = line.strip_prefix('[').and_then(|l| l.rfind(']').map(|k| &l[..k])) {
            on = Some(matches(glob, rel));
            continue;
        }
        let Some((k, v)) = line.split_once(['=', ':']) else { continue };
        // Un comentario detrás del valor: ya no es del formato, pero los hay.
        let v = v.split([' ', '\t']).find(|w| !w.is_empty()).unwrap_or("");
        let (k, v) = (k.trim().to_lowercase(), v.to_lowercase());
        match on {
            None if k == "root" => root = v == "true",
            Some(true) => {
                props.insert(k, v);
            }
            _ => {}
        }
    }
    (root, props)
}

fn matches(glob: &str, rel: &str) -> bool {
    // Sin «/», en cualquier carpeta; con ella, desde la del `.editorconfig`.
    let pat = if glob.contains('/') { to_regex(glob.trim_start_matches('/')) } else { format!("(?:.*/)?{}", to_regex(glob)) };
    regex::Regex::new(&format!("^(?:{pat})$")).is_ok_and(|re| re.is_match(rel))
}

/// Dónde se cierra la llave que se abre en `at`, y si lleva alguna coma suya.
fn brace(g: &[char], at: usize) -> Option<(usize, bool)> {
    let (mut depth, mut comma, mut i) = (0, false, at);
    while i < g.len() {
        match g[i] {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' if depth == 1 => return Some((i, comma)),
            '}' => depth -= 1,
            ',' if depth == 1 => comma = true,
            _ => {}
        }
        i += 1;
    }
    None
}

fn to_regex(glob: &str) -> String {
    let g: Vec<char> = glob.chars().collect();
    let mut out = String::new();
    let mut open = 0;
    let lit = |out: &mut String, c: char| out.push_str(&regex::escape(&c.to_string()));
    let mut i = 0;
    while i < g.len() {
        let c = g[i];
        match c {
            '\\' if i + 1 < g.len() => {
                i += 1;
                lit(&mut out, g[i]);
            }
            // «/**/» vale también por una sola «/».
            '/' if g[i..].starts_with(&['/', '*', '*', '/']) => {
                out.push_str("/(?:.*/)?");
                i += 3;
            }
            '*' if g.get(i + 1) == Some(&'*') => {
                out.push_str(".*");
                i += 1;
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => match g[i + 1..].iter().position(|c| *c == ']').map(|k| i + 1 + k) {
                Some(end) if end > i + 1 && !g[i..end].contains(&'/') => {
                    let not = matches!(g[i + 1], '!' | '^');
                    out.push_str(if not { "[^/" } else { "[" });
                    for (k, c) in g[i + 1 + not as usize..end].iter().enumerate() {
                        // El guion hace un tramo, menos al empezar.
                        if *c == '-' && k > 0 {
                            out.push('-');
                        } else {
                            lit(&mut out, *c);
                        }
                    }
                    out.push(']');
                    i = end;
                }
                _ => lit(&mut out, c),
            },
            '{' => match brace(&g, i) {
                Some((_, true)) => {
                    out.push_str("(?:");
                    open += 1;
                }
                Some((end, false)) => {
                    let inside: String = g[i + 1..end].iter().collect();
                    let ends = inside.split_once("..").and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)));
                    match ends {
                        Some((a, b)) if a.abs_diff(b) <= 1000 => {
                            let all: Vec<String> = (a.min(b)..=a.max(b)).map(|n| n.to_string()).collect();
                            out.push_str(&format!("(?:{})", all.join("|")));
                        }
                        // Una llave sin comas es una llave.
                        _ => out.push_str(&format!("\\{{{}\\}}", to_regex(&inside))),
                    }
                    i = end;
                }
                None => lit(&mut out, c),
            },
            ',' if open > 0 => out.push('|'),
            '}' if open > 0 => {
                out.push(')');
                open -= 1;
            }
            _ => lit(&mut out, c),
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    #[test]
    fn a_que_ficheros_se_refiere() {
        for (glob, yes, no) in [
            ("*", &["a.c", "x/y.c", ".oculto"][..], &[][..]),
            ("*.c", &["a.c", "x/y/a.c"], &["a.cc", "a.c/x"]),
            ("*.{c,h}", &["a.c", "x/a.h"], &["a.cpp", "a.{c,h}"]),
            ("*.{c,{h,hh}pp}", &["a.c", "a.hpp", "a.hhpp"], &["a.pp"]),
            ("/Makefile", &["Makefile"], &["x/Makefile"]),
            ("src/*.rs", &["src/a.rs"], &["src/x/a.rs", "x/src/a.rs"]),
            ("src/**.rs", &["src/a.rs", "src/x/a.rs"], &["a.rs"]),
            ("a/**/b", &["a/b", "a/x/b", "a/x/y/b"], &["ab"]),
            ("[ab].txt", &["a.txt", "b.txt"], &["c.txt"]),
            ("[!a-c].txt", &["d.txt"], &["a.txt", "b.txt"]),
            ("v{1..3}.md", &["v1.md", "v3.md"], &["v4.md", "v1..3.md"]),
            ("{uno}.md", &["{uno}.md"], &["uno.md"]),
            ("{suelta", &["{suelta"], &["suelta"]),
            ("a?.c", &["ab.c"], &["a.c"]),
            ("\\*.c", &["*.c"], &["a.c"]),
        ] {
            for y in yes {
                assert!(matches(glob, y), "{glob} {y}");
            }
            for n in no {
                assert!(!matches(glob, n), "{glob} {n}");
            }
        }
    }

    #[test]
    fn respeta_el_editorconfig() {
        let dir = std::env::temp_dir().join(format!("cid-edconf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let put = |n: &str, t: &[u8]| std::fs::write(dir.join(n), t).unwrap();
        let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
        put(
            ".editorconfig",
            b"root = true\nindent_size = 7\n\n[*]\nIndent_Style = Space\nindent_size = 2 ; dos\nend_of_line = lf\ninsert_final_newline = true\ntrim_trailing_whitespace = true\ncharset = utf-8\n\n[*.md]\ntrim_trailing_whitespace = false\ninsert_final_newline = false\n[Makefile]\nindent_style = tab\n[*.bat]\nend_of_line = crlf\ncharset = latin1\n[*.txt]\ncharset = utf-8-bom\n",
        );
        put("sub/.editorconfig", b"[*.c]\nindent_size = 8\nend_of_line = unset\n");
        put("a.c", b"int a;  \r\n    int b;");
        put("sub/b.c", b"int a;\r\n");
        put("n.md", b"dos  \nfin");
        put("Makefile", b"");
        put("x.bat", "ma\u{f1}ana\n".as_bytes());
        put("t.txt", b"hola\n");
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.trim_on_save = false;
        app.settings.format_on_save = false;
        let mut indents = Vec::new();
        for n in ["a.c", "sub/b.c", "n.md", "Makefile", "x.bat", "t.txt"] {
            app.open_path(&dir.join(n));
            indents.push(app.doc().unwrap().indent.clone());
            // Abrir no cambia nada; al guardar, sí.
            assert!(!app.doc().unwrap().dirty());
            assert!(app.save_doc_pub(app.active));
        }
        assert_eq!(indents, ["  ", "        ", "  ", "\t", "  ", "  "]);
        assert_eq!(read("a.c"), b"int a;\n    int b;\n");
        assert_eq!(read("sub/b.c"), b"int a;\r\n");
        assert_eq!(read("n.md"), b"dos  \nfin");
        assert_eq!(read("Makefile"), b"");
        assert_eq!(read("x.bat"), b"ma\xf1ana\r\n");
        assert_eq!(read("t.txt"), b"\xEF\xBB\xBFhola\n");

        // Lo que no cabe en Latin-1 no se pierde.
        app.open_path(&dir.join("x.bat"));
        app.doc_mut().unwrap().replace_range(0, 0, "語");
        assert!(app.save_doc_pub(app.active));
        assert_eq!(read("x.bat"), "語ma\u{f1}ana\r\n".as_bytes());

        // Guardar solo no toca la línea en la que se está escribiendo.
        app.open_path(&dir.join("a.c"));
        let d = app.doc_mut().unwrap();
        d.replace_range(0, 0, "x  \ny  ");
        app.quiet_save = true;
        assert!(app.save_doc_pub(app.active));
        app.quiet_save = false;
        assert!(read("a.c").starts_with(b"x\ny  int a;"));

        // Al cambiar el `.editorconfig`, lo abierto se entera.
        app.open_path(&dir.join("sub/.editorconfig"));
        let d = app.doc_mut().unwrap();
        d.select_all();
        let end = d.buf.len_chars();
        d.replace_range(0, end, "[*.c]\nindent_size = 3\n");
        assert!(app.save_doc_pub(app.active));
        let of = |app: &App, n: &str| app.docs.iter().find(|d| d.name == n).unwrap().indent.clone();
        assert_eq!((of(&app, "b.c"), of(&app, "a.c")), ("   ".into(), "  ".into()));
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
