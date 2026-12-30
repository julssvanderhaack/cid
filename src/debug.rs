//! El depurador: un cliente DAP (Debug Adapter Protocol). Habla con
//! `gdb -i dap` o `lldb-dap` (C, C++, Ada, Fortran, Rust, Zig, Go…), con
//! debugpy (Python) y con js-debug (JavaScript con Node, por TCP y con una
//! sesión hija por programa); el adaptador de los compilados se puede cambiar
//! en Ajustes. También arranca lo que diga `.vscode/launch.json`. Abajo, la consola de depuración evalúa expresiones
//! (y, con gdb, acepta sus órdenes: `p x`, `bt`, `info locals`…). Los puntos de parada se ponen con F9 o
//! pulsando a la izquierda del número de línea; al parar, el editor salta a la
//! línea y abajo, en la pestaña «Depurar», están la pila, las variables y lo
//! que escribe el programa.

use crate::app::{Action, App};
use crate::diag::{self, Area, Level, Val};
use crate::i18n::tr;
use crate::widgets::{elide, outline_button, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Starting,
    Running,
    Stopped,
    Ended,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct VarRow {
    pub depth: usize,
    pub name: String,
    pub value: String,
    /// Para abrirla (0: no tiene dentro).
    pub reference: i64,
    pub open: bool,
}

/// Con qué se depura.
#[derive(Clone, Debug, PartialEq)]
pub enum DapKind {
    Gdb,
    Lldb,
    Python,
    Node,
    /// La orden de un adaptador cualquiera (de Ajustes), que habla por stdio.
    Custom(String),
}

/// Qué depurar y cómo (de F5, del botón de ejecutar o de launch.json).
#[derive(Clone, Debug)]
pub struct DebugCfg {
    pub name: String,
    pub kind: DapKind,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub stop_on_entry: bool,
}

/// El gdb con el que se puede depurar: tiene que saber DAP, y para eso le hace
/// falta Python. El que trae Alire no lo lleva y suele ir delante en el `PATH`.
/// Se les pregunta (tarda unas décimas) y se recuerda cuál.
pub fn gdb() -> Option<PathBuf> {
    static FOUND: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if found.as_ref().is_none_or(|p| !p.is_file()) {
        let able = |g: &PathBuf| {
            let mut c = crate::sys::command(g);
            c.args(["-nx", "-q", "-batch", "-ex", "python import gdb.dap"]).stdin(Stdio::null());
            crate::sys::output_limited(&mut c, std::time::Duration::from_secs(10), 1 << 16).is_ok_and(|(o, late)| !late && o.status.success())
        };
        *found = crate::sys::which_all("gdb").into_iter().find(able);
    }
    found.clone()
}

/// Lo va mirando, para que no se note al empezar a depurar.
pub fn gdb_soon() {
    std::thread::spawn(gdb);
}

/// El adaptador de lldb que haya: `lldb-dap` (antes `lldb-vscode`).
pub fn lldb_dap() -> Option<&'static str> {
    ["lldb-dap", "lldb-vscode"].into_iter().find(|t| have(t))
}

use crate::fsutil::have;

