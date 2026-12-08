//! El corrector ortográfico, con el `hunspell` del sistema. En los textos
//! (texto plano, Markdown, LaTeX…) mira todo; en el código, solo los
//! comentarios de línea. Las palabras mal escritas se subrayan; el menú del
//! clic derecho trae las sugerencias y «Añadir al diccionario».

use crate::app::{Action, App};
use crate::i18n::tr;
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Spell {
    pub bad: HashSet<String>,
    /// (documento, versión) de lo que hay en `bad`.
    key: Option<(u64, u64)>,
    changed_at: Option<(u64, u64, Instant)>,
    rx: Option<Receiver<Result<HashSet<String>, String>>>,
    pub error: Option<String>,
    told: bool,
}

/// Qué se mira de un fichero: todo, solo lo que va tras un prefijo de comentario, o nada.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scope {
    All,
    Comments(&'static str),
    Nothing,
}

pub fn scope_for(syntax: &str) -> Scope {
    match syntax {
        "Plain Text" | "Texto plano" | "Markdown" | "MultiMarkdown" | "LaTeX" | "TeX" | "reStructuredText" | "Git Commit" | "AsciiDoc" | "Org Mode" => Scope::All,
        "Rust" | "C" | "C++" | "Java" | "JavaScript" | "TypeScript" | "TypeScriptReact" | "JavaScript (Babel)" | "Go" | "C#" | "Swift" | "Kotlin" | "Scala" | "Dart" | "Zig" | "PHP" | "Objective-C" => {
            Scope::Comments("//")
        }
        "Python" | "Shell-Unix-Generic" | "Bourne Again Shell (bash)" | "Ruby" | "Perl" | "YAML" | "TOML" | "Makefile" | "R" | "Nix" | "Fish" | "CMake" | "Dockerfile" | "Julia" | "Elixir" => {
            Scope::Comments("#")
        }
        "Lua" | "SQL" | "Haskell" => Scope::Comments("--"),
        _ => Scope::Nothing,
    }
}

/// Las palabras de una línea que se miran: (desde, hasta) en caracteres, y la palabra.
pub fn words(line: &str, scope: Scope) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = line.chars().collect();
    let start = match scope {
        Scope::All => 0,
        Scope::Nothing => return vec![],
        Scope::Comments(pre) => {
            // El prefijo fuera de comillas.
            let pc: Vec<char> = pre.chars().collect();
            let mut quote: Option<char> = None;
            let mut found = None;
            let mut i = 0;
            while i < chars.len() {
                let c = chars[i];
                match quote {
                    Some(_) if c == '\\' => i += 1,
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == '"' || c == '\'' && pre != "--" && pre != "#" => quote = Some(c),
                    None if chars[i..].starts_with(&pc) => {
                        found = Some(i + pc.len());
                        break;
                    }
                    None => {}
                }
                i += 1;
            }
            match found {
                Some(i) => i,
                None => return vec![],
            }
        }
    };
    let mut out = Vec::new();
    let mut i = start;
    while i < chars.len() {
        if !chars[i].is_alphabetic() {
            i += 1;
            continue;
        }
        let a = i;
        while i < chars.len() && (chars[i].is_alphabetic() || (chars[i] == '\'' && i + 1 < chars.len() && chars[i + 1].is_alphabetic())) {
            i += 1;
        }
        // Lo pegado a números, rutas o código (foo_bar, x.y, a1) no se mira.
        let glued = |k: usize| chars.get(k).is_some_and(|c| c.is_ascii_digit() || *c == '_' || *c == '/' || *c == '\\' || *c == '@');
        if glued(i) || (a > 0 && glued(a - 1)) {
            continue;
        }
        let w: String = chars[a..i].iter().collect();
        let n = w.chars().count();
        // Ni siglas, ni CamelCase, ni letras sueltas.
        if n < 2 || w.chars().skip(1).any(|c| c.is_uppercase()) {
            continue;
        }
        out.push((a, i, w));
    }
    out
}

/// El diccionario personal.
fn personal() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("cid/palabras.dic"))
}

