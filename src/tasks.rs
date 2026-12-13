//! Tareas (cargo, make, npm, cmake… o una orden cualquiera) con su salida en
//! la pestaña «Salida» de abajo, donde cada `fichero:línea` se puede pulsar; y
//! dar formato al guardar con la herramienta de cada lenguaje.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub enum OutMsg {
    Line(String),
    Done(Option<i32>),
}

#[derive(Default)]
pub struct Output {
    pub title: String,
    pub cmd: String,
    pub lines: Vec<String>,
    pub running: bool,
    pub code: Option<Option<i32>>,
    pub started: Option<Instant>,
    pub took: Duration,
    pub scroll: f32,
    pub follow: bool,
    pub(crate) rx: Option<Receiver<OutMsg>>,
    pub(crate) child: Option<std::sync::Arc<std::sync::Mutex<Option<Child>>>>,
    pub last: Option<(String, String)>,
}

/// Quita los colores ANSI de una línea.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Los `fichero:línea[:columna]` de una línea de salida: (desde, hasta en
/// caracteres, ruta, línea, columna).
pub fn file_refs(line: &str) -> Vec<(usize, usize, String, usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    // En Windows las rutas vienen con «\» (`src\main.rs:12:5`).
    let is_path = |c: char| c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '~' | '+') || (cfg!(windows) && c == '\\');
    while i < chars.len() {
        if is_path(chars[i]) && (i == 0 || !is_path(chars[i - 1])) {
            let st = i;
            while i < chars.len() && is_path(chars[i]) {
                i += 1;
            }
            let path: String = chars[st..i].iter().collect();
            // Un nombre con extensión, seguido de `:número`.
            if i + 1 < chars.len() && chars[i] == ':' && chars[i + 1].is_ascii_digit() && path.contains('.') && !path.ends_with('.') && path.chars().any(|c| c.is_alphabetic()) {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                let ln: usize = chars[i + 1..j].iter().collect::<String>().parse().unwrap_or(1);
                let mut col = 1;
                let mut end = j;
                if j + 1 < chars.len() && chars[j] == ':' && chars[j + 1].is_ascii_digit() {
                    let mut k = j + 1;
                    while k < chars.len() && chars[k].is_ascii_digit() {
                        k += 1;
                    }
                    col = chars[j + 1..k].iter().collect::<String>().parse().unwrap_or(1);
                    end = k;
                }
                out.push((st, end, path, ln, col));
                i = end;
            }
            continue;
        }
        i += 1;
    }
    // Python: `File "ruta/al/fichero.py", line 12`.
    let mut from = 0;
    while let Some(k) = line[from..].find("File \"") {
        let a = from + k + 6;
        let Some(q) = line[a..].find('"') else { break };
        let b = a + q;
        from = b;
        let Some(rest) = line[b..].strip_prefix("\", line ") else { continue };
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(ln) = digits.parse::<usize>() {
            let (sa, sb) = (line[..a].chars().count(), line[..b].chars().count());
            if !out.iter().any(|r| r.0 < sb && sa < r.1) {
                out.push((sa, sb, line[a..b].to_string(), ln, 1));
            }
        }
    }
    out
}

/// Las direcciones web de una línea: (desde, hasta) en caracteres.
pub fn url_refs(line: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(k) = line[from..].find("http").map(|k| from + k) {
        let rest = &line[k..];
        if !(rest.starts_with("http://") || rest.starts_with("https://")) {
            from = k + 4;
            continue;
        }
        let len = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')).unwrap_or(rest.len());
        let url = rest[..len].trim_end_matches(['.', ',', ')', ']', ';', ':']);
        let a = line[..k].chars().count();
        out.push((a, a + url.chars().count(), url.to_string()));
        from = k + len.max(1);
    }
    out
}