/// El servidor DAP de js-debug (`dapDebugServer.js`): en `CID_JS_DEBUG`, en
/// `~/.local/share/cid/js-debug/` o donde lo deja Mason.
pub fn js_debug() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CID_JS_DEBUG").map(PathBuf::from) {
        let p = if p.is_dir() { p.join("src/dapDebugServer.js") } else { p };
        if p.is_file() {
            return Some(p);
        }
    }
    let home = PathBuf::from(crate::fsutil::home()?);
    let data = crate::sys::data_base().unwrap_or_else(|| home.join(".local/share"));
    [
        data.join("cid/js-debug/src/dapDebugServer.js"),
        data.join("cid/js-debug/js-debug/src/dapDebugServer.js"),
        data.join("nvim/mason/packages/js-debug-adapter/js-debug/src/dapDebugServer.js"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Una línea de la consola de depuración.
#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub err: bool,
    /// La ha escrito el programa (o un punto de parada que solo apunta).
    pub program: bool,
}

pub struct Session {
    /// El adaptador (las sesiones hijas de js-debug no tienen proceso propio).
    child: Option<Child>,
    out: Box<dyn Write + Send>,
    rx: Receiver<Value>,
    /// js-debug: dónde escucha, para abrir las sesiones hijas.
    port: Option<u16>,
    seq: i64,
    /// Lo pedido y aún sin respuesta: seq → (orden, dato).
    pending: HashMap<i64, (String, i64)>,
    pub state: State,
    pub thread: i64,
    pub frames: Vec<Frame>,
    pub frame_sel: usize,
    pub vars: Vec<VarRow>,
    pub output: Vec<Line>,
    /// Las líneas que ya se han tirado de `output`, por arriba.
    pub dropped: usize,
    pub reason: String,
    /// Con qué código ha acabado el programa.
    pub exit: Option<i64>,
    /// Ha acabado porque el depurador no podía con él, o se ha cerrado.
    pub broken: bool,
    /// Qué se depura (para «Otra vez»).
    pub cfg: DebugCfg,
    /// La lleva el agente: sus puntos de parada y lo que ha preguntado.
    pub agent: Option<Box<crate::agentdebug::Own>>,
    /// Los avisos de excepciones que sabe dar el adaptador.
    pub filters: Vec<String>,
    /// Lo que dice el adaptador por su salida de errores.
    errs: Arc<Mutex<Vec<String>>>,
    pub title: String,
    /// Con gdb (la consola distingue sus órdenes de las expresiones).
    pub gdb: bool,
    /// La última línea de la salida del programa aún sin su salto de línea.
    pub partial: bool,
}

/// Las órdenes de gdb más usadas en la consola; lo demás se evalúa como expresión.
const GDB_CMDS: &[&str] = &[
    "p", "print", "bt", "backtrace", "where", "info", "i", "x", "set", "call", "display", "undisplay", "frame", "f", "up", "down", "list", "l", "ptype", "whatis", "finish", "watch", "rwatch", "awatch", "break", "b", "tbreak", "delete", "d", "disable", "enable", "disassemble", "shell", "echo", "output", "printf", "explore", "show", "help", "thread", "until", "advance", "return", "jump", "signal", "handle", "examine",
];

/// gdb apunta el mensaje de un punto de parada sin mirar si se cumple su
/// condición ni desde qué vez toca: se mira antes. Si otra versión de gdb lo
/// hace de otra forma, se queda como estaba.
const GDB_LOG: &str = "
try:
    import gdb
    import gdb.dap.breakpoint as b
    def cid_only_when(kind):
        log = kind.stop
        def stop(self):
            if self.condition and not gdb.parse_and_eval(self.condition):
                return False
            # Unas versiones van descontando `ignore_count` y otras no: se
            # cuenta aparte, y otra vez si se lo han vuelto a poner.
            left = self.ignore_count
            if left > getattr(self, 'cid_left', -1):
                self.cid_skip = left
            self.cid_left = left
            self.cid_skip -= 1
            return log(self) if self.cid_skip < 0 else False
        kind.stop = stop
    cid_only_when(b._PrintBreakpoint)
except Exception:
    pass
";

#[derive(Default)]
pub struct Debug {
    /// Los puntos de parada (líneas desde 0), por fichero.
    pub breakpoints: BTreeMap<PathBuf, crate::breakpoint::Lines>,
    /// La tarjeta donde se escribe la condición de uno.
    pub edit: Option<crate::breakpoint::Edit>,
    pub session: Option<Session>,
    /// js-debug: la sesión de arriba (la del adaptador), mientras se depura en su hija.
    parent: Option<Session>,
    pub show: bool,
    /// La línea de la consola de depuración y lo ya escrito (↑ para recuperarlo).
    pub console: String,
    pub history: Vec<String>,
    pub hist_pos: usize,
}

impl Debug {
    /// Los de un fichero han cambiado: que lo sepa el depurador, si lo hay.
    pub fn send_breakpoints(&mut self, path: &Path, lines: &crate::breakpoint::Lines) {
        if let Some(s) = self.session.as_mut().filter(|s| s.state != State::Ended) {
            s.set_breakpoints(path, lines);
        }
    }
}

/// Un mensaje DAP con su cabecera.
fn frame_msg(v: &Value) -> Vec<u8> {
    let body = v.to_string();
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend(body.into_bytes());
    out
}

/// Lee los mensajes del adaptador y los pasa por el canal.
fn read_loop(out: impl Read, tx: std::sync::mpsc::Sender<Value>, ctx: egui::Context) {
    let mut r = BufReader::new(out);
    loop {
        let mut len = None;
        loop {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let l = line.trim();
            if l.is_empty() {
                if len.is_some() {
                    break;
                }
                continue;
            }
            if let Some(n) = l.strip_prefix("Content-Length:") {
                len = n.trim().parse::<usize>().ok();
            }
        }
        let mut buf = vec![0; len.unwrap_or(0)];
        if r.read_exact(&mut buf).is_err() {
            return;
        }
        if let Ok(v) = serde_json::from_slice::<Value>(&buf) {
            if tx.send(v).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

impl Session {
    pub fn send(&mut self, cmd: &str, args: Value, tag: i64) -> i64 {
        self.seq += 1;
        let v = json!({"seq": self.seq, "type": "request", "command": cmd, "arguments": args});
        let _ = self.out.write_all(&frame_msg(&v));
        let _ = self.out.flush();
        self.pending.insert(self.seq, (cmd.to_string(), tag));
        self.seq
    }

    /// La respuesta a algo que pide el adaptador (`startDebugging`…).
    fn reply(&mut self, req: &Value, ok: bool) {
        self.seq += 1;
        let v = json!({"seq": self.seq, "type": "response", "request_seq": req["seq"], "command": req["command"], "success": ok});
        let _ = self.out.write_all(&frame_msg(&v));
        let _ = self.out.flush();
    }

    /// Los del usuario en ese fichero (líneas desde 0) y, si la lleva el agente, también los suyos.
    pub fn set_breakpoints(&mut self, path: &Path, lines: &crate::breakpoint::Lines) {
        let (mut bps, tag) = self.agent.as_mut().map(|a| a.points_in(path)).unwrap_or_default();
        bps.extend(lines.iter().map(|(l, r)| r.json(*l, &self.cfg.kind)));
        self.send("setBreakpoints", json!({"source": {"path": path, "name": path.file_name().map(|n| n.to_string_lossy().into_owned())}, "breakpoints": bps}), tag);
    }

    /// Aún se está preguntando dónde se ha parado y qué hay ahí.
    pub fn busy(&self) -> bool {
        self.pending.values().any(|(c, _)| matches!(c.as_str(), "stackTrace" | "scopes" | "variables"))
    }

    fn trim(&mut self) {
        // Con tope: un programa que escribe sin parar llenaba la memoria.
        if self.output.len() > 5000 {
            self.output.drain(..1000);
            self.dropped += 1000;
        }
    }

    /// Lo que escribe el programa, que puede llegar a trozos: se junta hasta el salto de línea.
    fn program_output(&mut self, raw: &str, err: bool) {
        let mut pieces = raw.split('\n').peekable();
        if self.partial {
            if let (Some(first), Some(last)) = (pieces.next(), self.output.last_mut()) {
                last.text.push_str(first);
            }
        }
        while let Some(p) = pieces.next() {
            // El trozo vacío tras el último salto no es una línea.
            if pieces.peek().is_none() && p.is_empty() {
                break;
            }
            self.output.push(Line { text: p.to_string(), err, program: true });
        }
        self.partial = !raw.ends_with('\n');
        self.trim();
        // Y una línea sin fin, también.
        if let Some(last) = self.output.last_mut() {
            if last.text.len() > 64 * 1024 {
                let cut = (0..=64 * 1024).rev().find(|&i| last.text.is_char_boundary(i)).unwrap_or(0);
                last.text.truncate(cut);
                self.partial = false;
            }
        }
    }

    pub fn say(&mut self, s: &str, err: bool) {
        self.partial = false;
        self.output.extend(s.lines().map(|l| Line { text: l.to_string(), err, program: false }));
        self.trim();
    }
}

/// Lo que se escribe va a una cola; otro hilo se conecta con el adaptador
/// (esperando a que arranque), lo manda y lee lo que contesta. Si no llega a
/// arrancar, la sesión recibe un aviso y que ha terminado.
fn connect_async(port: u16, tx: std::sync::mpsc::Sender<Value>, ctx: egui::Context) -> Box<dyn Write + Send> {
    struct Queue(std::sync::mpsc::Sender<Vec<u8>>);
    impl Write for Queue {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.send(b.to_vec()).map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (wtx, wrx) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let Some((mut stream, r)) = connect(port).and_then(|s| s.try_clone().ok().map(|r| (s, r))) else {
            let _ = tx.send(json!({"type": "event", "event": "output", "body": {"category": "stderr", "output": format!("{}\n", tr("js-debug no ha arrancado"))}}));
            let _ = tx.send(json!({"type": "event", "event": "terminated"}));
            ctx.request_repaint();
            return;
        };
        let c2 = ctx.clone();
        std::thread::spawn(move || read_loop(r, tx, c2));
        for bytes in wrx {
            if stream.write_all(&bytes).and_then(|_| stream.flush()).is_err() {
                break;
            }
        }
    });
    Box::new(Queue(wtx))
}

/// Conecta con el adaptador que escucha en `port` (espera a que arranque).
fn connect(port: u16) -> Option<std::net::TcpStream> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        if let Ok(s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.set_nodelay(true);
            return Some(s);
        }
        if std::time::Instant::now() > until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

impl Session {
    fn new(child: Option<Child>, out: Box<dyn Write + Send>, rx: Receiver<Value>, port: Option<u16>, cfg: DebugCfg, gdb: bool) -> Self {
        Session {
            child,
            out,
            rx,
            port,
            seq: 0,
            pending: HashMap::new(),
            state: State::Starting,
            thread: 1,
            frames: vec![],
            frame_sel: 0,
            vars: vec![],
            output: vec![],
            dropped: 0,
            reason: String::new(),
            exit: None,
            broken: false,
            title: cfg.name.clone(),
            cfg,
            agent: None,
            filters: vec![],
            errs: Default::default(),
            gdb,
            partial: false,
        }
    }

    fn initialize(&mut self, adapter_id: &str) {
        self.send(
            "initialize",
            json!({"adapterID": adapter_id, "clientID": "cid", "clientName": "Cid", "linesStartAt1": true, "columnsStartAt1": true, "pathFormat": "path", "supportsStartDebuggingRequest": true, "supportsVariableType": true}),
            0,
        );
    }
}

/// Lo que se le pasa a gdb (o a otro adaptador que se ponga en Ajustes).
fn launch_args(cfg: &DebugCfg, gdb: bool) -> Value {
    // «Al empezar» es en `main`: con `stopOnEntry`, gdb se para en el cargador del sistema.
    let mut a = json!({"program": cfg.program, "args": cfg.args, "cwd": cfg.cwd, "stopAtBeginningOfMainSubprogram": cfg.stop_on_entry});
    let own = cfg.env.iter().map(|(k, v)| (k.clone(), Value::from(v.clone())));
    if !gdb {
        a["stopOnEntry"] = cfg.stop_on_entry.into();
        a["env"] = Value::Object(own.collect());
    } else if !cfg.env.is_empty() {
        // Ese pasa a ser *todo* su entorno: sin lo de siempre no tendría ni
        // PATH, ni HOME, ni pantalla.
        let now = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, Value::from(v.into_string().ok()?))));
        a["env"] = Value::Object(now.chain(own).collect());
    }
    a
}

