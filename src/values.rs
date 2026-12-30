//! Los valores de las variables junto al código, con el depurador parado: al
//! final de cada línea de la función, lo que vale ahora lo que se nombra en
//! ella. Salen de los ámbitos ya abiertos en el panel, sin preguntar más.

use crate::app::App;
use crate::debug::VarRow;
use crate::doc::Doc;
use crate::syntax::{Class, Symbol};
use std::collections::HashMap;

/// Lo que cabe de un valor, y de todos los de una línea.
const ONE: usize = 40;
const ALL: usize = 140;
/// Cuántas líneas se miran hacia atrás, como mucho.
const BACK: usize = 400;

/// Los nombres que valen algo: los de los ámbitos (no lo que llevan dentro) y,
/// si dos se llaman igual, el del ámbito más cercano.
fn known(vars: &[VarRow]) -> HashMap<&str, String> {
    let mut out = HashMap::new();
    for v in vars.iter().filter(|v| v.depth == 1 && !v.value.trim().is_empty()) {
        out.entry(v.name.as_str()).or_insert_with(|| {
            let one = v.value.split_whitespace().collect::<Vec<_>>().join(" ");
            match one.char_indices().nth(ONE) {
                Some((cut, _)) => format!("{}…", &one[..cut]),
                None => one,
            }
        });
    }
    out
}

/// Dónde empieza la función en la que está esa línea.
fn start(symbols: &[Symbol], line: usize) -> usize {
    let f = symbols.iter().filter(|s| s.kind == 1 && s.line <= line).map(|s| s.line).max();
    f.unwrap_or(0).max(line.saturating_sub(BACK))
}

/// Los de una línea, cada nombre una vez y en el orden en que salen. Lo que va
/// en una cadena o un comentario no cuenta, ni los campos (`a.n`, `p->n`).
fn in_line(doc: &Doc, line: usize, known: &HashMap<&str, String>) -> Option<String> {
    let text = doc.buf.line_head(line, 1000);
    let spans = doc.syn.spans(line).unwrap_or(&[]);
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let (mut out, mut seen): (String, Vec<&str>) = (String::new(), vec![]);
    let mut rest = 0;
    while let Some(at) = text[rest..].find(word).map(|k| rest + k) {
        let end = text[at..].find(|c| !word(c)).map_or(text.len(), |k| at + k);
        rest = end;
        let name = &text[at..end];
        let Some(value) = known.get(name).filter(|_| !seen.contains(&name)) else { continue };
        let before = text[..at].trim_end();
        let field = (before.ends_with('.') && !before.ends_with("..")) || before.ends_with("->") || before.ends_with("::");
        let cls = spans.iter().find(|s| s.start as usize <= at && at < s.end as usize).map(|s| s.cls);
        // El `\n` y el `%d` de una cadena llevan otro color que ella.
        let escape = text[..at].ends_with('\\') || (text[..at].ends_with('%') && cls == Some(Class::Constant));
        let quoted = escape || matches!(cls, Some(Class::String | Class::Comment));
        if field || quoted {
            continue;
        }
        seen.push(name);
        if out.chars().count() + name.chars().count() + value.chars().count() > ALL {
            out.push_str(" …");
            break;
        }
        if !out.is_empty() {
            out.push_str("   ");
        }
        out.push_str(&format!("{name} = {value}"));
    }
    (!out.is_empty()).then_some(out)
}

impl App {
    /// Los del documento activo, si el programa está parado en él.
    pub fn debug_values(&mut self) -> Vec<(usize, String)> {
        let path = self.doc().and_then(|d| d.path.clone());
        let Some(stop) = self.exec_line(path.as_ref()).filter(|_| self.settings.debug_values) else { return vec![] };
        self.ensure_symbols();
        let (Some(doc), Some(sess)) = (self.doc(), self.debug.session.as_ref()) else { return vec![] };
        let known = known(&sess.vars);
        if known.is_empty() {
            return vec![];
        }
        let last = stop.min(doc.buf.len_lines().saturating_sub(1));
        (start(&self.symbols, last)..=last).filter_map(|l| Some((l, in_line(doc, l, &known)?))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::{DapKind, DebugCfg, State};

    #[test]
    fn valores_junto_al_codigo() {
        let row = |depth, name: &str, value: &str| VarRow { depth, name: name.into(), value: value.into(), reference: 0, open: false };
        let long = "x".repeat(60);
        let vars =
            [row(0, "Locals", ""), row(1, "n", "3"), row(2, "dentro", "9"), row(1, "s", &long), row(1, "vacio", ""), row(0, "Globals", ""), row(1, "n", "7")];
        let k = known(&vars);
        assert_eq!((k["n"].as_str(), k["s"].chars().count(), k.len()), ("3", ONE + 1, 2));

        let dir = std::env::temp_dir().join(format!("cid-valores-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let src = dir.join("a.c");
        let code = "#include <stdio.h>\nint otra(int n) {\n    return n;\n}\nstruct P { int n; };\nint main(void) {\n    struct P p = {8};\n    int n = 5, d = 2;\n    // n no cuenta\n    int total = n + n + p.n;\n    printf(\"n %d\\n\", p.n);\n    printf(\"%d\\n\", total);\n    return otra(n);\n}\n";
        std::fs::write(&src, code).unwrap();
        let cc = ["cc", "gcc", "clang"].into_iter().find(|c| crate::lsp::in_path(c));
        let (Some(cc), true) = (cc, cfg!(target_os = "linux") && crate::debug::gdb().is_some()) else { return };
        let bin = dir.join("a");
        assert!(crate::sys::command(cc).args(["-g", "-O0", "-o"]).arg(&bin).arg(&src).status().unwrap().success());
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.debug_values = true;
        app.open_path(&src);
        assert!(app.debug_values().is_empty());
        app.debug.breakpoints = [(src.clone(), [(11, Default::default())].into())].into();
        let cfg = DebugCfg { name: "a".into(), kind: DapKind::Gdb, program: bin, args: vec![], cwd: dir.clone(), env: vec![], stop_on_entry: false };
        app.start_debug_cfg(cfg, &ctx);
        let began = std::time::Instant::now();
        let got = loop {
            assert!(began.elapsed().as_secs() < 40, "el depurador no contesta");
            app.debug_tick();
            assert!(app.debug.session.as_ref().unwrap().state != State::Ended, "no ha parado");
            // La lista de funciones se hace a ratos: se espera a que esté entera.
            let v = if app.ensure_symbols() { vec![] } else { app.debug_values() };
            if !v.is_empty() {
                break v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        // Solo la función en la que está, hasta donde está; ni comentarios,
        // ni cadenas, ni el campo `n` de `p` (que no tiene un valor suelto).
        let lines: Vec<usize> = got.iter().map(|g| g.0).collect();
        assert_eq!(lines, [7, 9, 11], "{got:?}");
        assert_eq!(got[0].1, "n = 5   d = 2");
        assert_eq!(got[1].1, "total = 18   n = 5");
        assert_eq!(got[2].1, "total = 18");
        app.settings.debug_values = false;
        assert!(app.debug_values().is_empty());
        app.stop_debug();
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