/// Las tareas que ofrece el proyecto: (nombre, orden).
pub fn detect(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if root.join("Cargo.toml").exists() {
        for c in ["build", "run", "test", "check", "clippy", "build --release"] {
            out.push((format!("cargo {c}"), format!("cargo {c}")));
        }
    }
    for mk in ["Makefile", "makefile", "GNUmakefile"] {
        if let Ok(text) = std::fs::read_to_string(root.join(mk)) {
            out.push(("make".into(), "make".into()));
            for l in text.lines() {
                if let Some((name, _)) = l.split_once(':') {
                    let ok = !name.is_empty() && !name.starts_with(['.', '\t', ' ', '#']) && !name.contains(['$', '=', '%', ' ']) && !l.contains(":=");
                    if ok && !out.iter().any(|(n, _)| *n == format!("make {name}")) {
                        out.push((format!("make {name}"), format!("make {name}")));
                    }
                }
            }
            break;
        }
    }
    if let Ok(text) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            let runner = if root.join("pnpm-lock.yaml").exists() {
                "pnpm"
            } else if root.join("yarn.lock").exists() {
                "yarn"
            } else {
                "npm"
            };
            if let Some(scripts) = v.get("scripts").and_then(|s| s.as_object()) {
                for k in scripts.keys() {
                    out.push((format!("{runner} run {k}"), format!("{runner} run {k}")));
                }
            }
            out.push((format!("{runner} install"), format!("{runner} install")));
        }
    }
    if root.join("CMakeLists.txt").exists() {
        out.push(("cmake: configurar".into(), "cmake -S . -B build".into()));
        out.push(("cmake: compilar".into(), "cmake --build build".into()));
    }
    if root.join("meson.build").exists() {
        out.push(("meson: compilar".into(), "meson compile -C build".into()));
    }
    if root.join("go.mod").exists() {
        out.push(("go build".into(), "go build ./...".into()));
        out.push(("go test".into(), "go test ./...".into()));
    }
    if root.join("pyproject.toml").exists() || root.join("setup.py").exists() {
        out.push(("pytest".into(), "python -m pytest".into()));
    }
    out
}

use crate::fsutil::have;

/// «8.4 s», «2 min 05 s».
pub fn duration(secs: f32) -> String {
    if secs < 60.0 {
        format!("{secs:.1} s")
    } else {
        let s = secs as u64;
        format!("{} min {:02} s", s / 60, s % 60)
    }
}

/// Un aviso del escritorio (notify-send; en macOS, osascript; en Windows, el del sistema).
pub(crate) fn notify(title: &str, body: &str) {
    if cfg!(windows) {
        crate::sys::notify(title, body);
        return;
    }
    let mut c = if cfg!(target_os = "macos") {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut c = std::process::Command::new("osascript");
        c.arg("-e").arg(format!("display notification \"{}\" with title \"{}\"", esc(body), esc(title)));
        c
    } else if have("notify-send") {
        let mut c = std::process::Command::new("notify-send");
        c.args(["-a", "Cid", "-i", "cid", title, body]);
        c
    } else {
        return;
    };
    let _ = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// La orden que da formato a un fichero por la entrada estándar.
fn formatter(path: &Path) -> Option<(String, Vec<String>)> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let p = path.to_string_lossy().into_owned();
    let pick = |tool: &str, args: Vec<String>| have(tool).then(|| (tool.to_string(), args));
    match ext.as_str() {
        "rs" => pick("rustfmt", vec!["--emit".into(), "stdout".into(), "--edition".into(), "2021".into()]),
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "java" | "proto" => pick("clang-format", vec![format!("--assume-filename={p}")]),
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "css" | "scss" | "less" | "html" | "vue" | "json" | "md" | "yaml" | "yml" | "graphql" => {
            pick("prettier", vec!["--stdin-filepath".into(), p.clone()])
        }
        "py" => pick("ruff", vec!["format".into(), "--stdin-filename".into(), p.clone(), "-".into()]).or_else(|| pick("black", vec!["-q".into(), "-".into()])),
        "go" => pick("gofmt", vec![]),
        "sh" | "bash" => pick("shfmt", vec![]),
        "zig" => pick("zig", vec!["fmt".into(), "--stdin".into()]),
        "lua" => pick("stylua", vec!["-".into()]),
        "toml" => pick("taplo", vec!["fmt".into(), "-".into()]),
        _ => None,
    }
}

/// Da formato a un texto; Err con el mensaje si la herramienta falla.
pub fn format_text(path: &Path, text: &str) -> Option<Result<String, String>> {
    let (tool, args) = formatter(path)?;
    let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let mut child = match crate::sys::command(&tool).args(&args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return Some(Err(format!("{tool}: {e}"))),
    };
    let input = text.to_string();
    let mut stdin = child.stdin.take()?;
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    // La salida se lee mientras se espera: si nadie la lee, con más de 64 KiB
    // la herramienta se queda parada escribiendo y nunca termina.
    let read_all = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let stdout = read_all(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = read_all(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    // Que no se quede colgado.
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() > Duration::from_secs(8) => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(Err(format!("{tool}: {}", tr("tardaba demasiado"))));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Some(Err(e.to_string())),
        }
    };
    let _ = writer.join();
    let (stdout, stderr) = (stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());
    if status.success() && !stdout.is_empty() {
        Some(Ok(String::from_utf8_lossy(&stdout).into_owned()))
    } else {
        let err = String::from_utf8_lossy(&stderr);
        Some(Err(format!("{tool}: {}", err.lines().next().unwrap_or("error"))))
    }
}

