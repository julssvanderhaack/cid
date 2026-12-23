//! Tareas (cargo, make, npm, cmake… o una orden cualquiera) con su salida en
//! la pestaña «Salida» de abajo, donde cada `fichero:línea` se puede pulsar; y
//! dar formato al guardar con la herramienta de cada lenguaje.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Continuación de una orden que necesita ver el texto ya escrito.
pub enum PendingRun {
    File(u64, PathBuf, crate::run::RunKind),
    Task(String, String),
}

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
        let mut url = &rest[..len];
        // Sin lo que es de la frase; un paréntesis solo si no se abre dentro.
        while let Some(c) = url.chars().next_back() {
            let extra = match c {
                '.' | ',' | ';' | ':' | '!' | '?' | '*' | '»' | '”' => true,
                ')' => url.matches(')').count() > url.matches('(').count(),
                ']' => url.matches(']').count() > url.matches('[').count(),
                _ => false,
            };
            if !extra {
                break;
            }
            url = &url[..url.len() - c.len_utf8()];
        }
        let a = line[..k].chars().count();
        out.push((a, a + url.chars().count(), url.to_string()));
        from = k + len.max(1);
    }
    out
}

/// De qué va una línea de la salida, para su color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Plain,
    Warning,
    Error,
}

/// Error o aviso, por lo que dice. «0 failed» o «no errors» no son un fallo.
pub fn tone(line: &str) -> Tone {
    static NONE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\b(?:0|no|zero|ning[uú]n|sin) +(?:tests? +)?(?:errors?|errores|failed|failures?|fail|warnings?|avisos?|fallos?)\b|\b(?:errors?|errores|failed|failures?|fail|warnings?|avisos?|fallos?) *[:=] *0\b").unwrap()
    });
    let lower = line.to_lowercase();
    let rest = NONE.replace_all(&lower, "");
    if rest.contains("error") || rest.contains("failed") || rest.starts_with("fail") {
        Tone::Error
    } else if rest.contains("warning") || rest.contains("aviso") {
        Tone::Warning
    } else {
        Tone::Plain
    }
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
        #[cfg(all(test, unix))]
        "cidtest" => Some(("sh".into(), vec!["-c".into(), "tr a-z A-Z".into()])),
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

type FormatResult = Result<String, String>;

/// La petición pertenece a la pestaña. Reemplazarla o cerrar el documento
/// cancela el proceso e invalida su canal de respuesta.
pub struct FormatJob {
    id: u64,
    version: u64,
    source: Option<PathBuf>,
    root: PathBuf,
    target: PathBuf,
    disk: Option<std::time::SystemTime>,
    tool: String,
    args: Vec<String>,
    pub save: bool,
    save_as: bool,
    pub close: bool,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: Option<Receiver<FormatResult>>,
}

impl Drop for FormatJob {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Release);
    }
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

impl FormatJob {
    pub fn current(&self, d: &crate::doc::Doc, root: &Path) -> bool {
        self.id == d.id && self.version == d.buf.version() && self.source == d.path && self.root == root
    }

