//! Las sugerencias de la IA mientras se escribe código (el botón de la IA en
//! la barra de abajo las enciende y las apaga). Al dejar de escribir un
//! momento con el cursor al final de una línea, se le pasa al agente elegido
//! en la barra (Claude Code o GitHub Copilot: solo trabaja una IA), sin
//! herramientas y sin guardar la sesión, lo de alrededor del cursor, y lo
//! que propone se ve en gris detrás del cursor: Tab lo pone y Esc (o seguir
//! escribiendo) lo quita.
//!
//! Mientras están encendidas, en los ficheros de código hacen el papel de la
//! lista de sugerencias (que sigue a mano con Ctrl+Espacio).

use crate::doc::Doc;
use std::io::Write;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Cuánto se espera sin teclear antes de preguntar.
const PAUSE: Duration = Duration::from_millis(650);
/// Lo que se le enseña de antes y de después del cursor (líneas).
const BEFORE: usize = 120;
const AFTER: usize = 40;
/// Lo más largo que se enseña de una sugerencia (líneas).
const MAX_LINES: usize = 12;
/// A Copilot el código le va en la orden (no lee la entrada): como mucho
/// esto, que la línea de órdenes tiene tope (en Windows, muy bajo).
const COPILOT_MAX: usize = if cfg!(windows) { 6_000 } else { 60_000 };

/// Lo propuesto para un sitio de un documento.
#[derive(Clone, Debug)]
pub struct Ghost {
    pub doc: u64,
    pub version: u64,
    pub pos: usize,
    pub text: String,
}

struct Pending {
    doc: u64,
    version: u64,
    pos: usize,
    rx: Receiver<Result<String, String>>,
    /// Al dejarla (se ha escrito otra cosa, se apaga…), la CLI se para:
    /// si no, cada pausa al escribir dejaba otra en marcha hasta acabar.
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Lo más que se espera a la CLI.
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct AiSuggest {
    pub ghost: Option<Ghost>,
    /// Lo último que ha fallado (no se encuentra la CLI…), para el botón.
    pub error: Option<String>,
    due: Option<(Instant, u64, u64, usize)>,
    pending: Option<Pending>,
}

impl AiSuggest {
    /// Hay una pregunta en marcha.
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Se ha escrito: lo de antes ya no vale, y se pregunta tras una pausa.
    pub fn typed(&mut self, doc: &Doc) {
        self.ghost = None;
        // Lo que se estaba pidiendo ya no vale: se para.
        self.pending = None;
        self.due = Some((Instant::now() + PAUSE, doc.id, doc.buf.version(), doc.caret));
    }

    pub fn clear(&mut self) {
        self.ghost = None;
        self.due = None;
        self.pending = None;
    }

    /// Lo que se ve ahora en `doc` (si sigue en su sitio).
    pub fn shown(&self, doc: &Doc) -> Option<&Ghost> {
        self.ghost.as_ref().filter(|g| g.doc == doc.id && g.version == doc.buf.version() && g.pos == doc.caret && !doc.multi() && doc.selection().is_none())
    }

    /// Lo que se ve en gris: lo propuesto y, si no los trae él, los cierres
    /// que ya había detrás del cursor (el editor tapa el resto de la línea).
    pub fn display(&self, doc: &Doc) -> Option<String> {
        let g = self.shown(doc)?;
        let rest = rest_of_line(doc);
        Some(if covers(&g.text, &rest) { g.text.clone() } else { format!("{}{rest}", g.text) })
    }

    /// Pone lo propuesto en el texto (Tab). Devuelve si había algo. Si ya
    /// trae los cierres que había detrás del cursor (el `)` que puso el
    /// editor al abrir), los sustituye: si no, quedaban repetidos.
    pub fn accept(&mut self, doc: &mut Doc) -> bool {
        let Some(g) = self.shown(doc).cloned() else { return false };
        self.ghost = None;
        let rest = rest_of_line(doc);
        doc.buf.break_group();
        if covers(&g.text, &rest) {
            let (start, end) = (doc.caret, doc.caret + rest.chars().count());
            doc.replace_range(start, end, &g.text);
        } else {
            doc.insert_text(&g.text);
        }
        doc.buf.break_group();
        true
    }