/// Parte una línea de órdenes en palabras (con comillas simples o dobles).
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match q {
            Some(qc) if c == qc => q = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                q = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            None => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl App {
    /// Lo más probable que se quiera depurar aquí.
    pub fn guess_program(&self) -> String {
        if !self.settings.debug_last.trim().is_empty() {
            return self.settings.debug_last.clone();
        }
        // Rust: target/debug/<nombre del paquete>.
        if let Ok(t) = std::fs::read_to_string(self.root.join("Cargo.toml")) {
            if let Some(name) = t.lines().find_map(|l| l.trim().strip_prefix("name").map(|r| r.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string())) {
                return format!("target/debug/{name}");
            }
        }
        // C y demás: el fichero activo sin la extensión.
        if let Some(p) = self.doc().and_then(|d| d.path.as_ref()) {
            let stem = p.with_extension("");
            return stem.strip_prefix(&self.root).unwrap_or(&stem).to_string_lossy().into_owned();
        }
        String::new()
    }

    pub fn ask_debug(&mut self) {
        gdb_soon();
        let guess = self.guess_program();
        self.dialog = Some(crate::dialogs::Dialog::prompt("Depurar el programa (y sus argumentos)", guess, crate::dialogs::PromptKind::Debug));
    }

    /// F5 y el botón de ejecutar: el programa y sus argumentos en una línea.
    pub fn start_debug(&mut self, line: String, ctx: &egui::Context) {
        let mut words = split_args(&line);
        if words.is_empty() {
            return;
        }
        self.settings.debug_last = line.clone();
        self.settings.save();
        let prog = words.remove(0);
        let program = if Path::new(&prog).is_absolute() { PathBuf::from(&prog) } else { self.root.join(&prog) };
        // En Windows lo compilado lleva `.exe`.
        #[cfg(windows)]
        let program = {
            let exe = PathBuf::from(format!("{}.exe", program.display()));
            if !program.exists() && exe.exists() { exe } else { program }
        };
        let ext = program.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let kind = match ext.as_str() {
            "py" | "pyw" => DapKind::Python,
            "js" | "mjs" | "cjs" => DapKind::Node,
            _ => self.native_dap(),
        };
        // Python y Node, desde la carpeta del script; lo compilado, desde el proyecto.
        let cwd = if matches!(kind, DapKind::Python | DapKind::Node) { program.parent().map(Path::to_path_buf).unwrap_or(self.root.clone()) } else { self.root.clone() };
        let name = Path::new(&prog).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(prog.clone());
        self.start_debug_cfg(DebugCfg { name, kind, program, args: words, cwd, env: vec![], stop_on_entry: false }, ctx);
    }

    /// Con qué se depura lo compilado.
    pub fn native_dap(&self) -> DapKind {
        let own = self.settings.debug_adapter.trim();
        if !own.is_empty() {
            DapKind::Custom(own.into())
        } else if gdb().is_none() && lldb_dap().is_some() {
            DapKind::Lldb
        } else {
            DapKind::Gdb
        }
    }

    pub fn start_debug_cfg(&mut self, cfg: DebugCfg, ctx: &egui::Context) {
        if let Err(e) = self.launch_debug(cfg, &Default::default(), None, ctx) {
            self.say(e, true);
        }
    }

    /// Arranca el adaptador que toca y le pide que lance el programa, con su
    /// ventana en `place`. Con `agent`, lo lleva el agente.
    pub fn launch_debug(&mut self, cfg: DebugCfg, place: &crate::screen::Place, agent: Option<crate::agentdebug::Own>, ctx: &egui::Context) -> Result<(), String> {
        self.stop_debug();
        let with = match cfg.kind {
            DapKind::Python => "debugpy",
            DapKind::Node => "js-debug",
            DapKind::Lldb => "lldb",
            DapKind::Gdb => "gdb",
            DapKind::Custom(_) => "otro",
        };
        diag::note(Area::Debug, Level::Info, "Empieza a depurar", &[("con", Val::Is(with))]);
        if !cfg.program.exists() {
            return Err(format!("{} {}", tr("No existe"), cfg.program.display()));
        }
        let fail = |t: &str| Err(tr(t).into_owned());
        let mut rust = false;
        let env_map: serde_json::Map<String, Value> = cfg.env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        let (adapter, launch) = match &cfg.kind {
            // (el adaptador se lanza desde la carpeta del proyecto)
            DapKind::Python => match Some(crate::pyenv::of(&self.root, &self.root)).filter(|py| py.has("debugpy")) {
                Some(py) => (
                    format!("{} -m debugpy.adapter", py.cmd),
                    json!({"type": "python", "request": "launch", "program": cfg.program, "args": cfg.args, "cwd": cfg.cwd, "env": env_map, "stopOnEntry": cfg.stop_on_entry, "console": "internalConsole", "justMyCode": true, "redirectOutput": true}),
                ),
                None => return fail("Para depurar Python hace falta debugpy (pip install debugpy)"),
            },
            DapKind::Node => match (js_debug(), have("node")) {
                (Some(js), true) => (
                    format!("node {}", crate::run::q(&js)),
                    json!({"type": "pwa-node", "request": "launch", "name": cfg.name, "program": cfg.program, "args": cfg.args, "cwd": cfg.cwd, "env": env_map, "stopOnEntry": cfg.stop_on_entry, "console": "internalConsole", "outputCapture": "std"}),
                ),
                (_, false) => return fail("Para depurar JavaScript hace falta Node"),
                (None, true) => return fail("Para depurar JavaScript hace falta js-debug: el «js-debug-dap» de github.com/microsoft/vscode-js-debug/releases, descomprimido en ~/.local/share/cid/js-debug"),
            },
            DapKind::Lldb => match lldb_dap() {
                Some(l) => {
                    let env: Vec<String> = cfg.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    (l.to_string(), json!({"program": cfg.program, "args": cfg.args, "cwd": cfg.cwd, "env": env, "stopOnEntry": cfg.stop_on_entry}))
                }
                None => return fail("Para depurar con lldb hace falta lldb-dap (en el paquete lldb)"),
            },
            DapKind::Gdb => match gdb() {
                Some(g) => {
                    // Los de Rust, con `rust-gdb`: enseña un Vec o un String como lo que son.
                    rust = cfg!(unix) && self.root.join("Cargo.toml").is_file() && have("rust-gdb") && !g.to_string_lossy().contains(' ');
                    let bin = if rust { "rust-gdb".to_string() } else { crate::run::q(&g) };
                    (format!("{bin} -q -i dap"), launch_args(&cfg, true))
                }
                None if have("gdb") => return fail("El gdb que hay no sirve para depurar desde aquí: está compilado sin Python. Instala el de tu sistema, o lldb"),
                None => return fail("Para depurar hace falta gdb o lldb"),
            },
            DapKind::Custom(cmd) => (cmd.clone(), launch_args(&cfg, cmd.contains("gdb"))),
        };
        let node = cfg.kind == DapKind::Node;
        let mut aw = split_args(&adapter);
        let bin = aw.remove(0);
        if cfg.kind == DapKind::Gdb {
            aw.extend(["-iex".into(), format!("python exec({})", json!(GDB_LOG))]);
        }
        // js-debug escucha en un puerto (libre) en vez de hablar por stdio.
        let port = if node { std::net::TcpListener::bind("127.0.0.1:0").ok().and_then(|l| l.local_addr().ok()).map(|a| a.port()) } else { None };
        if let Some(p) = port {
            aw.push(p.to_string());
            aw.push("127.0.0.1".into());
        }
        let mut cmd = crate::sys::command(&bin);
        cmd.args(&aw).current_dir(&self.root);
        if let Some(g) = gdb().filter(|_| rust) {
            cmd.env("RUST_GDB", g);
        }
        for (k, v) in place.env() {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            };
        }
        let mut cmd = crate::apart::with(cmd);
        crate::procs::own_group(&mut cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("{bin}: {e}"))?;
        let errs: Arc<Mutex<Vec<String>>> = Default::default();
        if let Some(err) = child.stderr.take() {
            let errs = errs.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(err).lines().map_while(Result::ok) {
                    eprintln!("dap: {l}");
                    // Por si se cierra: las últimas dirán por qué.
                    let mut e = errs.lock().unwrap_or_else(|e| e.into_inner());
                    e.push(l);
                    if e.len() > 20 {
                        e.remove(0);
                    }
                }
            });
        }
        let (tx, rx) = channel();
        let out: Box<dyn Write + Send> = match port {
            Some(p) => {
                // Lo que dice al arrancar no importa; se lee para que no se llene.
                if let Some(o) = child.stdout.take() {
                    std::thread::spawn(move || for _ in BufReader::new(o).lines().map_while(Result::ok) {});
                }
                // Se conecta en otro hilo (esperar a que arranque js-debug, hasta
                // 6 s, dejaba la ventana congelada); lo que se manda mientras
                // espera a su cola.
                connect_async(p, tx, ctx.clone())
            }
            None => {
                let o = child.stdout.take().unwrap();
                let c2 = ctx.clone();
                std::thread::spawn(move || read_loop(o, tx, c2));
                Box::new(child.stdin.take().unwrap())
            }
        };
        let gdb = cfg.kind == DapKind::Gdb || matches!(&cfg.kind, DapKind::Custom(c) if c.contains("gdb"));
        // La ruta, corta: dentro del proyecto, relativa; si no, con «~».
        let shown = cfg.program.strip_prefix(&self.root).map(|p| p.display().to_string()).unwrap_or_else(|_| crate::chrome::short_path(&cfg.program.to_string_lossy()));
        let mut s = Session::new(Some(child), out, rx, port, cfg, gdb);
        s.errs = errs;
        if let Some(a) = agent {
            s.title = format!("{} · {}", s.title, tr("agente"));
            s.agent = Some(Box::new(a));
        }
        s.say(&format!("{} {shown} ({bin})", tr("Depurando")), false);
        s.initialize(if node { "pwa-node" } else { "cid" });
        s.send("launch", launch, 0);
        self.debug.session = Some(s);
        self.debug.show = true;
        self.term_open = true;
        Ok(())
    }

    pub fn stop_debug(&mut self) {
        for mut s in [self.debug.session.take(), self.debug.parent.take()].into_iter().flatten() {
            if s.state != State::Ended {
                s.send("disconnect", json!({"terminateDebuggee": true}), 0);
            }
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if let Some(c) = s.child.as_mut() {
                    crate::procs::kill_tree(c);
                    let _ = c.wait();
                }
            });
        }
    }

    /// continue, next, stepIn, stepOut, pause.
    pub fn debug_cmd(&mut self, cmd: &str) {
        let Some(s) = &mut self.debug.session else { return };
        match cmd {
            "pause" if s.state == State::Running => {
                let t = s.thread;
                s.send("pause", json!({"threadId": t}), 0);
            }
            "continue" | "next" | "stepIn" | "stepOut" if s.state == State::Stopped => {
                let t = s.thread;
                s.send(cmd, json!({"threadId": t}), 0);
                s.state = State::Running;
                s.frames.clear();
                s.vars.clear();
            }
            _ => {}
        }
    }

    pub fn toggle_breakpoint(&mut self, line: Option<usize>) {
        let Some(d) = self.doc() else { return };
        let Some(path) = d.path.clone() else { return };
        let line = line.unwrap_or_else(|| d.buf.line_of(d.caret));
        let there = self.debug.breakpoints.get(&path).is_some_and(|l| l.contains_key(&line));
        self.breakpoint_set(path, line, (!there).then(Default::default));
    }

    /// La consola de depuración: evalúa una expresión (o una orden del depurador).
    pub fn debug_eval(&mut self, expr: String) {
        let Some(s) = &mut self.debug.session else { return };
        let expr = expr.trim().to_string();
        if expr.is_empty() || s.state == State::Ended {
            return;
        }
        s.say(&format!("› {expr}"), false);
        // Con gdb, «repl» ejecuta órdenes suyas; una expresión suelta va como «watch».
        let first = expr.split_whitespace().next().unwrap_or("").trim_end_matches(['/', ' ']);
        let first = first.split('/').next().unwrap_or(first);
        let context = if !s.gdb || GDB_CMDS.contains(&first) { "repl" } else { "watch" };
        let mut args = json!({"expression": expr, "context": context});
        if s.state == State::Stopped {
            if let Some(f) = s.frames.get(s.frame_sel) {
                args["frameId"] = json!(f.id);
            }
        }
        s.send("evaluate", args, 0);
        if self.debug.history.last() != Some(&expr) {
            self.debug.history.push(expr);
        }
        self.debug.hist_pos = self.debug.history.len();
    }

    /// Dónde está parado el programa (para resaltar la línea).
    pub fn exec_line(&self, path: Option<&PathBuf>) -> Option<usize> {
        let s = self.debug.session.as_ref()?;
        let f = s.frames.get(s.frame_sel)?;
        (f.path.as_ref() == path && path.is_some()).then_some(f.line)
    }

    fn select_frame(&mut self, i: usize, show: bool) {
        let Some(s) = &mut self.debug.session else { return };
        let Some(f) = s.frames.get(i).cloned() else { return };
        s.frame_sel = i;
        s.vars.clear();
        s.send("scopes", json!({"frameId": f.id}), 0);
        if let Some(p) = f.path {
            if show && p.exists() {
                self.open_path(&p);
                if let Some(d) = self.doc_mut() {
                    let pos = d.buf.line_start(f.line.min(d.buf.len_lines().saturating_sub(1)));
                    d.caret = pos;
                    d.anchor = pos;
                    d.center = true;
                }
            }
        }
    }

    pub fn debug_tick(&mut self) {
        // La sesión de arriba de js-debug: lo que escribe, y que siga contestando.
        if let (Some(p), Some(s)) = (&mut self.debug.parent, &mut self.debug.session) {
            while let Ok(v) = p.rx.try_recv() {
                match (v["type"].as_str(), v["event"].as_str()) {
                    (Some("request"), _) => p.reply(&v, v["command"] == "startDebugging"),
                    (Some("event"), Some("output")) => {
                        let b = &v["body"];
                        let cat = b["category"].as_str().unwrap_or("console");
                        let raw = b["output"].as_str().unwrap_or("");
                        if cat == "stdout" || cat == "stderr" {
                            s.program_output(raw, cat == "stderr");
                        } else if cat != "telemetry" {
                            s.say(raw.trim_end_matches('\n'), false);
                        }
                    }
                    _ => {}
                }
            }
        }
        let root = self.root.clone();
        let Some(s) = &mut self.debug.session else { return };
        let mut msgs = Vec::new();
        let gone = loop {
            match s.rx.try_recv() {
                Ok(v) => msgs.push(v),
                Err(e) => break e == TryRecvError::Disconnected,
            }
        };
        let mut jump: Option<usize> = None;
        let mut send_bps = false;
        let mut child_cfg: Option<(String, Value)> = None;
        for v in msgs {
            match v["type"].as_str() {
                // Lo que pide el adaptador: js-debug, una sesión por programa.
                Some("request") => {
                    let ok = v["command"] == "startDebugging" && s.port.is_some();
                    s.reply(&v, ok);
                    if ok {
                        let a = &v["arguments"];
                        child_cfg = Some((a["request"].as_str().unwrap_or("launch").to_string(), a["configuration"].clone()));
                    }
                }
                Some("event") => {
                    let b = &v["body"];
                    match v["event"].as_str().unwrap_or("") {
                        "initialized" => send_bps = true,
                        "stopped" => {
                            s.state = State::Stopped;
                            s.thread = b["threadId"].as_i64().unwrap_or(s.thread);
                            // Al calcular algo que llama a una función, gdb dice que se ha
                            // parado por eso: sigue parado donde estaba y por lo mismo.
                            let why = b["reason"].as_str().unwrap_or("");
                            if why != "function call" || s.reason.is_empty() {
                                s.reason = why.to_string();
                            }
                            if let Some(a) = &mut s.agent {
                                a.stopped(b);
                            }
                            let t = s.thread;
                            s.send("stackTrace", json!({"threadId": t, "levels": 50}), 0);
                        }
                        "continued" => {
                            s.state = State::Running;
                            s.frames.clear();
                            s.vars.clear();
                        }
                        "output" => {
                            let cat = b["category"].as_str().unwrap_or("console");
                            // Sin los avisos de gdb de antes de cargar el programa.
                            let raw = b["output"].as_str().unwrap_or("");
                            let noise = raw.contains("No source file named") || raw.trim_end().ends_with("pending.") || raw.starts_with("No symbol table is loaded.") || (raw.starts_with("Function \"") && raw.contains("\" not defined"));
                            if cat != "telemetry" && !noise {
                                let text: String = raw.chars().filter(|c| !('\u{2600}'..='\u{27bf}').contains(c) && *c != '\u{fe0f}' && *c != '\r').collect();
                                if cat == "stdout" || cat == "stderr" {
                                    s.program_output(&text, cat == "stderr");
                                } else {
                                    let from = s.output.len();
                                    s.say(text.trim_end_matches('\n'), false);
                                    // Lo que apunta un punto de parada llega así (lo de js-debug y debugpy, también).
                                    s.output.iter_mut().skip(from).for_each(|l| l.program = true);
                                }
                            }
                        }
                        "breakpoint" => {
                            if let Some(a) = &mut s.agent {
                                a.found(&b["breakpoint"], None);
                            }
                        }
                        "exited" => {
                            let c = b["exitCode"].as_i64().unwrap_or(0);
                            s.exit = b["exitCode"].as_i64();
                            s.say(&format!("{} {c}", tr("El programa terminó con el código")), c != 0);
                        }
                        "terminated" => {
                            diag::note(Area::Debug, Level::Info, "Ha acabado el programa depurado", &[]);
                            s.state = State::Ended;
                            s.frames.clear();
                            s.vars.clear();
                        }
                        _ => {}
                    }
                }
                Some("response") => {
                    let req = v["request_seq"].as_i64().unwrap_or(0);
                    let (cmd, tag) = s.pending.remove(&req).unwrap_or_default();
                    // Lo que ha preguntado el agente se le contesta a él.
                    if let Some(a) = s.agent.as_mut().filter(|_| cmd == "evaluate" && tag > 0) {
                        a.answered(tag, &v);
                        continue;
                    }
                    if v["success"] == false {
                        let m = v["message"].as_str().unwrap_or("error");
                        if cmd != "disconnect" {
                            s.say(&format!("{cmd}: {m}"), true);
                        }
                        if cmd == "launch" {
                            s.state = State::Ended;
                            s.broken = true;
                        }
                        continue;
                    }
                    let b = &v["body"];
                    match cmd.as_str() {
                        "initialize" => {
                            s.filters = b["exceptionBreakpointFilters"].as_array().into_iter().flatten().filter_map(|f| f["filter"].as_str().map(str::to_string)).collect();
                        }
                        "setBreakpoints" | "setFunctionBreakpoints" | "setExceptionBreakpoints" => {
                            if let Some(a) = &mut s.agent {
                                a.placed(b, tag);
                            }
                        }
                        "launch" => {
                            if s.state == State::Starting {
                                s.state = State::Running;
                            }
                        }
                        "stackTrace" => {
                            s.frames = b["stackFrames"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|f| Frame {
                                    id: f["id"].as_i64().unwrap_or(0),
                                    name: f["name"].as_str().unwrap_or("?").to_string(),
                                    path: f["source"]["path"].as_str().map(PathBuf::from),
                                    line: f["line"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
                                })
                                .collect();
                            // La primera con fuente propia (para el agente, del proyecto).
                            let ours = s.agent.as_ref().and_then(|_| s.frames.iter().position(|f| f.path.as_ref().is_some_and(|p| p.starts_with(&root) && p.exists())));
                            let first = ours.or_else(|| s.frames.iter().position(|f| f.path.as_ref().is_some_and(|p| p.exists()))).unwrap_or(0);
                            jump = Some(first);
                        }
                        "scopes" => {
                            s.vars.clear();
                            let scopes: Vec<(String, i64, bool)> = b["scopes"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|sc| (sc["name"].as_str().unwrap_or("").to_string(), sc["variablesReference"].as_i64().unwrap_or(0), sc["expensive"] == true))
                                .collect();
                            for (name, r, expensive) in scopes {
                                let open = !expensive && !name.contains("Register");
                                s.vars.push(VarRow { depth: 0, name, value: String::new(), reference: r, open });
                                if open && r > 0 {
                                    s.send("variables", json!({"variablesReference": r}), r);
                                }
                            }
                        }
                        "evaluate" => {
                            let r = b["result"].as_str().unwrap_or("");
                            if !r.is_empty() {
                                for l in r.lines() {
                                    s.say(l, false);
                                }
                            }
                            // Por si ha cambiado algo (p. ej. `set var`), las variables otra vez.
                            if s.state == State::Stopped {
                                if let Some(f) = s.frames.get(s.frame_sel) {
                                    let id = f.id;
                                    s.send("scopes", json!({"frameId": id}), 0);
                                }
                            }
                        }
                        "variables" => {
                            let Some(at) = s.vars.iter().position(|r| r.reference == tag && r.open) else { continue };
                            let depth = s.vars[at].depth + 1;
                            // Quitar lo que hubiera debajo.
                            let end = s.vars[at + 1..].iter().position(|r| r.depth < depth).map(|k| at + 1 + k).unwrap_or(s.vars.len());
                            s.vars.drain(at + 1..end);
                            let rows: Vec<VarRow> = b["variables"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|x| VarRow {
                                    depth,
                                    name: x["name"].as_str().unwrap_or("").to_string(),
                                    value: x["value"].as_str().unwrap_or("").to_string(),
                                    reference: x["variablesReference"].as_i64().unwrap_or(0),
                                    open: false,
                                })
                                .collect();
                            s.vars.splice(at + 1..at + 1, rows);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // El adaptador se ha cerrado sin decir que acababa.
        if gone && s.state != State::Ended {
            let why = s.errs.lock().map(|e| e.join("\n")).unwrap_or_default();
            s.say(&if why.trim().is_empty() { tr("El depurador se ha cerrado").into_owned() } else { why }, true);
            s.state = State::Ended;
            s.broken = true;
            s.frames.clear();
            s.vars.clear();
        }
        let mine = s.agent.is_some();
        if send_bps {
            let mut bps = self.debug.breakpoints.clone();
            // Y los ficheros donde solo hay puntos del agente.
            for p in s.agent.iter().flat_map(|a| a.files()) {
                bps.entry(p).or_default();
            }
            for (p, l) in bps {
                s.set_breakpoints(&p, &l);
            }
            let filters = s.agent.as_mut().map(|a| a.filters(&s.filters)).unwrap_or_default();
            if let Some((list, tag)) = s.agent.as_mut().and_then(|a| a.functions()) {
                s.send("setFunctionBreakpoints", list, tag);
            }
            s.send("setExceptionBreakpoints", json!({"filters": filters}), crate::agentdebug::THROWN);
            s.send("configurationDone", json!({}), 0);
        }
        if let Some(i) = jump {
            // Si lo lleva el agente, sin quitarle al usuario el fichero que tiene delante.
            self.select_frame(i, !mine);
        }
        if let Some((request, conf)) = child_cfg {
            self.start_child_session(&request, conf);
        }
    }

    /// js-debug: otra conexión para el programa que se depura de verdad; la
    /// de arriba queda detrás.
    fn start_child_session(&mut self, request: &str, conf: Value) {
        let Some(parent) = self.debug.session.take() else { return };
        let Some(port) = parent.port else {
            self.debug.session = Some(parent);
            return;
        };
        let (tx, rx) = channel();
        let stream = connect_async(port, tx, self.ctx.clone());
        let mut parent = parent;
        let mut s = Session::new(None, stream, rx, None, parent.cfg.clone(), false);
        (s.title, s.output, s.agent, s.errs) = (parent.title.clone(), parent.output.clone(), parent.agent.take(), parent.errs.clone());
        s.initialize("pwa-node");
        s.send(request, conf, 0);
        self.debug.session = Some(s);
        self.debug.parent = Some(parent);
    }

    pub fn debug_active(&self) -> bool {
        self.debug.session.is_some()
    }

    /// La pestaña «Depurar» del panel de abajo.
    pub fn debug_ui(&mut self, ui: &mut Ui, body: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let p = ui.painter_at(body);
        p.rect_filled(body, 0.0, t.surface);
        let Some(sess) = &self.debug.session else { return };
        let state = sess.state;
        // La barra de botones.
        let bar = Rect::from_min_size(body.min, vec2(body.width(), (s * 2.2).round()));
        p.rect_filled(bar, 0.0, crate::theme::mix(t.surface, t.bg, 0.5));
        let (txt, color) = match state {
            State::Starting => (tr("Arrancando…").into_owned(), t.warn),
            State::Running => (tr("En marcha").into_owned(), t.warn),
            State::Stopped => {
                let why = match sess.reason.as_str() {
                    "breakpoint" | "function breakpoint" | "data breakpoint" => tr("en un punto de parada"),
                    "step" => tr("tras un paso"),
                    "pause" => tr("en pausa"),
                    "exception" => tr("por una excepción"),
                    "entry" => tr("al empezar"),
                    "signal" => tr("por una señal"),
                    "function call" => tr("tras llamar a una función"),
                    other => std::borrow::Cow::Owned(other.to_string()),
                };
                (format!("{} {why}", tr("Parado")), t.accent)
            }
            State::Ended => (tr("Terminado").into_owned(), t.muted),
        };
        let st = p.text(pos2(bar.left() + 12.0, bar.center().y), Align2::LEFT_CENTER, format!("{} · {txt}", sess.title), ui_bold(s * 0.92), color);
        let stopped = state == State::Stopped;
        // Los botones, detrás del texto (que no se monten).
        let mut x = (bar.left() + 260.0).max(st.right() + 18.0);
        let mut act: Option<&str> = None;
        let buttons: [(&str, &str, bool); 6] = [
            ("continue", "Seguir F5", stopped),
            ("pause", "Pausar", state == State::Running),
            ("next", "Siguiente F10", stopped),
            ("stepIn", "Entrar F11", stopped),
            ("stepOut", "Salir Shift+F11", stopped),
            ("stop", "Parar Shift+F5", state != State::Ended),
        ];
        for (cmd, label, on) in buttons {
            let w = crate::widgets::text_w(&p, &tr(label), ui_bold(s * 0.9)) + 22.0;
            let r = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(w, bar.height() - 6.0));
            if outline_button(ui, r, Id::unique(("dbg", cmd)), label, lk, on).clicked() && on {
                act = Some(cmd);
            }
            x += w + 6.0;
        }
        if state == State::Ended {
            let w = crate::widgets::text_w(&p, &tr("Otra vez"), ui_bold(s * 0.9)) + 22.0;
            let r = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(w, bar.height() - 6.0));
            if outline_button(ui, r, Id::unique("dbg-again"), "Otra vez", lk, true).clicked() {
                act = Some("again");
            }
        }
        let cfg = sess.cfg.clone();
        match act {
            Some("stop") => self.actions.push(Action::DebugStop),
            Some("again") => {
                self.start_debug_cfg(cfg, &ui.ctx().clone());
            }
            Some(c) => self.debug_cmd(c),
            None => {}
        }
        // Tres columnas: la pila, las variables y la salida.
        let area = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max);
        let w1 = (area.width() * 0.24).max(180.0);
        let w2 = (area.width() * 0.36).max(220.0);
        let stack = Rect::from_min_size(area.min, vec2(w1, area.height()));
        let vars = Rect::from_min_size(pos2(stack.right(), area.top()), vec2(w2, area.height()));
        let outr = Rect::from_min_max(pos2(vars.right(), area.top()), area.max);
        p.vline(stack.right(), area.y_range(), egui::Stroke::new(1.0, t.border));
        p.vline(vars.right(), area.y_range(), egui::Stroke::new(1.0, t.border));
        let font = ui_font(s * 0.92);
        let mono = egui::FontId::monospace(self.settings.font_size * 0.88);
        let rh = (s * 1.75).round();
        let head = |r: Rect, text: &str| {
            p.text(pos2(r.left() + 10.0, r.top() + rh * 0.55), Align2::LEFT_CENTER, tr(text), ui_bold(s * 0.85), t.muted);
        };
        head(stack, "Pila");
        head(vars, "Variables");
        head(outr, "Consola de depuración");
        let Some(sess) = self.debug.session.as_ref() else { return };
        // La pila.
        let mut pick_frame = None;
        for (i, f) in sess.frames.iter().enumerate() {
            let r = Rect::from_min_size(pos2(stack.left() + 4.0, stack.top() + rh * (i as f32 + 1.1)), vec2(stack.width() - 8.0, rh));
            if r.bottom() > stack.bottom() {
                break;
            }
            let resp = ui.interact(r, Id::unique(("frame", i)), Sense::click());
            if i == sess.frame_sel || resp.hovered() {
                p.rect_filled(r, 4.0, if i == sess.frame_sel { crate::theme::alpha(t.accent, 0.18) } else { t.raised });
            }
            let file = f.path.as_ref().and_then(|p| p.file_name()).map(|n| format!("  {}:{}", n.to_string_lossy(), f.line + 1)).unwrap_or_default();
            let label = elide(&p, &format!("{}{file}", f.name), font.clone(), r.width() - 12.0);
            p.text(pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, label, font.clone(), if f.path.is_some() { t.fg } else { t.muted });
            if resp.clicked() {
                pick_frame = Some(i);
            }
        }
        if sess.frames.is_empty() && state == State::Running {
            p.text(pos2(stack.left() + 10.0, stack.top() + rh * 1.6), Align2::LEFT_CENTER, tr("(en marcha)"), font.clone(), t.muted);
        }
        // Las variables.
        let mut toggle = None;
        for (i, v) in sess.vars.iter().enumerate() {
            let r = Rect::from_min_size(pos2(vars.left() + 4.0, vars.top() + rh * (i as f32 + 1.1)), vec2(vars.width() - 8.0, rh));
            if r.bottom() > vars.bottom() {
                break;
            }
            let x0 = r.left() + 6.0 + v.depth as f32 * 14.0;
            if v.reference > 0 {
                let resp = ui.interact(r, Id::unique(("var", i)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r, 4.0, t.raised);
                }
                let c = pos2(x0 + 4.0, r.center().y);
                let h = 3.5;
                let pts = if v.open { vec![c + vec2(-h, -h * 0.6), c + vec2(h, -h * 0.6), c + vec2(0.0, h * 0.8)] } else { vec![c + vec2(-h * 0.6, -h), c + vec2(h * 0.8, 0.0), c + vec2(-h * 0.6, h)] };
                p.add(egui::Shape::convex_polygon(pts, t.muted, egui::Stroke::NONE));
                if resp.clicked() {
                    toggle = Some(i);
                }
            }
            let nx = x0 + 14.0;
            if v.depth == 0 {
                p.text(pos2(nx, r.center().y), Align2::LEFT_CENTER, &v.name, ui_bold(s * 0.9), t.fg);
            } else {
                let name_w = crate::widgets::text_w(&p, &v.name, mono.clone());
                p.text(pos2(nx, r.center().y), Align2::LEFT_CENTER, &v.name, mono.clone(), t.blue);
                let val = elide(&p, &format!("= {}", v.value), mono.clone(), (r.right() - nx - name_w - 12.0).max(20.0));
                p.text(pos2(nx + name_w + 8.0, r.center().y), Align2::LEFT_CENTER, val, mono.clone(), t.fg);
            }
        }
        // La consola: abajo, la línea para escribir; encima, la salida (las últimas que quepan).
        let input_h = (s * 2.0).round();
        let input = Rect::from_min_max(pos2(outr.left() + 8.0, outr.bottom() - input_h - 6.0), pos2(outr.right() - 8.0, outr.bottom() - 6.0));
        let fid = Id::unique("dbg-console");
        let hint = if state == State::Stopped { "Expresión u orden (Intro) · flecha arriba: las anteriores" } else { "Expresión u orden del depurador" };
        let mut line = std::mem::take(&mut self.debug.console);
        let resp = crate::widgets::field(ui, input, fid, &mut line, hint, lk, true);
        let (enter, up, down) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if resp.lost_focus() && enter {
            self.debug_eval(std::mem::take(&mut line));
            ui.memory_mut(|m| m.request_focus(fid));
        } else if resp.has_focus() && (up || down) && !self.debug.history.is_empty() {
            let n = self.debug.history.len();
            let pos = if up { self.debug.hist_pos.saturating_sub(1) } else { (self.debug.hist_pos + 1).min(n) };
            self.debug.hist_pos = pos;
            line = self.debug.history.get(pos).cloned().unwrap_or_default();
        }
        self.debug.console = line;
        let Some(sess) = self.debug.session.as_ref() else { return };
        let n = (((input.top() - outr.top() - rh * 1.2) / (rh * 0.9)).floor() as usize).max(1);
        let lines: Vec<&Line> = sess.output.iter().rev().take(n).collect();
        for (k, l) in lines.iter().rev().enumerate() {
            let y = outr.top() + rh * 1.1 + k as f32 * rh * 0.9;
            let txt = elide(&p, &l.text, mono.clone(), outr.width() - 20.0);
            p.text(pos2(outr.left() + 10.0, y + rh * 0.45), Align2::LEFT_CENTER, txt, mono.clone(), if l.err { t.red } else { t.fg });
        }
        if let Some(i) = pick_frame {
            self.select_frame(i, true);
        }
        if let Some(i) = toggle {
            let s = self.debug.session.as_mut().unwrap();
            let open = !s.vars[i].open;
            s.vars[i].open = open;
            let r = s.vars[i].reference;
            if open {
                s.send("variables", json!({"variablesReference": r}), r);
            } else {
                let depth = s.vars[i].depth;
                let end = s.vars[i + 1..].iter().position(|x| x.depth <= depth).map(|k| i + 1 + k).unwrap_or(s.vars.len());
                s.vars.drain(i + 1..end);
            }
        }
        if state == State::Running || state == State::Starting {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_and_frames() {
        assert_eq!(split_args("target/debug/x --n 3 \"a b\" ''"), ["target/debug/x", "--n", "3", "a b", ""]);
        let m = frame_msg(&json!({"a": 1}));
        assert_eq!(String::from_utf8(m).unwrap(), "Content-Length: 7\r\n\r\n{\"a\":1}");
        let (tx, rx) = channel();
        let data = b"Content-Length: 7\r\n\r\n{\"a\":1}Content-Length: 7\r\n\r\n{\"b\":2}".to_vec();
        read_loop(std::io::Cursor::new(data), tx, egui::Context::default());
        assert_eq!(rx.try_recv().unwrap()["a"], 1);
        assert_eq!(rx.try_recv().unwrap()["b"], 2);
    }
}
