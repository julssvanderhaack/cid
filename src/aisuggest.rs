//! Las sugerencias de la IA mientras se escribe código (el botón de la IA en
//! la barra de abajo las enciende y las apaga). Al dejar de escribir un
//! momento con el cursor al final de una línea, se le pasa al agente elegido
//! en la barra (Claude Code o GitHub Copilot: solo trabaja una IA), sin
//! herramientas y sin guardar la sesión, lo de alrededor del cursor, y lo
//! que propone se ve en gris detrás del cursor: Tab lo pone y Esc (o seguir
//! escribiendo) lo quita.
//!
//! Con Claude hay además «la próxima edición»: si lo que acabas de cambiar
//! pide otro cambio en otro sitio (los demás usos de lo que renombras, el
//! mismo arreglo unas líneas más abajo), se enseña ahí en una tarjeta; Tab
//! lo aplica (o lleva hasta él, si no se ve).
//!
//! Mientras están encendidas, en los ficheros de código hacen el papel de la
//! lista de sugerencias (que sigue a mano con Ctrl+Espacio).

use crate::ai::{Engine, Job, Warm};
use crate::doc::Doc;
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

/// Un cambio propuesto en otro sitio: las líneas `from..to` pasan a ser `new`.
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    pub doc: u64,
    pub version: u64,
    pub from: usize,
    pub to: usize,
    pub old: String,
    pub new: String,
}

enum Want {
    /// Seguir la línea del cursor (con lo que ya hay escrito en ella).
    Here(String),
    /// La próxima edición, entre esas líneas.
    Next(usize, usize),
}

struct Pending {
    doc: u64,
    version: u64,
    pos: usize,
    want: Want,
    /// Al soltarla (se ha escrito otra cosa, se apaga…) deja de contar.
    job: Job,
}

/// Las líneas que se le enseñan a los lados del cursor para la próxima edición.
const NEXT_AROUND: usize = 70;
/// Lo más largo que puede ser (líneas).
const NEXT_LINES: usize = 14;

#[derive(Default)]
pub struct AiSuggest {
    pub ghost: Option<Ghost>,
    /// Lo último que ha fallado (no se encuentra la CLI…), para el botón.
    pub error: Option<String>,
    due: Option<(Instant, u64, u64, usize)>,
    pending: Option<Pending>,
    /// Lo que propone cambiar en otro sitio.
    pub next: Option<Next>,
    /// Cómo estaba el texto antes de los últimos cambios: (documento, texto).
    /// Con ello se sabe qué acabas de cambiar.
    base: Option<(u64, String)>,
    /// Claude, que se queda abierto entre preguntas.
    warm: Warm,
}

impl AiSuggest {
    /// Hay una pregunta en marcha.
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Se ha escrito: lo de antes ya no vale, y se pregunta tras una pausa.
    pub fn typed(&mut self, doc: &Doc) {
        self.ghost = None;
        self.next = None;
        // Lo que se estaba pidiendo ya no vale: se para.
        self.pending = None;
        self.due = Some((Instant::now() + PAUSE, doc.id, doc.buf.version(), doc.caret));
    }

    /// Se apagan o cambia el agente: fuera todo, también el proceso abierto.
    pub fn clear(&mut self) {
        self.dismiss();
        self.warm.close();
    }

    /// Quita lo que se ve y lo que se estaba pidiendo.
    pub fn dismiss(&mut self) {
        self.ghost = None;
        self.next = None;
        self.due = None;
        self.pending = None;
    }

    /// El cambio que se propone en `doc`, si su texto sigue igual.
    pub fn next_shown(&self, doc: &Doc) -> Option<&Next> {
        self.next.as_ref().filter(|n| n.doc == doc.id && n.version == doc.buf.version())
    }