    /// Cada fotograma: pregunta cuando toca y recoge la respuesta.
    /// `copilot`: las pide a GitHub Copilot; si no, a Claude Code.
    pub fn tick(&mut self, doc: Option<&Doc>, copilot: bool, cli: &str, model: &str, root: &std::path::Path, syntax: &str, ctx: &egui::Context) {
        if let Some(p) = &self.pending {
            match p.rx.try_recv() {
                Ok(r) => {
                    let p = self.pending.take().unwrap();
                    match r {
                        Ok(text) if !text.is_empty() => {
                            self.error = None;
                            self.ghost = Some(Ghost { doc: p.doc, version: p.version, pos: p.pos, text });
                        }
                        Ok(_) => self.error = None,
                        Err(e) if e.is_empty() => {}
                        Err(e) => self.error = Some(e),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.pending = None,
            }
        }
        let Some(doc) = doc else { return };
        let Some((when, id, version, pos)) = self.due else { return };
        if id != doc.id || version != doc.buf.version() || pos != doc.caret {
            // Se ha movido o cambiado: espera a que se vuelva a escribir.
            if id != doc.id || pos != doc.caret {
                self.due = None;
            }
            return;
        }
        let now = Instant::now();
        if now < when {
            ctx.request_repaint_after(when - now);
            return;
        }
        self.due = None;
        if !at_line_end(doc) || doc.multi() || doc.selection().is_some() {
            return;
        }
        let found = if copilot { crate::agent::find_copilot_cli(cli) } else { crate::agent::find_cli(cli) };
        let Some(cli) = found else {
            self.error = Some(crate::i18n::tr(if copilot { "No se encuentra GitHub Copilot CLI" } else { "No se encuentra Claude Code" }).into_owned());
            return;
        };
        let mut cmd = if copilot { crate::sys::command(&cli) } else { crate::agent::claude::command(&cli) };
        // La sesión de Copilot que deja la pregunta (se borra al acabar).
        let mut session_dir = None;
        let prompt = if copilot {
            let p = prompt(doc, syntax, COPILOT_MAX);
            // Sin herramientas, sin sus instrucciones del proyecto y fuera
            // de él (en una carpeta aparte): solo contesta.
            let id = crate::agent::new_uuid();
            cmd.arg("-p").arg(&p).args(["--silent", "--stream", "off", "--available-tools", "--no-custom-instructions", "--no-ask-user", "--session-id", &id]);
            if !model.trim().is_empty() {
                cmd.args(["--model", model.trim()]);
            }
            let dir = std::env::temp_dir().join("cid-copilot");
            let _ = std::fs::create_dir_all(&dir);
            cmd.current_dir(&dir).stdin(Stdio::null());
            session_dir = crate::sys::home().map(|h| std::env::var_os("COPILOT_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| h.join(".copilot")).join("session-state").join(&id));
            None
        } else {
            cmd.args(["-p", "--output-format", "text", "--tools", "", "--no-session-persistence"]);
            cmd.args(["--model", if model.trim().is_empty() { "haiku" } else { model.trim() }]);
            cmd.current_dir(root).stdin(Stdio::piped());
            Some(prompt(doc, syntax, usize::MAX))
        };
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        let line_before = {
            let (line, col) = doc.buf.line_col(doc.caret);
            doc.buf.line_text(line).chars().take(col).collect::<String>()
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::spawn(move || {
            let r = (|| {
                let mut child = cmd.spawn().map_err(|e| e.to_string())?;
                if let (Some(mut si), Some(prompt)) = (child.stdin.take(), prompt) {
                    let _ = si.write_all(prompt.as_bytes());
                }
                // La salida, leída aparte (si no, una salida larga la bloquearía).
                let read = |r: Option<Box<dyn std::io::Read + Send>>| {
                    std::thread::spawn(move || {
                        let mut v = Vec::new();
                        if let Some(mut r) = r {
                            let _ = r.read_to_end(&mut v);
                        }
                        v
                    })
                };
                let out = read(child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>));
                let err = read(child.stderr.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>));
                let start = Instant::now();
                let status = loop {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) || start.elapsed() > TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(String::new());
                    }
                    match child.try_wait() {
                        Ok(Some(st)) => break st,
                        Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                        Err(e) => return Err(e.to_string()),
                    }
                };
                let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
                if !status.success() {
                    let err = String::from_utf8_lossy(&err);
                    return Err(err.trim().lines().last().unwrap_or("error").to_string());
                }
                Ok(clean(&String::from_utf8_lossy(&out), &line_before))
            })();
            if let Some(d) = session_dir {
                // Que no llene el historial de Copilot (aparte de esperar a
                // que lo acabe de escribir).
                std::thread::sleep(Duration::from_millis(300));
                let _ = std::fs::remove_dir_all(d);
            }
            let _ = tx.send(r);
            c2.request_repaint();
        });
        // (la de antes, si la había, se para al soltarla aquí)
        self.pending = Some(Pending { doc: doc.id, version: doc.buf.version(), pos: doc.caret, rx, cancel });
    }
}

/// Lo que hay detrás del cursor en su línea (si se pregunta, solo cierres:
/// ver `at_line_end`).
fn rest_of_line(doc: &Doc) -> String {
    let (line, col) = doc.buf.line_col(doc.caret);
    doc.buf.line_text(line).chars().skip(col).collect::<String>().trim_end_matches(['\n', '\r']).to_string()
}

/// La sugerencia ya cierra lo que cierra `rest`: los paréntesis que deja sin
/// abrir son justo esos, cada comilla va un número impar de veces y lo demás
/// (`;`, `,`) también lo lleva.
fn covers(text: &str, rest: &str) -> bool {
    let need: Vec<char> = rest.chars().filter(|c| !c.is_whitespace()).collect();
    if need.is_empty() {
        return false;
    }
    let mut stack: Vec<char> = Vec::new();
    let mut unmatched: Vec<char> = Vec::new();
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => stack.push(c),
            ')' | ']' | '}' => {
                let open = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.last() == Some(&open) {
                    stack.pop();
                } else {
                    unmatched.push(c);
                }
            }
            _ => {}
        }
    }
    let brackets: Vec<char> = need.iter().copied().filter(|c| matches!(c, ')' | ']' | '}')).collect();
    brackets == unmatched && need.iter().all(|c| match c {
        ')' | ']' | '}' => true,
        '"' | '\'' => text.matches(*c).count() % 2 == 1,
        _ => text.contains(*c),
    })
}

