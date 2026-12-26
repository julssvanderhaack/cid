//! Preguntas sueltas a la IA elegida en la barra, sin tocar la conversación:
//! editar en el sitio, el mensaje del commit, resolver un conflicto, revisar
//! los cambios… Se lanza su CLI sin herramientas (o en solo lectura), se le da
//! la pregunta y se recoge lo que contesta.
//!
//! Para lo que se pide a cada momento (las sugerencias al escribir) hay además
//! un Claude que se queda abierto (`Warm`): arrancar la CLI cuesta más de un
//! segundo, y con ella en marcha la respuesta llega en unas décimas.

use crate::app::App;
use crate::i18n::tr;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Lo más que se espera a una pregunta suelta.
const TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Claude,
    Copilot,
    OpenCode,
    Codex,
    Antigravity,
    Gemini,
}

/// A quién se le pregunta: su programa y el modelo («» el suyo).
#[derive(Clone, Debug)]
pub struct Engine {
    kind: Kind,
    cli: PathBuf,
    model: String,
}

type Answer = Result<String, String>;

/// Una pregunta en marcha. Al soltarla se para la CLI.
pub struct Job(crate::job::Job<Answer>);

impl Job {
    /// Lo que ha contestado, si ya ha acabado.
    pub fn poll(&self) -> Option<Answer> {
        Some(self.0.poll()?.unwrap_or_else(|_| Err(tr("La IA se ha cerrado sin contestar").into_owned())))
    }
}

