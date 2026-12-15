//! Las sugerencias de la IA mientras se escribe código (el botón de la IA en
//! la barra de abajo las enciende y las apaga). Al dejar de escribir un
//! momento con el cursor al final de una línea, se le pasa a Claude Code
//! (la CLI de los ajustes, con un modelo rápido, sin herramientas y sin
//! guardar la sesión) lo de alrededor del cursor, y lo que propone se ve en
//! gris detrás del cursor: Tab lo pone y Esc (o seguir escribiendo) lo quita.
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

    /// Pone lo propuesto en el texto (Tab). Devuelve si había algo.
    pub fn accept(&mut self, doc: &mut Doc) -> bool {
        let Some(g) = self.shown(doc).cloned() else { return false };
        self.ghost = None;
        doc.buf.break_group();
        doc.insert_text(&g.text);
        doc.buf.break_group();
        true
    }

    /// Cada fotograma: pregunta cuando toca y recoge la respuesta.
    pub fn tick(&mut self, doc: Option<&Doc>, cli: &str, model: &str, root: &std::path::Path, syntax: &str, ctx: &egui::Context) {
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
        let prompt = prompt(doc, syntax);
        let Some(cli) = crate::agent::find_cli(cli) else {
            self.error = Some(crate::i18n::tr("No se encuentra Claude Code").into_owned());
            return;
        };
        let mut cmd = crate::sys::command(&cli);
        cmd.args(["-p", "--output-format", "text", "--tools", "", "--no-session-persistence"]);
        cmd.args(["--model", if model.trim().is_empty() { "haiku" } else { model.trim() }]);
        cmd.current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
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
                if let Some(mut si) = child.stdin.take() {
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
            let _ = tx.send(r);
            c2.request_repaint();
        });
        // (la de antes, si la había, se para al soltarla aquí)
        self.pending = Some(Pending { doc: doc.id, version: doc.buf.version(), pos: doc.caret, rx, cancel });
    }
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

fn prompt(doc: &Doc, syntax: &str) -> String {
    let (line, _) = doc.buf.line_col(doc.caret);
    let first = line.saturating_sub(BEFORE);
    let last = (line + AFTER).min(doc.buf.len_lines().saturating_sub(1));
    let before = doc.buf.slice(doc.buf.line_start(first), doc.caret);
    let after = doc.buf.slice(doc.caret, doc.buf.line_end(last));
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
    fn limpiar_la_respuesta() {
        assert_eq!(clean("```rust\n    x + 1\n}\n```\n", "fn f(x: i32) -> i32 {"), "    x + 1\n}");
        assert_eq!(clean("let total = a + b;", "    let total ="), " a + b;");
        assert_eq!(clean("  \n", "x"), "");
        assert_eq!(clean("    for i in 0..n {\n        f(i);\n    }", "    "), "for i in 0..n {\n        f(i);\n    }");
    }
}