/// El cursor está al final de la línea (o solo le siguen cierres: `)`, `]`…);
/// vale también una línea nueva con solo la sangría.
fn at_line_end(doc: &Doc) -> bool {
    let (line, col) = doc.buf.line_col(doc.caret);
    let text = doc.buf.line_text(line);
    let before: String = text.chars().take(col).collect();
    let rest: String = text.chars().skip(col).collect();
    (line > 0 || !before.trim().is_empty()) && rest.chars().all(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}' | ';' | ',' | '"' | '\''))
}

/// Lo que se le pregunta: como mucho `max` bytes de código (lo de antes del
/// cursor pesa más que lo de después).
fn prompt(doc: &Doc, syntax: &str, max: usize) -> String {
    let (line, _) = doc.buf.line_col(doc.caret);
    let first = line.saturating_sub(BEFORE);
    let last = (line + AFTER).min(doc.buf.len_lines().saturating_sub(1));
    let mut before = doc.buf.slice(doc.buf.line_start(first), doc.caret);
    let mut after = doc.buf.slice(doc.caret, doc.buf.line_end(last));
    if before.len() + after.len() > max {
        let keep_after = (max / 4).min(after.len());
        let keep_before = max - keep_after;
        if before.len() > keep_before {
            let mut cut = before.len() - keep_before;
            while !before.is_char_boundary(cut) {
                cut += 1;
            }
            before = before[cut..].to_string();
        }
        if after.len() > keep_after {
            let mut cut = keep_after;
            while !after.is_char_boundary(cut) {
                cut -= 1;
            }
            after.truncate(cut);
        }
    }
    let name = doc.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| doc.name.clone());
    format!(
        "Eres el autocompletado de un editor de código. Fichero: {name} ({syntax}).\n\
         Escribe SOLO el texto que va justo en <CURSOR>: la continuación más probable \
         (como mucho {MAX_LINES} líneas), sin repetir lo que ya hay antes ni después, \
         sin explicaciones y sin bloques ```. Si no hay nada claro que añadir, no escribas nada.\n\n\
         <CODIGO>\n{before}<CURSOR>{after}\n</CODIGO>\n"
    )
}

/// Lo que contesta, limpio: sin ``` ni lo que repite de la línea del cursor.
fn clean(raw: &str, line_before: &str) -> String {
    let mut t = raw.trim_end().to_string();
    if t.trim_start().starts_with("```") {
        let mut lines: Vec<&str> = t.trim_start().lines().collect();
        lines.remove(0);
        if lines.last().is_some_and(|l| l.trim_start().starts_with("```")) {
            lines.pop();
        }
        t = lines.join("\n");
    }
    t = t.replace("<CURSOR>", "");
    // Si empieza por lo que ya está escrito en la línea, eso sobra (también
    // la sangría, si la línea solo tiene eso).
    let lb = line_before.trim_start();
    if lb.is_empty() && !line_before.is_empty() {
        if let Some(rest) = t.strip_prefix(line_before) {
            t = rest.to_string();
        }
    } else if !lb.is_empty() {
        if let Some(rest) = t.trim_start().strip_prefix(lb) {
            t = rest.to_string();
        }
    }
    let lines: Vec<&str> = t.lines().take(MAX_LINES).collect();
    let t = lines.join("\n");
    if t.trim().is_empty() {
        String::new()
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cierres_que_ya_estan() {
        // println!(|) y propone «"{}", total);»: el `)` ya va en ella.
        assert!(covers("\"{}\", total);", ")"));
        // bar(|) y propone «foo(a)»: el `)` de bar falta.
        assert!(!covers("foo(a)", ")"));
        assert!(covers("a[0]);", ");"));
        assert!(!covers("x + 1", ""));
        // "|" y propone «hola"»: la comilla va en ella.
        assert!(covers("hola\"", "\""));
        assert!(!covers("hola", "\""));
    }

    #[test]
    fn limpiar_la_respuesta() {
        assert_eq!(clean("```rust\n    x + 1\n}\n```\n", "fn f(x: i32) -> i32 {"), "    x + 1\n}");
        assert_eq!(clean("let total = a + b;", "    let total ="), " a + b;");
        assert_eq!(clean("  \n", "x"), "");
        assert_eq!(clean("    for i in 0..n {\n        f(i);\n    }", "    "), "for i in 0..n {\n        f(i);\n    }");
    }
}