fn hunspell(lang: &str, mode: &str, input: &str) -> Result<String, String> {
    let mut c = Command::new("hunspell");
    c.args([mode, "-i", "utf-8", "-d", lang]);
    if let Some(p) = personal() {
        if !p.exists() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&p, "");
        }
        c.arg("-p").arg(p);
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("hunspell: {e}"))?;
    if let Some(mut si) = child.stdin.take() {
        let data = input.to_string();
        std::thread::spawn(move || {
            let _ = si.write_all(data.as_bytes());
        });
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() || (out.stdout.is_empty() && !err.is_empty()) {
        return Err(if err.is_empty() { format!("hunspell: {}", out.status) } else { err.lines().next().unwrap_or("").to_string() });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Las sugerencias para una palabra.
pub fn suggest(lang: &str, word: &str) -> Vec<String> {
    let Ok(out) = hunspell(lang, "-a", word) else { return vec![] };
    for l in out.lines() {
        if let Some(rest) = l.strip_prefix("& ") {
            if let Some((_, list)) = rest.split_once(": ") {
                return list.split(", ").take(8).map(str::to_string).collect();
            }
        }
    }
    vec![]
}

pub fn lang_default() -> String {
    let l = std::env::var("LANG").unwrap_or_default();
    let l = l.split('.').next().unwrap_or("");
    if l.len() >= 5 { l.to_string() } else { "es_ES".into() }
}

impl App {
    pub fn spell_scope(&self) -> Scope {
        if !self.settings.spell_check {
            return Scope::Nothing;
        }
        match self.doc() {
            Some(d) if !d.is_media() => scope_for(&self.syntax_name(d)),
            _ => Scope::Nothing,
        }
    }

    pub fn spell_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.spell.rx {
            if let Ok(r) = rx.try_recv() {
                self.spell.rx = None;
                match r {
                    Ok(set) => {
                        self.spell.bad = set;
                        self.spell.error = None;
                    }
                    Err(e) => {
                        self.spell.bad.clear();
                        if !self.spell.told {
                            self.spell.told = true;
                            self.say(format!("{}: {e}", tr("Corrector")), true);
                        }
                        self.spell.error = Some(e);
                    }
                }
                ctx.request_repaint();
            }
        }
        let scope = self.spell_scope();
        if scope == Scope::Nothing || self.spell.rx.is_some() {
            return;
        }
        let Some(key) = self.doc().map(|d| (d.id, d.buf.version())) else { return };
        if self.spell.key == Some(key) {
            return;
        }
        // Esperar a que se deje de escribir un momento.
        match self.spell.changed_at {
            Some((id, v, at)) if (id, v) == key => {
                if at.elapsed() < Duration::from_millis(500) {
                    ctx.request_repaint_after(Duration::from_millis(520));
                    return;
                }
            }
            _ => {
                self.spell.changed_at = Some((key.0, key.1, Instant::now()));
                ctx.request_repaint_after(Duration::from_millis(520));
                return;
            }
        }
        self.spell.key = Some(key);
        let Some(d) = self.doc() else { return };
        let mut uniq: HashSet<String> = HashSet::new();
        for i in 0..d.buf.len_lines().min(50_000) {
            for (_, _, w) in words(&d.buf.line_text(i), scope) {
                uniq.insert(w);
            }
        }
        let lang = self.settings.spell_lang.clone();
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let input: String = uniq.into_iter().collect::<Vec<_>>().join("\n");
            let r = hunspell(&lang, "-l", &input).map(|out| out.lines().map(str::to_string).filter(|w| !w.is_empty()).collect());
            let _ = tx.send(r);
            c2.request_repaint();
        });
        self.spell.rx = Some(rx);
    }

    /// Lo del corrector para el menú del clic derecho, si el cursor está en una palabra mal escrita.
    pub fn spell_menu(&self) -> Vec<crate::dialogs::MenuItem> {
        let scope = self.spell_scope();
        let Some(d) = self.doc() else { return vec![] };
        if scope == Scope::Nothing || self.spell.bad.is_empty() {
            return vec![];
        }
        let line = d.buf.line_of(d.caret);
        let ls = d.buf.line_start(line);
        let col = d.caret - ls;
        let Some((a, b, w)) = words(&d.buf.line_text(line), scope).into_iter().find(|(a, b, w)| *a <= col && col <= *b && self.spell.bad.contains(w)) else {
            return vec![];
        };
        let mut items: Vec<crate::dialogs::MenuItem> = suggest(&self.settings.spell_lang, &w)
            .into_iter()
            .map(|s| crate::dialogs::MenuItem::new(&s, "", Action::SpellReplace(ls + a, ls + b, s.clone())))
            .collect();
        if items.is_empty() {
            items.push(crate::dialogs::MenuItem::new("Sin sugerencias", "", Action::SpellReplace(0, 0, String::new())).enabled(false));
        }
        items.push(crate::dialogs::MenuItem::new(&format!("{} «{w}»", tr("Añadir al diccionario")), "", Action::SpellAdd(w)).sep());
        items
    }

    pub fn spell_add(&mut self, w: String) {
        if let Some(p) = personal() {
            let mut text = std::fs::read_to_string(&p).unwrap_or_default();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&w);
            text.push('\n');
            let _ = std::fs::write(&p, text);
        }
        self.spell.bad.remove(&w);
        self.spell.key = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spell_words() {
        let w: Vec<String> = words("Hola mundoo, l'eau HTTP fooBar x a1 foo_bar", Scope::All).into_iter().map(|x| x.2).collect();
        assert_eq!(w, ["Hola", "mundoo", "l'eau"]);
        let w: Vec<String> = words("let s = \"// no\"; // un comentaryo", Scope::Comments("//")).into_iter().map(|x| x.2).collect();
        assert_eq!(w, ["un", "comentaryo"]);
        assert!(words("x = 1", Scope::Comments("#")).is_empty());
        assert_eq!(scope_for("Rust"), Scope::Comments("//"));
    }
}