    /// Lo aplica, y pregunta por el siguiente.
    pub fn next_accept(&mut self, doc: &mut Doc) -> bool {
        let Some(n) = self.next_shown(doc).cloned() else { return false };
        self.next = None;
        let total = doc.buf.len_lines();
        let at = |l: usize| if l < total { doc.buf.line_start(l) } else { doc.buf.len_chars() };
        let (a, b) = (at(n.from), at(n.to));
        if doc.buf.slice(a, b) != n.old {
            return false;
        }
        doc.buf.break_group();
        doc.replace_range(a, b, &n.new);
        doc.buf.break_group();
        let end = a + n.new.trim_end_matches('\n').chars().count();
        doc.set_caret(end, false);
        self.due = Some((Instant::now(), doc.id, doc.buf.version(), doc.caret));
        true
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
    /// `copilot`: las pide a GitHub Copilot; si no, a Claude Code. `next`: con
    /// Claude, también la próxima edición (con los errores del analizador).
    #[allow(clippy::too_many_arguments)]
    pub fn tick(&mut self, doc: Option<&Doc>, copilot: bool, cli: &str, model: &str, syntax: &str, next: Option<&str>, ctx: &egui::Context) {
        if let Some(r) = self.pending.as_ref().and_then(|p| p.job.poll()) {
            let p = self.pending.take().unwrap();
            match r {
                Ok(raw) => {
                    self.error = None;
                    match p.want {
                        Want::Here(before) => {
                            let text = clean(&raw, &before);
                            if !text.is_empty() {
                                self.ghost = Some(Ghost { doc: p.doc, version: p.version, pos: p.pos, text });
                            } else if let Some(d) = doc.filter(|d| next.is_some() && d.id == p.doc && d.buf.version() == p.version && d.caret == p.pos) {
                                // Aquí no hay nada que seguir: quizá en otro sitio.
                                self.ask_next(d, cli, model, syntax, next.unwrap_or(""), ctx);
                            }
                        }
                        Want::Next(a, b) => {
                            if let Some(d) = doc.filter(|d| d.id == p.doc && d.buf.version() == p.version) {
                                self.next_arrived(d, &raw, a, b);
                            }
                        }
                    }
                }
                Err(e) if e.is_empty() => {}
                Err(e) => self.error = Some(e.lines().last().unwrap_or("error").chars().take(300).collect()),
            }
        }
        let Some(doc) = doc else { return };
        // De qué se parte para saber qué se cambia.
        if self.base.as_ref().is_none_or(|b| b.0 != doc.id) && !doc.big() {
            self.base = Some((doc.id, doc.buf.text()));
        }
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
        if doc.multi() || doc.selection().is_some() {
            return;
        }
        if !at_line_end(doc) {
            // En mitad de una línea no hay nada que seguir, pero lo que se
            // acaba de cambiar puede pedir otro cambio.
            if let Some(diags) = next.filter(|_| !copilot) {
                self.ask_next(doc, cli, model, syntax, diags, ctx);
            }
            return;
        }
        let found = if copilot { crate::agent::find_copilot_cli(cli) } else { crate::agent::find_cli(cli) };
        let Some(cli) = found else {
            self.error = Some(crate::i18n::tr(if copilot { "No se encuentra GitHub Copilot CLI" } else { "No se encuentra Claude Code" }).into_owned());
            return;
        };
        let line_before = {
            let (line, col) = doc.buf.line_col(doc.caret);
            doc.buf.line_text(line).chars().take(col).collect::<String>()
        };
        let job = if copilot {
            Engine::copilot(cli, model.trim()).ask(prompt(doc, syntax, COPILOT_MAX), ctx)
        } else {
            self.warm.ask(&cli, claude_model(model), prompt(doc, syntax, usize::MAX), ctx)
        };
        self.pending = Some(Pending { doc: doc.id, version: doc.buf.version(), pos: doc.caret, want: Want::Here(line_before), job });
    }

    /// Pregunta a Claude por la próxima edición.
    fn ask_next(&mut self, doc: &Doc, cli: &str, model: &str, syntax: &str, diags: &str, ctx: &egui::Context) {
        let Some((_, base)) = self.base.as_ref().filter(|b| b.0 == doc.id && !doc.big()) else { return };
        let now = doc.buf.text();
        let list = crate::gitline::hunks(base, &now);
        if list.is_empty() {
            return;
        }
        let Some(cli) = crate::agent::find_cli(cli) else { return };
        let lines: Vec<&str> = now.lines().collect();
        let caret = doc.buf.line_of(doc.caret);
        let (a, b) = (caret.saturating_sub(NEXT_AROUND), (caret + NEXT_AROUND).min(lines.len()));
        let p = next_prompt(&doc.name, syntax, &list, &lines, (a, b), caret, diags);
        // Con muchos cambios ya, se empieza a contar desde aquí.
        if list.len() > 8 || list.iter().map(|h| h.len + h.old.len()).sum::<usize>() > 80 {
            self.base = Some((doc.id, now.clone()));
        }
        let job = self.warm.ask(&cli, claude_model(model), p, ctx);
        self.pending = Some(Pending { doc: doc.id, version: doc.buf.version(), pos: doc.caret, want: Want::Next(a, b), job });
    }

    fn next_arrived(&mut self, doc: &Doc, raw: &str, a: usize, b: usize) {
        let now = doc.buf.text();
        let Some((from, to, new)) = parse_next(raw, &now, a, b) else { return };
        let all: Vec<&str> = now.split_inclusive('\n').collect();
        let old = all[from..to].concat();
        // Deshacer lo que acabas de escribir no es una idea.
        if let Some((_, base)) = &self.base {
            let after = format!("{}{new}{}", all[..from].concat(), all[to..].concat());
            if after == *base || crate::gitline::hunks(base, &now).iter().any(|h| h.start < to && h.start + h.len > from && !h.old.is_empty() && h.old.join("\n") == new.trim_end_matches('\n')) {
                return;
            }
        }
        // Seguir la línea del cursor: en gris, como siempre.
        let caret = doc.buf.line_of(doc.caret);
        let text = doc.buf.line_text(caret);
        if from == caret && to == caret + 1 && doc.buf.line_end(caret) == doc.caret && !text.trim().is_empty() {
            if let Some(rest) = new.trim_end_matches('\n').strip_prefix(text.as_str()) {
                self.ghost = Some(Ghost { doc: doc.id, version: doc.buf.version(), pos: doc.caret, text: rest.to_string() });
                return;
            }
        }
        self.next = Some(Next { doc: doc.id, version: doc.buf.version(), from, to, old, new });
    }
}

fn claude_model(m: &str) -> &str {
    if m.trim().is_empty() { "haiku" } else { m.trim() }
}

/// Lo que se le pregunta para la próxima edición.
fn next_prompt(name: &str, syntax: &str, changes: &[crate::gitline::Hunk], lines: &[&str], win: (usize, usize), caret: usize, diags: &str) -> String {
    let mut diff = String::new();
    for h in changes.iter().rev().take(8).rev() {
        diff.push_str(&format!("@@ línea {} @@\n", h.start + 1));
        for l in h.old.iter().take(20) {
            diff.push_str(&format!("-{l}\n"));
        }
        for l in lines.iter().skip(h.start).take(h.len.min(20)) {
            diff.push_str(&format!("+{l}\n"));
        }
    }
    let code: String = (win.0..win.1).map(|i| format!("{}|{}\n", i + 1, lines[i])).collect();
    let diags = if diags.is_empty() { String::new() } else { format!("Errores del analizador ahora:\n{diags}\n\n") };
    format!(
        "Predices la próxima edición de un programador. Fichero: {name} ({syntax}). Acaba de hacer estos cambios (ya están aplicados):\n<cambios>\n{diff}</cambios>\n\n\
         {diags}El código de ahora, con el número de cada línea delante; el cursor está en la línea {}:\n<codigo>\n{code}</codigo>\n\n\
         ¿Qué cambio hará a continuación, como consecuencia directa de los que acaba de hacer? Por ejemplo: cambiar los demás usos de algo que ha renombrado, \
         repetir el mismo arreglo en la línea parecida, pasar un argumento nuevo, completar lo que falta. No deshagas lo que ha cambiado ni propongas mejoras de estilo.\n\
         Si no hay un cambio claro, contesta solo: NADA\n\
         Si lo hay, contesta solo el primero, así (como mucho {NEXT_LINES} líneas seguidas; las líneas enteras, con su sangría y sin su número):\n\
         LINEAS desde-hasta\n```\nel texto nuevo de esas líneas\n```\n",
        caret + 1
    )
}

/// Lo que ha contestado: las líneas que cambian (desde 0, sin incluir la
/// última) y su texto nuevo, ajustado a lo que de verdad cambia.
fn parse_next(raw: &str, now: &str, a: usize, b: usize) -> Option<(usize, usize, String)> {
    let at = raw.find("LINEAS").or_else(|| raw.find("LÍNEAS"))?;
    let mut nums = raw[at..].lines().next()?.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(|n| n.parse::<usize>().unwrap_or(0));
    let from = nums.next()?;
    let to = nums.next().unwrap_or(from);
    if from == 0 || to < from || from - 1 < a || to > b || to - from >= NEXT_LINES || !raw[at..].contains("```") {
        return None;
    }
    let (mut from, mut to) = (from - 1, to);
    let all: Vec<&str> = now.split_inclusive('\n').collect();
    let new = crate::ai::code_block(&raw[at..]);
    let mut new: Vec<String> = if new.is_empty() { vec![] } else { new.split('\n').map(|l| format!("{l}\n")).collect() };
    // La última línea del fichero puede no llevar salto.
    if to == all.len() && !all[to - 1].ends_with('\n') {
        if let Some(l) = new.last_mut() {
            l.pop();
        }
    }
    // Con los números de línea copiados no vale.
    if new.iter().any(|l| l.split_once('|').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))) {
        return None;
    }
    // Lo que se queda igual por arriba y por abajo, fuera.
    while from < to && new.first().is_some_and(|l| l == all[from]) {
        new.remove(0);
        from += 1;
    }
    while from < to && new.last().is_some_and(|l| l == all[to - 1]) {
        new.pop();
        to -= 1;
    }
    (new.len() <= NEXT_LINES * 2 && (from < to || !new.is_empty())).then(|| (from, to, new.concat()))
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

    const T: &str = "let a = 1;\nlet b = a;\nprint(b);\nprint(a);";

    #[test]
    fn la_proxima_edicion() {
        // De tres líneas dadas solo cambia una.
        let r = parse_next("LINEAS 2-4\n```rust\nlet b = a;\nprint(c);\nprint(a);\n```", T, 0, 4).unwrap();
        assert_eq!(r, (2, 3, "print(c);\n".into()));
        // La última, que no acaba en salto de línea.
        assert_eq!(parse_next("LINEAS 4\n```\nprint(x);\n```", T, 0, 4).unwrap(), (3, 4, "print(x);".into()));
        // Una línea de más es una inserción.
        assert_eq!(parse_next("LINEAS 1-1\n```\nlet a = 1;\nlet z = 2;\n```", T, 0, 4).unwrap(), (1, 1, "let z = 2;\n".into()));
        for bad in ["NADA", "LINEAS 1-1\n```\nlet a = 1;\n```", "LINEAS 9-9\n```\nx\n```", "LINEAS 2-1\n```\nx\n```", "LINEAS 1\n```\n1|let c;\n```", "LINEAS 1-2"] {
            assert!(parse_next(bad, T, 0, 4).is_none(), "{bad}");
        }
    }

    #[test]
    fn proponerla_y_aplicarla() {
        let syn = crate::syntax::Syntaxes::new();
        let mut d = Doc::scratch(5, "a.rs", "let total = 1;\nlet b = suma;\nprint(suma);\n", &syn);
        let mut ai = AiSuggest { base: Some((5, "let suma = 1;\nlet b = suma;\nprint(suma);\n".into())), ..Default::default() };
        // Deshacer lo que acabas de cambiar no vale.
        ai.next_arrived(&d, "LINEAS 1-1\n```\nlet suma = 1;\n```", 0, 3);
        assert!(ai.next.is_none());
        ai.next_arrived(&d, "LINEAS 2-2\n```\nlet b = total;\n```", 0, 3);
        assert_eq!(ai.next_shown(&d).map(|n| (n.from, n.to)), Some((1, 2)));
        assert!(ai.next_accept(&mut d));
        assert_eq!(d.buf.text(), "let total = 1;\nlet b = total;\nprint(suma);\n");
        assert!(ai.due.is_some() && !ai.next_accept(&mut d));
        // Seguir la línea del cursor va en gris.
        ai.next_arrived(&d, "LINEAS 2-2\n```\nlet b = total; // ya\n```", 0, 3);
        assert_eq!(ai.shown(&d).map(|g| g.text.as_str()), Some(" // ya"));
    }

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