/// Lanza la orden, le da `input` y espera lo que escribe. Se para si se
/// pide (`cancel`, con un error vacío) o si tarda demasiado.
pub fn run(mut cmd: Command, input: Option<String>, cancel: &AtomicBool, timeout: Duration) -> Result<String, String> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::procs::own_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // La entrada, en otro hilo: una larga llenaría la tubería antes de que lea.
    if let (Some(mut si), Some(text)) = (child.stdin.take(), input) {
        std::thread::spawn(move || {
            let _ = si.write_all(text.as_bytes());
        });
    }
    let read = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut v);
            }
            v
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|e| Box::new(e) as _));
    let start = Instant::now();
    let status = loop {
        let late = start.elapsed() > timeout;
        if late || cancel.load(Ordering::Relaxed) {
            crate::procs::kill_tree(&mut child);
            let _ = child.wait();
            return Err(if late { tr("La IA ha tardado demasiado").into_owned() } else { String::new() });
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let out = String::from_utf8_lossy(&out).into_owned();
    if !status.success() {
        let err = String::from_utf8_lossy(&err);
        let line = err.trim().lines().last().or_else(|| out.trim().lines().last()).unwrap_or("error");
        return Err(line.chars().take(300).collect());
    }
    Ok(out)
}

impl Engine {
    pub fn copilot(cli: PathBuf, model: &str) -> Self {
        Engine { kind: Kind::Copilot, cli, model: model.to_string() }
    }

    /// La orden y, si la lee por la entrada, la pregunta.
    fn command(&self, prompt: &str) -> (Command, Option<String>, Option<PathBuf>) {
        // Fuera del proyecto: ni sus instrucciones ni sus ficheros hacen
        // falta (todo va en la pregunta) y no se llena su historial.
        let dir = std::env::temp_dir().join("cid-ia");
        let _ = std::fs::create_dir_all(&dir);
        let mut left = None;
        let (mut cmd, input) = match self.kind {
            Kind::Claude => {
                let mut c = crate::agent::claude::command(&self.cli);
                c.args(["-p", "--output-format", "text", "--tools", "", "--no-session-persistence", "--strict-mcp-config"]);
                c.args(["--model", if self.model.is_empty() { "sonnet" } else { &self.model }]);
                (c, Some(prompt.to_string()))
            }
            Kind::Copilot => {
                let id = crate::agent::new_uuid();
                let mut c = crate::sys::command(&self.cli);
                c.arg("-p").arg(prompt).args([
                    "--silent",
                    "--stream",
                    "off",
                    "--available-tools",
                    "--no-custom-instructions",
                    "--no-ask-user",
                    "--session-id",
                    &id,
                ]);
                if !self.model.is_empty() {
                    c.args(["--model", &self.model]);
                }
                left = crate::sys::home()
                    .map(|h| std::env::var_os("COPILOT_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".copilot")).join("session-state").join(&id));
                (c, None)
            }
            Kind::OpenCode => {
                let mut c = crate::sys::command(&self.cli);
                c.args(["run", "--agent", "plan", "--archived"]);
                if !self.model.is_empty() {
                    c.args(["--model", &self.model]);
                }
                c.arg("--").arg(prompt);
                (c, None)
            }
            Kind::Codex => {
                let mut c = crate::sys::command(&self.cli);
                c.args(["exec", "--sandbox", "read-only", "--skip-git-repo-check", "--ephemeral", "--color", "never"]);
                if !self.model.is_empty() {
                    c.args(["--model", &self.model]);
                }
                c.arg("-");
                (c, Some(prompt.to_string()))
            }
            Kind::Antigravity => {
                let mut c = crate::sys::command(&self.cli);
                c.args(["--mode=plan", "--output-format=text"]);
                if !self.model.is_empty() {
                    c.arg(format!("--model={}", self.model));
                }
                // Pegada a la opción: si empieza por un guion no es otra.
                c.arg(format!("--print={prompt}"));
                (c, None)
            }
            Kind::Gemini => {
                // Lee la pregunta de la entrada; la carpeta es de Cid y está vacía.
                let mut c = crate::sys::command(&self.cli);
                c.args(["--skip-trust", "--approval-mode", "plan", "--output-format", "text"]);
                if !self.model.is_empty() {
                    c.args(["--model", &self.model]);
                }
                (c, Some(prompt.to_string()))
            }
        };
        cmd.current_dir(&dir);
        (cmd, input, left)
    }

    /// Cuánto cabe en la pregunta (en bytes): a Copilot, a OpenCode y a
    /// Antigravity se les da en la orden, que tiene un tope.
    pub fn room(&self) -> usize {
        match self.kind {
            Kind::Claude | Kind::Codex | Kind::Gemini => 200_000,
            _ if cfg!(windows) => 6_000,
            _ => 60_000,
        }
    }

    /// Pregunta en otro hilo; al acabar despierta a la interfaz.
    pub fn ask(&self, prompt: String, ctx: &egui::Context) -> Job {
        self.ask_with(move || Ok(prompt), ctx)
    }

    /// Lo mismo, preparando la pregunta también en el otro hilo (pide cosas a git…).
    pub fn ask_with(&self, prompt: impl FnOnce() -> Result<String, String> + Send + 'static, ctx: &egui::Context) -> Job {
        let me = self.clone();
        Job(crate::job::Job::start("preguntar a la IA", ctx, move |stop| {
            let (cmd, input, left) = me.command(&prompt()?);
            let r = run(cmd, input, stop.flag(), TIMEOUT);
            if let Some(d) = left {
                // La sesión que deja Copilot, sin hacer esperar a la respuesta.
                crate::job::detach("quitar la sesión de Copilot", move || {
                    // (la acaba de escribir al cerrarse)
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = std::fs::remove_dir_all(d);
                });
            }
            r.and_then(|t| if t.trim().is_empty() { Err(tr("La IA no ha contestado nada").into_owned()) } else { Ok(t) })
        }))
    }
}

impl App {
    /// La IA para una pregunta suelta: la elegida en la barra.
    pub fn quick_ai(&self) -> Result<Engine, String> {
        let st = &self.settings;
        let a = &self.agent;
        let (kind, cli, model) = if a.is_claude() {
            (Kind::Claude, crate::agent::find_cli(st.agent_cli.trim()), st.ai_quick_model.trim())
        } else if a.is_copilot() {
            (Kind::Copilot, crate::agent::find_copilot_cli(st.copilot_cli.trim()), st.copilot_model.trim())
        } else if a.is_opencode() {
            (Kind::OpenCode, crate::agent::find_agent_cli(&a.cur, st.opencode_cli.trim()), st.opencode_model.trim())
        } else if a.is_codex() {
            (Kind::Codex, crate::agent::find_agent_cli(&a.cur, st.codex_cli.trim()), st.codex_model.trim())
        } else if a.is_antigravity() {
            (Kind::Antigravity, crate::agent::find_agent_cli(&a.cur, st.antigravity_cli.trim()), st.antigravity_model.trim())
        } else if a.is_gemini() {
            (Kind::Gemini, crate::agent::find_agent_cli(&a.cur, st.gemini_cli.trim()), st.gemini_model.trim())
        } else {
            return Err(tr("Este agente no sirve para esto: elige Claude, GitHub Copilot, OpenCode, Codex o Gemini").into_owned());
        };
        let cli = cli.ok_or_else(|| format!("{} {}", tr("No se encuentra el programa de"), a.name()))?;
        Ok(Engine { kind, cli, model: model.to_string() })
    }

    /// Lo mismo, diciéndolo abajo si no se puede.
    pub fn quick_ai_or_say(&mut self) -> Option<Engine> {
        match self.quick_ai() {
            Ok(e) => Some(e),
            Err(e) => {
                self.say(e, true);
                None
            }
        }
    }
}

/// El primer bloque ``` de la respuesta (o toda ella, si no lleva).
pub fn code_block(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(a) = lines.iter().position(|l| l.trim_start().starts_with("```")) else {
        return text.trim_matches(['\n', '\r']).trim_end().to_string();
    };
    let open = lines[a].trim_start();
    let ticks = open.chars().take_while(|c| *c == '`').count();
    let close = |l: &str| {
        let l = l.trim();
        l.len() >= ticks && l.chars().all(|c| c == '`')
    };
    // Hasta el último cierre: dentro puede haber otros bloques (Markdown).
    let b = lines.iter().rposition(|l| close(l)).filter(|b| *b > a).unwrap_or(lines.len());
    lines[a + 1..b].join("\n")
}

/// El JSON (lista u objeto) que lleva la respuesta, aunque lo rodee texto.
pub fn json_in(text: &str) -> Option<Value> {
    // Primero lo que empieza antes: en `{"a": [1]}`, el objeto y no su lista.
    let mut kinds = [('[', ']'), ('{', '}')];
    kinds.sort_by_key(|k| text.find(k.0).unwrap_or(usize::MAX));
    for (open, close) in kinds {
        if let (Some(a), Some(b)) = (text.find(open), text.rfind(close)) {
            if a < b {
                if let Ok(v) = serde_json::from_str(&text[a..=b]) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Un trozo de `text` de `max` bytes como mucho, sin partir una letra.
pub fn cut_to(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut n = max;
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

// ---- Claude abierto entre preguntas ----

/// Tras cuántas preguntas se cambia de proceso (la conversación crece con cada una).
const TURNS: usize = 10;
/// Sin usarlo este rato, se cierra (ocupa memoria).
const IDLE: Duration = Duration::from_secs(150);
const WARM_TIMEOUT: Duration = Duration::from_secs(25);

struct WarmAsk {
    prompt: String,
    reply: crate::job::Reply<Answer>,
}

/// Un Claude abierto para contestar deprisa preguntas sueltas.
#[derive(Default)]
pub struct Warm {
    tx: Option<(Sender<WarmAsk>, (PathBuf, String))>,
}

struct Live {
    child: Child,
    stdin: std::process::ChildStdin,
    lines: Receiver<String>,
    err: Arc<Mutex<String>>,
    turns: usize,
}

impl Drop for Live {
    fn drop(&mut self) {
        crate::procs::kill_tree(&mut self.child);
        let _ = self.child.wait();
    }
}

impl Live {
    fn start(cli: &Path, model: &str) -> Result<Self, String> {
        let dir = std::env::temp_dir().join("cid-ia");
        let _ = std::fs::create_dir_all(&dir);
        let mut c = crate::agent::claude::command(cli);
        c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--tools", "", "--no-session-persistence"]);
        c.args(["--strict-mcp-config", "--setting-sources", "user", "--disable-slash-commands", "--model", model]);
        c.args(["--system-prompt", "You are the completion engine of a code editor. Every message is an independent request: ignore the previous ones. Answer only with what is asked, never with explanations."]);
        c.current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = crate::procs::own_group(&mut c).spawn().map_err(|e| e.to_string())?;
        let (Some(stdin), Some(out), Some(e)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err("sin tuberías".into());
        };
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        let err = Arc::new(Mutex::new(String::new()));
        let eb = err.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(e).lines().map_while(Result::ok) {
                *eb.lock().unwrap_or_else(|e| e.into_inner()) = l;
            }
        });
        Ok(Self { child, stdin, lines, err, turns: 0 })
    }

    fn ask(&mut self, prompt: &str) -> Result<String, String> {
        self.turns += 1;
        let v = json!({"type": "user", "message": {"role": "user", "content": prompt}});
        writeln!(self.stdin, "{v}").and_then(|_| self.stdin.flush()).map_err(|e| self.why(e.to_string()))?;
        let end = Instant::now() + WARM_TIMEOUT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(l) => {
                    let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                    if v["type"] == "result" {
                        let text = v["result"].as_str().unwrap_or("").to_string();
                        return if v["is_error"] == true { Err(text) } else { Ok(text) };
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err(tr("La IA ha tardado demasiado").into_owned()),
                Err(RecvTimeoutError::Disconnected) => return Err(self.why("error".into())),
            }
        }
    }

    fn why(&self, or: String) -> String {
        std::thread::sleep(Duration::from_millis(30));
        let e = self.err.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if e.is_empty() {
            or
        } else {
            e
        }
    }
}

impl Warm {
    /// Pregunta. Si había otra a medias, se deja que acabe (son décimas) y
    /// no se cuenta lo que diga; de las que esperan, vale la última.
    pub fn ask(&mut self, cli: &Path, model: &str, prompt: String, ctx: &egui::Context) -> Job {
        let key = (cli.to_path_buf(), model.to_string());
        if self.tx.as_ref().is_some_and(|t| t.1 != key) {
            self.tx = None;
        }
        let (job, reply) = crate::job::Job::open("sugerencia de la IA", (), Some(ctx.clone()));
        let mut ask = WarmAsk { prompt, reply };
        if let Some((t, _)) = &self.tx {
            match t.send(ask) {
                Ok(()) => return Job(job),
                // El hilo se había cerrado (un rato sin usarlo).
                Err(e) => ask = e.0,
            }
        }
        let (t, asks) = channel::<WarmAsk>();
        let (cli, model) = key.clone();
        std::thread::spawn(move || {
            let mut live: Option<Live> = None;
            loop {
                let mut ask = match asks.recv_timeout(IDLE) {
                    Ok(a) => a,
                    // Con el hilo se va el canal: la próxima abre otro.
                    Err(_) => return,
                };
                while let Ok(next) = asks.try_recv() {
                    ask = next;
                }
                if ask.reply.stop.asked() {
                    continue;
                }
                if live.as_ref().is_some_and(|l| l.turns >= TURNS) {
                    live = None;
                }
                if live.is_none() {
                    match Live::start(&cli, &model) {
                        Ok(l) => live = Some(l),
                        Err(e) => {
                            ask.reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let r = live.as_mut().map(|l| l.ask(&ask.prompt)).unwrap_or_else(|| Err("error".into()));
                if r.is_err() {
                    live = None;
                }
                ask.reply.send(r);
            }
        });
        let _ = t.send(ask);
        self.tx = Some((t, key));
        Job(job)
    }

    /// Cierra el proceso (se apagan las sugerencias o se cambia de agente).
    pub fn close(&mut self) {
        self.tx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_codigo_de_la_respuesta() {
        assert_eq!(code_block("Aquí está:\n```rust\nfn a() {\n}\n```\nListo."), "fn a() {\n}");
        assert_eq!(code_block("    let x = 1;\n"), "    let x = 1;");
        // Un Markdown con sus propios bloques dentro.
        assert_eq!(code_block("````md\na\n```\nb\n```\nc\n````"), "a\n```\nb\n```\nc");
        // Cortada antes del cierre.
        assert_eq!(code_block("```c\nint x;"), "int x;");
    }

    #[test]
    fn el_json_de_la_respuesta() {
        assert_eq!(json_in("Notas:\n```json\n[{\"line\": 3}]\n```").unwrap()[0]["line"], 3);
        assert_eq!(json_in("{\"a\": [1]}").unwrap()["a"][0], 1);
        assert!(json_in("nada").is_none());
    }

    #[test]
    fn cortar_sin_partir_letras() {
        assert_eq!(cut_to("año", 2), "a");
        assert_eq!(cut_to("año", 9), "año");
    }

    #[cfg(unix)]
    #[test]
    fn lanza_para_y_cuenta_el_error() {
        let sh = |s: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", s]);
            c
        };
        let no = AtomicBool::new(false);
        // Más de lo que cabe en una tubería, de ida y de vuelta.
        let big = "x".repeat(300_000);
        assert_eq!(run(sh("cat"), Some(big.clone()), &no, TIMEOUT).unwrap(), big);
        assert_eq!(run(sh("echo mal >&2; exit 3"), None, &no, TIMEOUT).unwrap_err(), "mal");
        let start = Instant::now();
        assert!(run(sh("sleep 20"), None, &AtomicBool::new(true), TIMEOUT).unwrap_err().is_empty());
        assert!(run(sh("sleep 20"), None, &no, Duration::from_millis(100)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn claude_abierto_entre_preguntas() {
        // Una CLI de mentira que cuenta cuántas veces se le ha preguntado.
        let dir = std::env::temp_dir().join(format!("cid-warm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli = dir.join("claude");
        std::fs::write(&cli, "#!/bin/sh\nn=0\nwhile read -r l; do n=$((n+1)); echo '{\"type\":\"system\"}'; echo \"{\\\"type\\\":\\\"result\\\",\\\"result\\\":\\\"r$n\\\"}\"; done\n").unwrap();
        std::fs::set_permissions(&cli, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let ctx = egui::Context::default();
        let mut w = Warm::default();
        let start = Instant::now();
        let wait = |j: Job| loop {
            if let Some(r) = j.poll() {
                break r;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(wait(w.ask(&cli, "haiku", "a".into(), &ctx)).unwrap(), "r1");
        assert_eq!(wait(w.ask(&cli, "haiku", "b".into(), &ctx)).unwrap(), "r2");
        // Otro modelo: otro proceso.
        assert_eq!(wait(w.ask(&cli, "otro", "c".into(), &ctx)).unwrap(), "r1");
        // Tras unas cuantas, se cambia por uno nuevo.
        let last = (0..TURNS).map(|_| wait(w.ask(&cli, "otro", "d".into(), &ctx)).unwrap()).last();
        assert_eq!(last.unwrap(), "r1");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