impl App {
    /// El selector de tareas.
    pub fn tasks_menu(&mut self) {
        let mut items: Vec<(String, Action)> = Vec::new();
        if let Some((title, cmd)) = self.output.last.clone() {
            items.push((format!("{} {title}\tF5", tr("Repetir:")), Action::RunTask(title, cmd)));
        }
        // Las del proyecto (.cid/tareas.toml, .vscode/tasks.json) y sus lanzadores.
        let file = self.doc().and_then(|d| d.path.clone());
        for t in crate::launch::tasks(&self.root, file.as_deref()) {
            items.push((format!("{}\t{}", t.name, t.cmd), Action::RunTask(t.name, t.cmd)));
        }
        for l in crate::launch::launches(&self.root, file.as_deref()) {
            let hint = l.before.as_ref().map(|b| format!("{} {b}", tr("tras"))).unwrap_or_else(|| l.cfg.program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            items.push((format!("{} {}\t{hint}", tr("Depurar:"), l.cfg.name), Action::DebugWith(Box::new(l.cfg), l.before)));
        }
        for (name, cmd) in detect(&self.root) {
            items.push((format!("{name}\t{cmd}"), Action::RunTask(name, cmd)));
        }
        items.push((tr("Otra orden…").into_owned(), Action::AskTask));
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr("Tareas"), items));
    }

    pub fn run_task(&mut self, title: String, cmd: String, ctx: &egui::Context) {
        if self.output.running {
            self.stop_task();
        }
        self.after_task = None;
        if self.settings.save_before_task {
            for i in 0..self.docs.len() {
                if self.docs[i].buf.dirty() && self.docs[i].path.is_some() && !self.docs[i].temp {
                    self.save_doc_pub(i);
                }
            }
        }
        let root = self.root.clone();
        let (tx, rx) = channel();
        let child = crate::procs::own_group(&mut crate::fsutil::shell(&cmd))
            .current_dir(&root)
            .env("CARGO_TERM_COLOR", "never")
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                self.say(format!("{}: {e}", tr("No se pudo lanzar")), true);
                return;
            }
        };
        let out = child.stdout.take();
        let err = child.stderr.take();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Some(child)));
        for pipe in [out.map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), err.map(|e| Box::new(e) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
            let tx = tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                // Por bytes: una línea que no es UTF-8 (un compilador que
                // repite una línea en Latin-1) no corta la lectura.
                let mut r = BufReader::new(pipe);
                let mut raw = Vec::new();
                while r.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
                    let line = String::from_utf8_lossy(&raw);
                    let line = line.trim_end_matches(['\n', '\r']);
                    if tx.send(OutMsg::Line(strip_ansi(line))).is_err() {
                        break;
                    }
                    raw.clear();
                    ctx.request_repaint();
                }
            });
        }
        let waiter = shared.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || loop {
            let st = {
                let mut g = waiter.lock().unwrap();
                match g.as_mut() {
                    Some(c) => c.try_wait().ok().flatten().map(|s| s.code()),
                    None => Some(None),
                }
            };
            if let Some(code) = st {
                std::thread::sleep(Duration::from_millis(60));
                let _ = tx.send(OutMsg::Done(code));
                ctx2.request_repaint();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        });
        self.output = Output {
            title: title.clone(),
            cmd: cmd.clone(),
            running: true,
            started: Some(Instant::now()),
            follow: true,
            rx: Some(rx),
            child: Some(shared),
            last: Some((title, cmd.clone())),
            lines: vec![format!("$ {}", crate::chrome::home_short(&cmd))],
            ..Default::default()
        };
        self.show_output = true;
        self.term_open = true;
    }

    /// Un lanzador: primero su tarea (si la tiene) y, si sale bien, a depurar.
    pub fn debug_with(&mut self, cfg: crate::debug::DebugCfg, before: Option<String>, ctx: &egui::Context) {
        if let Some(name) = before {
            let file = self.doc().and_then(|d| d.path.clone());
            let all = crate::launch::tasks(&self.root, file.as_deref());
            match all.into_iter().find(|t| t.name == name) {
                Some(t) => {
                    self.run_task(t.name, t.cmd, ctx);
                    self.after_task = Some(Action::DebugWith(Box::new(cfg), None));
                }
                None => self.say(format!("{} «{name}»", tr("No está la tarea")), true),
            }
            return;
        }
        self.start_debug_cfg(cfg, ctx);
    }

    pub fn stop_task(&mut self) {
        if let Some(c) = &self.output.child {
            if let Some(ch) = c.lock().unwrap().as_mut() {
                crate::procs::kill_tree(ch);
            }
        }
    }

    pub fn output_tick(&mut self) {
        let Some(rx) = &self.output.rx else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                OutMsg::Line(l) => self.output.lines.push(l),
                OutMsg::Done(code) => done = Some(code),
            }
        }
        if self.output.lines.len() > 20_000 {
            let cut = self.output.lines.len() - 20_000;
            self.output.lines.drain(..cut);
        }
        if let Some(code) = done {
            self.output.running = false;
            self.output.code = Some(code);
            self.output.took = self.output.started.map(|s| s.elapsed()).unwrap_or_default();
            self.output.rx = None;
            self.output.child = None;
            let errors = self.output.lines.iter().filter(|l| !file_refs(l).is_empty()).count();
            let next = self.after_task.take();
            self.tests_finished(code);
            self.coverage_finished();
            if code == Some(0) {
                if let Some(a) = next {
                    self.actions.push(a);
                }
            }
            let took = self.output.took.as_secs_f32();
            let time = crate::tasks::duration(took);
            let msg = match code {
                Some(0) => format!("{} {} · {time}", self.output.title, tr("terminó bien")),
                Some(c) => format!("{} {} ({c}) · {time} · {} {errors}", self.output.title, tr("falló"), tr("referencias:")),
                None => format!("{} {}", self.output.title, tr("se detuvo")),
            };
            self.say(msg.clone(), code != Some(0));
            // Larga y con Cid detrás: un aviso del escritorio.
            let focused = self.ctx.input(|i| i.viewport().focused).unwrap_or(true);
            if self.settings.notify_tasks && took >= 10.0 && !focused && code.is_some() {
                notify(&format!("Cid · {}", if code == Some(0) { tr("Tarea terminada") } else { tr("La tarea ha fallado") }), &msg);
            }
        }
    }

    /// Ir a un `fichero:línea` de la salida.
    pub fn open_ref(&mut self, path: &str, line: usize, col: usize) {
        let p = PathBuf::from(path);
        let full = if p.is_absolute() { p } else { self.root.join(&p) };
        let full = if full.exists() {
            full
        } else {
            // Puede ser relativa a una subcarpeta: buscarla en el índice.
            match self.code.index.as_ref().and_then(|ix| ix.files.iter().find(|f| f.ends_with(path)).cloned()) {
                Some(f) => f,
                None => {
                    self.say(format!("{} {path}", tr("No encuentro")), true);
                    return;
                }
            }
        };
        self.actions.push(Action::OpenAt(full, line.saturating_sub(1), col.saturating_sub(1)));
    }

    /// Da formato al documento antes de guardarlo (si se ha pedido en Ajustes).
    pub fn format_doc(&mut self, i: usize, quiet: bool) {
        // El formateador lee la configuración del proyecto (y algunos cargan sus complementos).
        if !self.trusted() {
            return;
        }
        let Some(doc) = self.docs.get_mut(i) else { return };
        let Some(path) = doc.path.clone() else { return };
        let text = doc.buf.text();
        match format_text(&path, &text) {
            None => {
                if !quiet {
                    self.say("No hay herramienta de formato para este fichero", true);
                }
            }
            Some(Err(e)) => self.say(e, true),
            Some(Ok(new)) => {
                if new != text {
                    let (line, col) = doc.buf.line_col(doc.caret.min(doc.buf.len_chars()));
                    let top = doc.top;
                    let end = doc.buf.len_chars();
                    doc.replace_range(0, end, &new);
                    let line = line.min(doc.buf.len_lines() - 1);
                    let pos = doc.buf.line_start(line) + col.min(doc.buf.line_len(line));
                    doc.set_caret(pos, false);
                    doc.top = top;
                    doc.reveal = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs() {
        let r = file_refs("error: algo\n  --> src/main.rs:10:5");
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].2.as_str(), r[0].3, r[0].4), ("src/main.rs", 10, 5));
        let g = file_refs("util.c:7: warning: x  y a las 12:30");
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].2.as_str(), g[0].3), ("util.c", 7));
        assert!(file_refs("hora 12:30 y v1.2:3").iter().all(|r| r.2 != "12"));
        assert_eq!(strip_ansi("\x1b[31merror\x1b[0m"), "error");
        // Python, con espacios en la ruta.
        let line = "  File \"/home/yo/mis scripts/informe.py\", line 42, in main";
        let p = file_refs(line);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].2.as_str(), p[0].3), ("/home/yo/mis scripts/informe.py", 42));
        assert_eq!(&line.chars().collect::<Vec<_>>()[p[0].0..p[0].1].iter().collect::<String>(), "/home/yo/mis scripts/informe.py");
        let u = url_refs("Visita https://ejemplo.org/a?b=1. o (http://x.es/y)");
        assert_eq!(u.iter().map(|r| r.2.as_str()).collect::<Vec<_>>(), vec!["https://ejemplo.org/a?b=1", "http://x.es/y"]);
    }
}