    fn launch(&mut self, text: String, ctx: egui::Context) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (tool, args, path, cancel) = (self.tool.clone(), self.args.clone(), self.target.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let result = format_text(&path, text, tool, args, &cancel);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

fn format_text(path: &Path, input: String, tool: String, args: Vec<String>, cancel: &std::sync::atomic::AtomicBool) -> FormatResult {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut child = crate::procs::own_group(&mut crate::sys::command(&tool))
        .args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{tool}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    // Leer mientras se escribe. Un tubo lleno no debe bloquear al formateador.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    fn read_all(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<std::io::Result<Vec<u8>>> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            pipe.read_to_end(&mut buf)?;
            Ok(buf)
        })
    }
    let stdout = read_all(child.stdout.take().unwrap());
    let stderr = read_all(child.stderr.take().unwrap());
    let start = Instant::now();
    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) || start.elapsed() > Duration::from_secs(8) {
            crate::procs::kill_tree(&mut child);
            let _ = child.wait();
            return Err(format!("{tool}: {}", tr("tardaba demasiado")));
        }
        if writer.is_finished() && stdout.is_finished() && stderr.is_finished() {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                let output = stdout.join().map_err(|_| "Error de lectura")?.map_err(|e| e.to_string())?;
                if !status.success() || output.is_empty() {
                    let err = stderr.join().ok().and_then(Result::ok).unwrap_or_default();
                    return Err(format!("{tool}: {}", String::from_utf8_lossy(&err).lines().next().unwrap_or("error")));
                }
                writer.join().map_err(|_| "Error de escritura")?.map_err(|e| e.to_string())?;
                return String::from_utf8(output).map_err(|e| e.to_string());
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn apply_format(doc: &mut crate::doc::Doc, new: &str) {
    if doc.buf.text() == new {
        return;
    }
    // Tomar las posiciones actuales, incluso si se movió el cursor durante la espera.
    let positions = std::iter::once((doc.caret, doc.anchor)).chain(doc.extra.iter().copied())
        .map(|(c, a)| (doc.buf.line_col(c), doc.buf.line_col(a))).collect::<Vec<_>>();
    let (top, left) = (doc.top, doc.left);
    doc.buf.break_group();
    doc.replace_range(0, doc.buf.len_chars(), new);
    doc.buf.break_group();
    let pos = |(line, col): (usize, usize)| {
        let line = line.min(doc.buf.len_lines() - 1);
        doc.buf.line_start(line) + col.min(doc.buf.line_len(line))
    };
    let mut mapped = positions.into_iter().map(|(c, a)| (pos(c), pos(a)));
    (doc.caret, doc.anchor) = mapped.next().unwrap();
    doc.extra = mapped.collect();
    (doc.top, doc.left) = (top, left);
    doc.reveal = false;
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
        self.pending_run = None;
        if self.settings.save_before_task {
            let mut waiting = false;
            for i in 0..self.docs.len() {
                if self.docs[i].buf.dirty() && self.docs[i].path.is_some() && !self.docs[i].temp && !self.save_for_command(i) {
                    if self.docs[i].format.is_none() {
                        return;
                    }
                    waiting = true;
                }
            }
            if waiting {
                self.pending_run = Some(PendingRun::Task(title, cmd));
                return;
            }
        }
        self.launch_task(title, cmd, ctx);
    }

    fn launch_task(&mut self, title: String, cmd: String, ctx: &egui::Context) {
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
        self.pending_run = None;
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

    pub fn begin_format(&mut self, i: usize, target: &Path, save: bool, save_as: bool, close: bool) -> bool {
        let Some(d) = self.docs.get(i) else { return false };
        // (uno grande no se da por la tubería al formateador en cada guardado)
        if d.is_media() || d.temp || d.office || (save && d.big()) || !self.trusted() {
            return false;
        }
        let Some((tool, args)) = formatter(target) else {
            if !save {
                self.say("No hay herramienta de formato para este fichero", true);
            }
            return false;
        };
        let d = &mut self.docs[i];
        d.format = Some(FormatJob {
            id: d.id, version: d.buf.version(), source: d.path.clone(), root: self.root.clone(),
            target: target.to_owned(), disk: modified(target), tool, args,
            save, save_as, close, cancel: Default::default(), rx: None,
        });
        self.say("Dando formato… (Esc para cancelar)", false);
        self.ctx.request_repaint();
        true
    }

    pub fn format_tick(&mut self) {
        // Limitar los procesos simultáneos también con «Guardar todo».
        let mut running = self.docs.iter().filter(|d| d.format.as_ref().is_some_and(|j| j.rx.is_some())).count();
        for i in (0..self.docs.len()).rev() {
            let d = &mut self.docs[i];
            let Some(mut job) = d.format.take() else { continue };
            if self.settings.ask_trust && self.trust != Some(true) {
                self.pending_run = None;
                self.pending_exit = None;
                self.say("Formato cancelado al cambiar la confianza de la carpeta", true);
                continue;
            }
            if !job.current(d, &self.root) {
                self.pending_run = None;
                self.pending_exit = None;
                self.say(if job.save { "El documento cambió. Vuelve a guardar para incluir los cambios." } else { "Formato descartado al cambiar el documento" }, true);
                continue;
            }
            if job.rx.is_none() && running < 2 {
                job.launch(d.buf.text(), self.ctx.clone());
                running += 1;
            }
            let result = match job.rx.as_ref().map(|rx| rx.try_recv()) {
                None | Some(Err(std::sync::mpsc::TryRecvError::Empty)) => {
                    d.format = Some(job);
                    continue;
                }
                Some(Ok(r)) => r,
                Some(Err(_)) => Err("El formateador se interrumpió".into()),
            };
            running -= 1;
            if job.save && modified(&job.target) != job.disk {
                self.pending_run = None;
                self.pending_exit = None;
                self.say("El destino cambió en el disco. No se ha guardado.", true);
                continue;
            }
            if let Ok(ref text) = result {
                apply_format(d, text);
            }
            if job.save {
                if !self.commit_save(i, job.target.clone(), job.save_as, job.close) {
                    self.pending_run = None;
                    self.pending_exit = None;
                } else if let Err(e) = result {
                    self.say(format!("Guardado sin formato. {e}"), true);
                }
            } else if let Err(e) = result {
                self.say(e, true);
            } else {
                self.say("Formato aplicado", false);
            }
        }
        if self.docs.iter().any(|d| d.format.is_some()) {
            self.ctx.request_repaint_after(Duration::from_millis(50));
        } else if let Some(run) = self.pending_run.take() {
            let ctx = self.ctx.clone();
            match run {
                PendingRun::File(id, path, kind) if self.doc().is_some_and(|d| d.id == id && d.path.as_ref() == Some(&path) && !d.buf.dirty()) => {
                    self.run_file(kind, &ctx);
                }
                PendingRun::Task(title, cmd) if !self.docs.iter().any(|d| d.buf.dirty() && d.path.is_some() && !d.temp) => {
                    self.launch_task(title, cmd, &ctx);
                }
                _ => self.say("Se canceló la ejecución al cambiar los documentos", true),
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_color_de_la_salida() {
        for l in ["test result: ok. 5 passed; 0 failed; 0 ignored", "0 errors, 0 warnings", "Errors: 0", "   Compiling caja v0.1.0", "no errors found", "Sin errores"] {
            assert_eq!(tone(l), Tone::Plain, "{l}");
        }
        for l in ["test result: FAILED. 1 passed; 1 failed; 0 ignored", "10 failed, 2 passed", "main.c:3:5: error: x", "ValueError: no", "FAIL: a", "1 error, 0 warnings"] {
            assert_eq!(tone(l), Tone::Error, "{l}");
        }
        assert_eq!(tone("0 errors, 2 warnings"), Tone::Warning);
    }

    #[cfg(unix)]
    fn setup(tag: &str) -> (App, egui::Context, PathBuf) {
        let root = std::env::temp_dir().join(format!("cid-fmt-{tag}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.trust = Some(true);
        app.settings.ask_trust = true;
        app.settings.local_history = false;
        app.settings.trim_on_save = false;
        app.settings.format_on_save = true;
        for id in 1..=3 {
            let path = root.join(format!("d{id}.cidtest"));
            std::fs::write(&path, "original").unwrap();
            let mut d = crate::doc::Doc::open(id, &path, &app.syn).unwrap();
            d.insert_text("nuevo ");
            app.docs.push(d);
        }
        app.active = 0;
        (app, ctx, root)
    }

    #[cfg(unix)]
    fn drain(app: &mut App) {
        let start = Instant::now();
        while app.docs.iter().any(|d| d.format.is_some()) {
            app.format_tick();
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    #[test]
    fn formato_lento_y_edicion_posterior() {
        let (mut app, ctx, root) = setup("lento");
        app.run(Action::SaveAndClose(1), &ctx);
        app.docs[0].format.as_mut().unwrap().args = vec!["-c".into(), "sleep 5; tr a-z A-Z".into()];
        let start = Instant::now();
        app.format_tick();
        app.run(Action::Activate(1), &ctx);
        app.docs[1].insert_text("otra pestaña");
        app.run(Action::Activate(0), &ctx);
        app.docs[0].insert_text("último");
        assert!(start.elapsed() < Duration::from_secs(2));
        // Simular un resultado ya entregado cuando se consulta el canal.
        while start.elapsed() < Duration::from_millis(5200) {
            std::thread::sleep(Duration::from_millis(10));
        }
        drain(&mut app);
        assert!(app.docs[0].buf.text().contains("último"));
        assert!(app.docs[0].dirty());
        assert_eq!(std::fs::read_to_string(root.join("d1.cidtest")).unwrap(), "original");
        assert!(app.docs[1].buf.text().contains("otra pestaña"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn formato_y_guardado_respetan_la_pestana() {
        let (mut app, ctx, root) = setup("pestana");
        let copy = root.join("copia.cidtest");
        app.run(Action::SaveAsPath(1, copy.clone(), false), &ctx);
        app.run(Action::Activate(1), &ctx);
        app.run(Action::SaveAll, &ctx);
        app.format_tick();
        assert_eq!(app.docs.iter().filter(|d| d.format.as_ref().is_some_and(|j| j.rx.is_some())).count(), 2);
        drain(&mut app);
        assert_eq!(app.active, 1);
        assert_eq!(app.docs[0].path.as_ref(), Some(&copy));
        assert_eq!(std::fs::read_to_string(root.join("d1.cidtest")).unwrap(), "original");
        assert!(app.docs.iter().all(|d| !d.dirty() && d.buf.text() == "NUEVO ORIGINAL"));
        assert_eq!(std::fs::read_to_string(copy).unwrap(), "NUEVO ORIGINAL");
        app.docs[1].insert_text("otra");
        app.run(Action::SaveAndClose(2), &ctx);
        assert_eq!(app.docs.len(), 3);
        drain(&mut app);
        assert_eq!(app.docs.len(), 2);
        assert!(app.docs.iter().all(|d| d.id != 2));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn formato_conserva_seleccion_y_deshacer() {
        let (mut app, ctx, root) = setup("manual");
        app.docs[0].caret = 5;
        app.docs[0].anchor = 1;
        app.docs[0].top = 12.5;
        app.docs[0].left = 3.0;
        app.run(Action::FormatDoc, &ctx);
        drain(&mut app);
        let d = &mut app.docs[0];
        assert_eq!((d.caret, d.anchor, d.top, d.left), (5, 1, 12.5, 3.0));
        assert_eq!(d.buf.text(), "NUEVO ORIGINAL");
        d.undo();
        assert_eq!(d.buf.text(), "nuevo original");
        assert_eq!(std::fs::read_to_string(root.join("d1.cidtest")).unwrap(), "original");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn formato_fallido_cancelado_y_destino_modificado() {
        let (mut app, ctx, root) = setup("error");
        let path = root.join("d1.cidtest");
        app.trust = Some(false);
        app.run(Action::FormatDoc, &ctx);
        assert!(app.docs[0].format.is_none());
        app.trust = Some(true);
        app.run(Action::Save, &ctx);
        app.docs[0].format.as_mut().unwrap().args = vec!["-c".into(), "sleep 5; cat".into()];
        app.format_tick();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
        ctx.run_ui(input, |_| app.handle_keys(&ctx)).textures_delta.clear();
        assert!(app.docs[0].format.is_none() && app.docs[0].dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        app.run(Action::SaveAndClose(1), &ctx);
        std::fs::remove_file(&path).unwrap();
        drain(&mut app);
        assert!(!path.exists() && app.docs[0].dirty());
        app.run(Action::Save, &ctx);
        app.docs[0].format.as_mut().unwrap().args = vec!["-c".into(), "echo fallo >&2; exit 1".into()];
        drain(&mut app);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "nuevo original");
        assert!(app.note_bad && app.note.contains("fallo"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn guardar_todo_espera_antes_de_cerrar() {
        let (mut app, ctx, root) = setup("cerrar");
        app.run(Action::SaveAllAndCloseWindow, &ctx);
        assert!(app.pending_exit.is_some() && app.out.is_empty());
        drain(&mut app);
        app.finish_pending_exit(&ctx);
        assert!(matches!(app.out.as_slice(), [crate::app::HostReq::Close]) && app.docs.iter().all(|d| !d.dirty()));
        for i in 1..=3 {
            assert_eq!(std::fs::read_to_string(root.join(format!("d{i}.cidtest"))).unwrap(), "NUEVO ORIGINAL");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn tarea_lee_el_resultado_del_formateador() {
        let (mut app, ctx, root) = setup("tarea");
        app.settings.save_before_task = true;
        app.run_task("prueba".into(), "cat d1.cidtest > resultado".into(), &ctx);
        assert!(app.pending_run.is_some() && !app.output.running);
        drain(&mut app);
        let start = Instant::now();
        while app.output.running {
            assert!(start.elapsed() < Duration::from_secs(5));
            app.output_tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(root.join("resultado")).unwrap(), "NUEVO ORIGINAL");
        std::fs::remove_dir_all(root).unwrap();
    }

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
