//! Sesiones remotas: editar ficheros de otra máquina con el `ssh` del sistema.
//! Se conecta directo (red local), por un proxy (SOCKS5 o HTTP, o una orden
//! propia) o saltando por otras máquinas (`ProxyJump`). La primera conexión
//! se abre en una terminal (para la contraseña o el 2FA) y deja una conexión
//! maestra (`ControlMaster`) que reutilizan listar, abrir y guardar; esa
//! terminal, y las que se abran con un fichero remoto activo, entran en la
//! carpeta remota.

use crate::app::{Action, App};
use crate::diag::{self, Area, Level};
use crate::fault::{Fault, Left, SyncError, SyncOp, SyncWhy};
use crate::i18n::tr;
use crate::job::{self, Job};
use crate::widgets::{button, field, outline_button, text_w, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Ui};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RemoteConn {
    pub name: String,
    /// `máquina` o `usuario@máquina` (vale un `Host` de ~/.ssh/config).
    pub host: String,
    pub port: u16,
    /// La clave privada (vacío: la del agente o la de siempre).
    pub key: String,
    /// "direct", "proxy" o "jump".
    pub mode: String,
    /// socks5://máquina:puerto, http://máquina:puerto, o una ProxyCommand entera.
    pub proxy: String,
    /// Los saltos: «usuario@bastión1,bastión2».
    pub jumps: String,
    /// La carpeta remota del proyecto.
    pub path: String,
}

/// Un fichero remoto abierto: la conexión y su ruta allí.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteFile {
    pub conn: RemoteConn,
    pub path: String,
    #[serde(default)]
    pub unsynced: bool,
}

/// Un fichero que se está subiendo. Aunque se suelte (se cierra la pestaña, se
/// vuelve a guardar), lo que ya está en la cola se sube.
pub struct Upload {
    job: Job<Result<String, SyncError>>,
    pub close_after: bool,
    /// Lo ha pedido el usuario (y no el autoguardado): si falla, se le cuenta.
    ask: bool,
}

// Una cola por destino, compartida por todas las ventanas. El cerrojo solo
// protege la cola, nunca se mantiene mientras se espera a SSH.
type Turn = Box<dyn FnOnce() + Send>;
type Destination = (String, u16, String);
fn enqueue(key: Destination, turn: Turn) {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{LazyLock, Mutex};
    static QUEUES: LazyLock<Mutex<HashMap<Destination, VecDeque<Turn>>>> = LazyLock::new(Default::default);
    let queues = || QUEUES.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = queues();
    if let Some(queue) = q.get_mut(&key) {
        queue.push_back(turn);
        return;
    }
    q.insert(key.clone(), VecDeque::new());
    drop(q);
    job::detach("cola de subidas", move || {
        let mut current = turn;
        loop {
            // Uno que se cae no deja atascados a los de detrás.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(current));
            let mut q = queues();
            match q.get_mut(&key).and_then(VecDeque::pop_front) {
                Some(next) => current = next,
                None => {
                    q.remove(&key);
                    break;
                }
            }
        }
    });
}

/// Lo que hay en una carpeta de allí: el nombre, si es carpeta y lo que ocupa.
type Listing = Vec<(String, bool, u64)>;

/// Lo que se ha pedido a otra máquina.
enum Got {
    List(String, Result<Listing, SyncError>),
    /// La suma (`cksum`) y el contenido.
    Opened(String, Result<(String, Vec<u8>), SyncError>),
}

/// Lo que se ha visto al comprobar un fichero abierto.
struct Seen {
    conn: RemoteConn,
    path: String,
    sum: String,
    /// El contenido, si ha cambiado allí. Si no, es la suma de uno que no se
    /// conocía (traído de la sesión).
    changed: Option<Vec<u8>>,
}

/// Por qué no ha ido bien una orden de ssh.
enum Fail {
    Launch(std::io::Error),
    /// No ha podido ssh: no conecta, o se ha cortado.
    Link(String),
    /// Ha fallado allí: con qué código, lo que escribió y lo que dijo.
    There(Option<i32>, String, String),
}

impl Fail {
    fn why(self) -> SyncWhy {
        match self {
            Fail::Launch(e) => SyncWhy::NoSsh(e),
            Fail::Link(t) => SyncWhy::from_ssh(&t),
            Fail::There(_, _, t) => SyncWhy::from_there(&t),
        }
    }
}

// Con qué sale el guion de subida según hasta dónde ha llegado.
const NO_TEMP: i32 = 11;
const SHORT: i32 = 12;
const CLOSED: i32 = 13;
const UNSEEN: i32 = 14;
const HALF: i32 = 15;

/// Lo que se hace allí para guardar: primero a un temporal, comprobado que ha
/// llegado entero, y luego copiado encima (así se queda con sus permisos y su
/// dueño). Con `cat > fichero` directamente, si se cortaba la conexión el
/// fichero de allí se quedaba vacío. Si falla ya escribiendo en su sitio, el
/// temporal no se borra: es lo único entero que hay allí, y se dice cuál es.
fn upload_script(path: &str, n: usize) -> String {
    let q = quote(path);
    format!(
        "t=$(mktemp) || exit {NO_TEMP}; \
         {{ cat > \"$t\" && [ \"$(wc -c < \"$t\" | tr -d ' ')\" = {n} ]; }} || {{ rm -f \"$t\"; exit {SHORT}; }}; \
         (: >> {q}) || {{ rm -f \"$t\"; exit {CLOSED}; }}; \
         cat \"$t\" > {q} || {{ echo \"$t\"; exit {HALF}; }}; \
         rm -f \"$t\"; cksum {q} || exit {UNSEEN}"
    )
}

/// En qué ha quedado una subida que no ha ido bien.
fn upload_error(f: Fail) -> SyncError {
    let Fail::There(code, out, _) = &f else { return SyncError::sending(f.why()) };
    let (op, left) = match *code {
        Some(NO_TEMP) => (SyncOp::Stage, Left::Same),
        Some(SHORT) => (SyncOp::Arrive, Left::Same),
        Some(CLOSED) => (SyncOp::Place, Left::Same),
        Some(HALF) => (SyncOp::Place, Left::Partial(out.trim().to_string())),
        Some(UNSEEN) => (SyncOp::Check, Left::Placed),
        _ => (SyncOp::Send, Left::Unknown),
    };
    let why = match f.why() {
        // Sin decir nada: lo que faltaba se quedó por el camino.
        SyncWhy::Other(t) if t.is_empty() && op == SyncOp::Arrive => SyncWhy::Cut,
        w => w,
    };
    SyncError { op, why, left }
}

/// La suma que dice `cksum`.
fn first_word(out: &[u8]) -> String {
    String::from_utf8_lossy(out).split_whitespace().next().unwrap_or("").to_string()
}

/// `cksum fichero && cat fichero` → (la suma, el contenido).
fn split_sum(out: Vec<u8>) -> (String, Vec<u8>) {
    match out.iter().position(|b| *b == b'\n') {
        Some(i) => (String::from_utf8_lossy(&out[..i]).split_whitespace().next().unwrap_or("").to_string(), out[i + 1..].to_vec()),
        None => (String::new(), out),
    }
}

fn sum_key(conn: &RemoteConn, path: &str) -> String {
    format!("{}:{path}", conn.label())
}

#[derive(Default)]
pub struct RemoteState {
    asked: Vec<Job<Got, RemoteConn>>,
    /// La comprobación de cada poco.
    looking: Option<Job<Vec<Seen>>>,
    /// La conexión que se está editando en Ajustes.
    pub sel: usize,
    /// La suma de cada fichero remoto abierto, tal como se conoce aquí.
    sums: std::collections::HashMap<String, String>,
    last_poll: Option<std::time::Instant>,
    /// Cuándo se empezó a subir cada fichero: lo que trae una comprobación
    /// empezada antes no vale (podría haber leído el fichero a medio subir).
    uploaded: std::collections::HashMap<String, std::time::Instant>,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(not(windows))]
fn control_path() -> String {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    format!("{dir}/cid-ssh-%C")
}

/// La orden que atraviesa un proxy: `nc` o, en Windows sin él, el `connect`
/// que trae Git.
fn proxy_command(kind: &str, hp: &str) -> String {
    if cfg!(windows) && !crate::sys::have("nc") {
        if let Some(c) = crate::sys::which("connect") {
            let flag = match kind {
                "5" => "-S",
                "4" => "-4 -S",
                _ => "-H",
            };
            return format!("\"{}\" {flag} {hp} %h %p", c.display());
        }
    }
    format!("nc -X {kind} -x {hp} %h %p")
}

impl RemoteConn {
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.host.clone()
        } else {
            self.name.clone()
        }
    }

    /// Las opciones de ssh para conectar así (sin la máquina).
    pub fn ssh_args(&self, batch: bool) -> Vec<String> {
        // La conexión maestra: el ssh de Windows no la tiene (allí cada
        // orden se autentica otra vez, con la clave o el agente).
        #[cfg(not(windows))]
        let mut a: Vec<String> = vec!["-o".into(), "ControlMaster=auto".into(), "-o".into(), format!("ControlPath={}", control_path()), "-o".into(), "ControlPersist=600".into()];
        #[cfg(windows)]
        let mut a: Vec<String> = Vec::new();
        a.extend(["-o".into(), "ServerAliveInterval=30".into()]);
        if batch {
            a.extend(["-o".into(), "BatchMode=yes".into(), "-o".into(), "ConnectTimeout=15".into()]);
        }
        if self.port != 0 && self.port != 22 {
            a.extend(["-p".into(), self.port.to_string()]);
        }
        if !self.key.trim().is_empty() {
            a.extend(["-i".into(), crate::dialogs::expand_home(self.key.trim())]);
        }
        match self.mode.as_str() {
            "jump" if !self.jumps.trim().is_empty() => a.extend(["-J".into(), self.jumps.trim().replace(' ', "")]),
            "proxy" if !self.proxy.trim().is_empty() => {
                let p = self.proxy.trim();
                let cmd = if let Some(hp) = p.strip_prefix("socks5://").or_else(|| p.strip_prefix("socks://")) {
                    proxy_command("5", hp)
                } else if let Some(hp) = p.strip_prefix("socks4://") {
                    proxy_command("4", hp)
                } else if let Some(hp) = p.strip_prefix("http://") {
                    proxy_command("connect", hp.trim_end_matches('/'))
                } else {
                    p.to_string()
                };
                a.extend(["-o".into(), format!("ProxyCommand={cmd}")]);
            }
            _ => {}
        }
        a
    }

    /// Ejecuta una orden allí y devuelve su salida. La lanza `sh` (la shell
    /// del usuario puede ser fish, que no entiende esto) y con los mensajes en
    /// inglés, que son los que se reconocen.
    fn run(&self, cmd: &str, input: Option<&[u8]>) -> Result<Vec<u8>, Fail> {
        let mut c = crate::sys::command("ssh");
        c.args(self.ssh_args(true)).arg(&self.host).arg("--").arg(in_sh(cmd));
        finish(c, input)
    }

    fn list(&self, dir: &str) -> Result<(String, Listing), Fail> {
        // `cd` primero para resolver «~» y las rutas relativas; luego cada entrada
        // con su tipo y tamaño (sin depender de GNU find).
        // «~» sin comillas: entre comillas no es la carpeta personal.
        let d = match dir.strip_prefix("~/") {
            Some(rest) => format!("~/{}", quote(rest)),
            None if dir.is_empty() || dir == "~" => "~".to_string(),
            None => quote(dir),
        };
        let script = format!(
            "cd {d} && pwd && for f in .[!.]* *; do [ -e \"$f\" ] || continue; if [ -d \"$f\" ]; then printf 'd\\t0\\t%s\\n' \"$f\"; else printf 'f\\t%s\\t%s\\n' \"$([ -f \"$f\" ] && wc -c < \"$f\" 2>/dev/null || echo 0)\" \"$f\"; fi; done"
        );
        let out = self.run(&script, None)?;
        let text = String::from_utf8_lossy(&out);
        let mut lines = text.lines();
        let pwd = lines.next().unwrap_or("/").to_string();
        let mut v: Listing = lines
            .filter_map(|l| {
                let mut it = l.splitn(3, '\t');
                let kind = it.next()?;
                let size = it.next()?.trim().parse().unwrap_or(0);
                let name = it.next()?.to_string();
                Some((name, kind == "d", size))
            })
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        Ok((pwd, v))
    }
}

fn in_sh(cmd: &str) -> String {
    format!("sh -c {}", quote(&format!("LC_ALL=C; export LC_ALL; {cmd}")))
}

/// Lanza ssh, le da `input` y espera a ver cómo acaba.
fn finish(mut c: std::process::Command, input: Option<&[u8]>) -> Result<Vec<u8>, Fail> {
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(Fail::Launch)?;
    if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
        // Si no lo coge entero es que ha acabado antes: el porqué lo dice él.
        match stdin.write_all(data) {
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                drop(stdin);
                // Que no quede el ssh colgado (ni sin recoger).
                let _ = child.kill();
                let _ = child.wait();
                return Err(Fail::Link(String::new()));
            }
            _ => {}
        }
    }
    let out = child.wait_with_output().map_err(|_| Fail::Link(String::new()))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    // 255: el que ha fallado es ssh, no la orden.
    match out.status.code() {
        Some(255) => Err(Fail::Link(err)),
        code => Err(Fail::There(code, String::from_utf8_lossy(&out.stdout).into_owned(), err)),
    }
}

/// Los `Host` de ~/.ssh/config (sin comodines).
pub fn ssh_config_hosts() -> Vec<String> {
    let Some(home) = crate::sys::home() else { return vec![] };
    let Ok(text) = std::fs::read_to_string(home.join(".ssh").join("config")) else { return vec![] };
    let mut out = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        let Some(rest) = l.strip_prefix("Host ").or_else(|| l.strip_prefix("host ")) else { continue };
        for h in rest.split_whitespace() {
            if !h.contains(['*', '?', '!']) && !out.contains(&h.to_string()) {
                out.push(h.to_string());
            }
        }
    }
    out
}

/// Dónde se guarda la copia local de un fichero remoto.
fn cache_path(conn: &RemoteConn, path: &str) -> PathBuf {
    let base = crate::sys::cache_base().unwrap_or_else(std::env::temp_dir);
    let host: String = conn.host.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    // Solo los componentes normales: un nombre con «..» que mande el servidor
    // no puede sacar la copia de su carpeta.
    let mut local = base.join("cid/remote").join(host);
    for part in std::path::Path::new(path).components() {
        if let std::path::Component::Normal(p) = part {
            local.push(p);
        }
    }
    local
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(dir: &str) -> String {
    let t = dir.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => t[..i].to_string(),
        None => "/".into(),
    }
}

impl App {
    /// Elegir una conexión (las de Ajustes y los Host de ~/.ssh/config).
    pub fn remote_menu(&mut self) {
        let mut items: Vec<(String, Action)> = Vec::new();
        for (i, c) in self.settings.remotes.iter().enumerate() {
            let how = match c.mode.as_str() {
                "proxy" => tr("por proxy").into_owned(),
                "jump" => format!("{} {}", tr("saltando por"), c.jumps),
                _ => tr("directa").into_owned(),
            };
            items.push((format!("{}\t{} · {how}", c.label(), c.host), Action::RemoteConnect(i)));
        }
        for h in ssh_config_hosts() {
            if !self.settings.remotes.iter().any(|c| c.host == h) {
                items.push((format!("{h}\t~/.ssh/config"), Action::RemoteConnectHost(h)));
            }
        }
        items.push((tr("Conexiones… (Ajustes)").into_owned(), Action::RemoteSettings));
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr("Sesiones remotas"), items));
    }

    /// Conecta: una terminal con ssh en la carpeta remota (y la conexión maestra).
    pub fn remote_connect(&mut self, conn: RemoteConn, ctx: &egui::Context) {
        let dir = if conn.path.trim().is_empty() { "~".to_string() } else { conn.path.trim().to_string() };
        self.remote_terminal(&conn, &dir, ctx);
        self.remote_browse(conn, dir);
    }

    /// Una terminal ssh que entra en `dir` allí.
    pub fn remote_terminal(&mut self, conn: &RemoteConn, dir: &str, ctx: &egui::Context) {
        let mut args = conn.ssh_args(false);
        args.push("-t".into());
        args.push(conn.host.clone());
        let d = if dir == "~" || dir.is_empty() { "~".to_string() } else if let Some(r) = dir.strip_prefix("~/") { format!("~/{}", quote(r)) } else { quote(dir) };
        args.push(format!("cd {d} 2>/dev/null; exec \"${{SHELL:-/bin/sh}}\" -l"));
        match crate::terminal::TermPane::with_command(ctx, &self.root, Some(("ssh".into(), args))) {
            Ok(t) => {
                self.terms.push(t);
                self.term_cur = self.terms.len() - 1;
                self.show_output = false;
                self.term_open = true;
                self.focus = crate::app::Focus::Terminal;
            }
            Err(e) => self.say(format!("ssh: {e}"), true),
        }
    }

    pub fn remote_browse(&mut self, conn: RemoteConn, dir: String) {
        let to = conn.clone();
        self.remote.asked.push(Job::keyed("ssh: carpeta", conn, &self.ctx, move |stop| {
            let mut tries = 0;
            loop {
                let why = match to.list(&dir) {
                    Ok((pwd, v)) => return Got::List(pwd, Ok(v)),
                    // Conecta, pero esa carpeta no se puede ver: no se arregla esperando.
                    Err(f @ (Fail::Launch(_) | Fail::There(..))) => return Got::List(dir, Err(SyncError::read(SyncOp::List, f.why()))),
                    Err(f) => f.why(),
                };
                tries += 1;
                if tries > 20 || matches!(why, SyncWhy::Host) || stop.asked() {
                    return Got::List(dir, Err(SyncError::read(SyncOp::List, why)));
                }
                // Si la terminal aún está pidiendo la contraseña, esperar un poco a la conexión maestra.
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }));
        self.say("Conectando…", false);
    }

    pub fn remote_open(&mut self, conn: RemoteConn, path: String) {
        let from = conn.clone();
        self.remote.asked.push(Job::keyed("ssh: abrir", conn, &self.ctx, move |_| {
            let q = quote(&path);
            let r = from.run(&format!("cksum {q} && cat {q}"), None).map(split_sum).map_err(|f| SyncError::read(SyncOp::Fetch, f.why()));
            Got::Opened(path, r)
        }));
    }

    /// Tras guardar la copia local de un fichero remoto: subirla.
    pub fn remote_upload(&mut self, i: usize) {
        let Some(d) = self.docs.get_mut(i) else { return };
        let (Some(rf), Some(local)) = (d.remote.as_mut(), d.path.as_ref()) else { return };
        rf.unsynced = true;
        // Solo la última versión puede confirmar el guardado.
        d.upload = None;
        self.session_saved.clear();
        let ask = !self.quiet_save;
        let bytes = match std::fs::read(local) {
            Ok(bytes) => bytes,
            Err(e) => {
                let id = d.id;
                self.failed(id, Fault::Sync(SyncError::read(SyncOp::Local, SyncWhy::Io(e))), ask);
                return;
            }
        };
        let rf = rf.clone();
        let key = sum_key(&rf.conn, &rf.path);
        self.remote.uploaded.insert(key.clone(), std::time::Instant::now());
        let (job, reply) = Job::open("ssh: subir", (), Some(self.ctx.clone()));
        d.upload = Some(Upload { job, close_after: false, ask });
        enqueue((rf.conn.host.clone(), rf.conn.port, rf.path.clone()), Box::new(move || {
            reply.send(rf.conn.run(&upload_script(&rf.path, bytes.len()), Some(&bytes)).map(|o| first_word(&o)).map_err(upload_error));
        }));
        self.say(format!("Subiendo a {key}…"), false);
    }

    fn finish_uploads(&mut self) {
        for i in (0..self.docs.len()).rev() {
            let d = &mut self.docs[i];
            let Some(upload) = &d.upload else { continue };
            let (close, ask) = (upload.close_after, upload.ask);
            let result = match upload.job.poll() {
                Some(Ok(result)) => result,
                Some(Err(c)) => Err(SyncError::sending(SyncWhy::Crashed(c))),
                None => continue,
            };
            d.upload = None;
            let Some(rf) = d.remote.as_mut() else { continue };
            let key = sum_key(&rf.conn, &rf.path);
            rf.unsynced = result.is_err();
            self.session_saved.clear();
            match result {
                Ok(sum) => {
                    d.fault = None;
                    diag::note(Area::Sync, Level::Info, "Subido", &[]);
                    self.remote.sums.insert(key.clone(), sum);
                    self.say(format!("{} {key}", tr("Subido a")), false);
                    if close && !self.docs[i].dirty() {
                        self.close_doc_pub(i);
                    }
                }
                Err(e) => {
                    let id = d.id;
                    self.failed(id, Fault::Sync(e), ask);
                }
            }
        }
    }

    fn has_unsynced(&self, conn: &RemoteConn, path: &str) -> bool {
        self.docs.iter().filter_map(|d| d.remote.as_ref()).any(|r| {
            r.unsynced && r.conn.host == conn.host && r.conn.port == conn.port && r.path == path
        })
    }

    /// Cada poco, si algún fichero remoto abierto ha cambiado allí.
    fn remote_poll(&mut self) {
        if self.remote.looking.is_some() || !self.remote.asked.is_empty() || self.remote.last_poll.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(15)) {
            return;
        }
        let files: Vec<(RemoteConn, String, Option<String>)> = self
            .docs
            .iter()
            .filter_map(|d| d.remote.as_ref().filter(|r| !r.unsynced))
            .map(|rf| (rf.conn.clone(), rf.path.clone(), self.remote.sums.get(&sum_key(&rf.conn, &rf.path)).cloned()))
            .collect();
        self.remote.last_poll = Some(std::time::Instant::now());
        if files.is_empty() {
            return;
        }
        self.remote.looking = Some(Job::start("ssh: comprobar", &self.ctx, move |stop| {
            let mut seen = Vec::new();
            for (conn, path, known) in files {
                if stop.asked() {
                    break;
                }
                let q = quote(&path);
                if let Some(known) = known {
                    let Ok(out) = conn.run(&format!("cksum {q}"), None) else { continue };
                    let now = first_word(&out);
                    if now.is_empty() || now == known {
                        continue;
                    }
                }
                if let Ok(out) = conn.run(&format!("cksum {q} && cat {q}"), None) {
                    let (sum, bytes) = split_sum(out);
                    // Uno de la sesión: si lo de allí es lo mismo que la copia de aquí, nada.
                    let same = std::fs::read(cache_path(&conn, &path)).is_ok_and(|b| b == bytes);
                    seen.push(Seen { conn, path, sum, changed: (!same).then_some(bytes) });
                }
            }
            seen
        }));
    }

    pub fn remote_tick(&mut self) {
        self.finish_uploads();
        self.remote_poll();
        if let Some((_, Ok(seen))) = job::take(&mut self.remote.looking) {
            for s in seen {
                self.remote_seen(s);
            }
        }
        for (conn, got) in job::drain(&mut self.remote.asked) {
            let got = match got {
                Ok(g) => g,
                Err(c) => {
                    self.say(format!("{}: {c}", conn.label()), true);
                    continue;
                }
            };
            match got {
                Got::List(dir, Ok(entries)) => {
                    self.say("", false);
                    let mut items: Vec<(String, Action)> = Vec::new();
                    if dir != "/" {
                        items.push(("..\t".to_string() + &tr("subir"), Action::RemoteBrowse(conn.clone(), parent(&dir))));
                    }
                    for (name, is_dir, size) in entries {
                        let full = join(&dir, &name);
                        if is_dir {
                            items.push((format!("{name}/\t"), Action::RemoteBrowse(conn.clone(), full)));
                        } else {
                            let sz = if size >= 1 << 20 { format!("{:.1} MB", size as f64 / 1048576.0) } else if size >= 1024 { format!("{:.0} KB", size as f64 / 1024.0) } else { format!("{size} B") };
                            items.push((format!("{name}\t{sz}"), Action::RemoteOpen(conn.clone(), full)));
                        }
                    }
                    items.push((format!("{}\t{dir}", tr("Terminal aquí")), Action::RemoteTerminal(conn.clone(), dir.clone())));
                    let title = format!("{}:{dir}", conn.label());
                    self.dialog = Some(crate::dialogs::Dialog::picker_raw(&title, items));
                }
                Got::List(_, Err(e)) => {
                    e.log();
                    self.say(format!("{}: {e}", conn.label()), true);
                }
                Got::Opened(path, Ok((sum, bytes))) => {
                    if self.has_unsynced(&conn, &path) {
                        self.say("Quedan cambios sin subir", true);
                        continue;
                    }
                    self.remote.sums.insert(sum_key(&conn, &path), sum);
                    let local = cache_path(&conn, &path);
                    if let Some(p) = local.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    if let Err(e) = std::fs::write(&local, &bytes) {
                        self.say(format!("{}: {e}", local.display()), true);
                        continue;
                    }
                    self.open_path(&local);
                    if let Some(d) = self.docs.iter_mut().find(|d| d.path.as_deref() == Some(local.as_path())) {
                        d.remote = Some(RemoteFile { conn: conn.clone(), path: path.clone(), unsynced: false });
                        d.name = format!("{} ({})", d.name, conn.label());
                    }
                    self.say(format!("{} {}:{path}", tr("Abierto"), conn.label()), false);
                }
                Got::Opened(path, Err(e)) => {
                    e.log();
                    self.say(format!("{}:{path}: {e}", conn.label()), true);
                }
            }
        }
    }

    /// Lo que se ha visto de un fichero abierto al comprobarlo allí.
    fn remote_seen(&mut self, s: Seen) {
        let key = sum_key(&s.conn, &s.path);
        let Some(bytes) = s.changed else {
            self.remote.sums.insert(key, s.sum);
            return;
        };
        // Si se ha subido después de empezar a mirar, lo leído es viejo o está
        // a medias: no se toca la copia de aquí.
        if self.has_unsynced(&s.conn, &s.path) || self.remote.uploaded.get(&key).is_some_and(|up| self.remote.last_poll.is_none_or(|p| *up >= p)) {
            return;
        }
        // Se escribe en la copia de aquí; el vigilante de los ficheros la
        // vuelve a leer o, si hay cambios sin guardar, pregunta qué hacer.
        if crate::fsutil::write_atomic(&cache_path(&s.conn, &s.path), &bytes).is_ok() {
            self.say(format!("{key}: {}", tr("ha cambiado en el servidor")), false);
            self.remote.sums.insert(key, s.sum);
        }
    }

    /// La carpeta remota para una terminal nueva con un fichero remoto activo.
    pub fn remote_term_dir(&self) -> Option<(RemoteConn, String)> {
        let d = self.doc()?;
        let rf = d.remote.as_ref()?;
        let dir = if self.settings.terminal_in_file_dir || rf.conn.path.trim().is_empty() { parent(&rf.path) } else { rf.conn.path.trim().to_string() };
        Some((rf.conn.clone(), dir))
    }

    /// Ajustes → Sesiones remotas.
    pub fn remote_settings(&mut self, ui: &mut Ui, y: &mut f32, rect: Rect, x_label: f32, x_ctl: f32, bh: f32, row_h: f32, lk: &Look, id: Id, changed: &mut bool) {
        let t = lk.t.clone();
        let s = lk.size;
        // La lista de conexiones, como botones.
        let mut x = x_label;
        let n = self.settings.remotes.len();
        self.remote.sel = self.remote.sel.min(n.saturating_sub(1));
        for i in 0..n {
            let name = self.settings.remotes[i].label();
            let name = if name.is_empty() { tr("(sin nombre)").into_owned() } else { name };
            let w = text_w(ui.painter(), &name, ui_bold(s)) + 30.0;
            if x + w > rect.right() - 160.0 {
                break;
            }
            if button(ui, Rect::from_min_size(pos2(x, *y), vec2(w, bh)), id.with(("rc", i)), &name, lk, true, i == self.remote.sel).clicked() {
                self.remote.sel = i;
            }
            x += w + 8.0;
        }
        let w = text_w(ui.painter(), &tr("+ Nueva"), ui_bold(s)) + 30.0;
        if button(ui, Rect::from_min_size(pos2(x, *y), vec2(w, bh)), id.with("rc-new"), "+ Nueva", lk, true, false).clicked() {
            self.settings.remotes.push(RemoteConn { mode: "direct".into(), port: 22, ..Default::default() });
            self.remote.sel = self.settings.remotes.len() - 1;
            *changed = true;
        }
        *y += row_h + 6.0;
        if self.settings.remotes.is_empty() {
            ui.painter().text(pos2(x_label, *y + bh * 0.5), Align2::LEFT_CENTER, tr("Añade una conexión con «+ Nueva». También salen los Host de ~/.ssh/config."), ui_font(s * 0.95), t.muted);
            return;
        }
        let sel = self.remote.sel;
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
        };
        let fw = (rect.right() - 40.0 - x_ctl).min(420.0);
        let c = &mut self.settings.remotes[sel];
        let text_row = |ui: &mut Ui, y: &mut f32, key: &str, lab: &str, v: &mut String, hint: &str| -> bool {
            label(ui, *y, lab);
            let c = field(ui, Rect::from_min_size(pos2(x_ctl, *y), vec2(fw, bh)), id.with(("rf", key, sel)), v, hint, lk, false).changed();
            *y += (s * 2.6).round();
            c
        };
        *changed |= text_row(ui, y, "name", "Nombre", &mut c.name, "trabajo");
        *changed |= text_row(ui, y, "host", "Máquina", &mut c.host, "usuario@192.168.1.20");
        let mut port = if c.port == 0 { String::new() } else { c.port.to_string() };
        *changed |= text_row(ui, y, "port", "Puerto", &mut port, "22");
        c.port = port.trim().parse().unwrap_or(0);
        *changed |= text_row(ui, y, "key", "Clave privada", &mut c.key, "~/.ssh/id_ed25519 (opcional)");
        *changed |= text_row(ui, y, "path", "Carpeta remota", &mut c.path, "~/proyecto");
        label(ui, *y, "Cómo se llega");
        let mut x = x_ctl;
        for (mode, name) in [("direct", "Directa (red local)"), ("proxy", "Por un proxy"), ("jump", "Saltando por otras")] {
            let w = text_w(ui.painter(), &tr(name), ui_bold(s)) + 28.0;
            let on = c.mode == mode || (mode == "direct" && c.mode.is_empty());
            if button(ui, Rect::from_min_size(pos2(x, *y), vec2(w, bh)), id.with(("mode", mode, sel)), name, lk, true, on).clicked() && !on {
                c.mode = mode.to_string();
                *changed = true;
            }
            x += w + 8.0;
        }
        *y += (s * 2.6).round();
        match c.mode.as_str() {
            "proxy" => *changed |= text_row(ui, y, "proxy", "Proxy", &mut c.proxy, "socks5://10.0.0.1:1080 · http://proxy:3128 · o una ProxyCommand"),
            "jump" => *changed |= text_row(ui, y, "jumps", "Saltos", &mut c.jumps, "usuario@bastion1,bastion2"),
            _ => {}
        }
        // Conectar y borrar.
        *y += 6.0;
        let conn = c.clone();
        let r = Rect::from_min_size(pos2(x_ctl, *y), vec2(120.0, bh));
        if outline_button(ui, r, id.with(("rc-go", sel)), "Conectar", lk, !conn.host.trim().is_empty()).clicked() && !conn.host.trim().is_empty() {
            self.actions.push(Action::RemoteConnectWith(conn));
            self.actions.push(Action::CloseDialog);
        }
        let r2 = Rect::from_min_size(pos2(x_ctl + 130.0, *y), vec2(110.0, bh));
        if outline_button(ui, r2, id.with(("rc-del", sel)), "Borrar", lk, false).clicked() {
            self.settings.remotes.remove(sel);
            self.remote.sel = sel.saturating_sub(1);
            *changed = true;
        }
        let _ = row_h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn only_a_confirmed_upload_can_close_a_clean_tab() {
        let root = std::env::temp_dir().join(format!("cid-upload-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut app = App::new_window(&egui::Context::default(), root.clone(), 1);
        let mut d = crate::doc::Doc::untitled(1, 1, &app.syn);
        d.remote = Some(RemoteFile { conn: Default::default(), path: "/a".into(), unsynced: true });
        app.docs = vec![d];
        let finish = |app: &mut App, result: Option<Result<String, SyncError>>| {
            let (job, reply) = Job::open("ssh: subir", (), None);
            if let Some(r) = result {
                reply.send(r);
            }
            app.docs[0].upload = Some(Upload { job, close_after: true, ask: true });
            app.finish_uploads();
        };
        finish(&mut app, Some(Err(SyncError::sending(SyncWhy::Silent))));
        assert!(app.docs[0].needs_explicit_save() && app.docs[0].fault.is_some() && app.dialog.is_some());
        // El hilo que la hacía se ha caído: tampoco se da por subida.
        app.dialog = None;
        finish(&mut app, None);
        assert!(app.docs[0].needs_explicit_save() && app.note.contains("No se pudo subir"), "{}", app.note);
        app.docs[0].insert_text("edición posterior");
        finish(&mut app, Some(Ok("1".into())));
        assert!(app.docs[0].dirty() && !app.docs[0].needs_explicit_save() && app.docs[0].fault.is_none());
        app.docs[0].buf.mark_saved();
        finish(&mut app, Some(Ok("2".into())));
        assert!(app.docs.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn uploads_are_ordered_per_destination() {
        let key = ("test".to_string(), 22, "/a".to_string());
        let (release, wait) = channel();
        let (tx, rx) = channel();
        let first = tx.clone();
        enqueue(key.clone(), Box::new(move || {
            wait.recv().unwrap();
            first.send(1).unwrap();
        }));
        enqueue(key, Box::new(move || tx.send(2).unwrap()));
        let (other, done) = channel();
        enqueue(("test".into(), 22, "/b".into()), Box::new(move || other.send(()).unwrap()));
        done.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(rx.try_recv().is_err());
        release.send(()).unwrap();
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), 1);
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), 2);
    }

    /// El guion de subida, lanzado aquí: con qué sale según dónde se para y
    /// qué deja en cada caso.
    #[cfg(unix)]
    #[test]
    fn la_subida_dice_hasta_donde_ha_llegado() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cid-subir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        let send = |path: &std::path::Path, data: &[u8], n: usize, tmp: &std::path::Path| {
            let mut c = std::process::Command::new("sh");
            c.arg("-c").arg(in_sh(&upload_script(&path.to_string_lossy(), n))).env("TMPDIR", tmp);
            super::finish(c, Some(data)).map(|o| first_word(&o)).map_err(upload_error)
        };
        let tmp = dir.join("tmp");
        let left = || std::fs::read_dir(&tmp).unwrap().count();
        let file = dir.join("it's.conf");
        std::fs::write(&file, "antes\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        // Bien: llega, conserva los permisos y no deja nada por medio.
        let sum = send(&file, "ahora ñ\n".as_bytes(), 9, &tmp).unwrap();
        assert!(!sum.is_empty() && std::fs::read_to_string(&file).unwrap() == "ahora ñ\n" && left() == 0);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        // Uno nuevo.
        assert!(send(&dir.join("nuevo"), b"x", 1, &tmp).is_ok());
        // No llega entero: lo de allí, como estaba.
        let e = send(&file, b"me", 9, &tmp).unwrap_err();
        assert!((e.op, &e.left) == (SyncOp::Arrive, &Left::Same) && matches!(e.why, SyncWhy::Cut), "{e:?}");
        assert!(std::fs::read_to_string(&file).unwrap() == "ahora ñ\n" && left() == 0);
        // Donde no se puede escribir.
        let e = send(&dir.join("no/está"), b"x", 1, &tmp).unwrap_err();
        assert!((e.op, &e.left) == (SyncOp::Place, &Left::Same) && matches!(e.why, SyncWhy::Missing) && left() == 0, "{e:?}");
        // Sin sitio para el temporal.
        let e = send(&file, b"x", 1, &dir.join("no")).unwrap_err();
        assert!((e.op, &e.left) == (SyncOp::Stage, &Left::Same), "{e:?}");
        // Se llena a medias (`/dev/full` siempre dice que no cabe): lo mandado
        // se queda entero en el temporal, y se dice dónde.
        if std::path::Path::new("/dev/full").exists() {
            let e = send(std::path::Path::new("/dev/full"), b"entero", 6, &tmp).unwrap_err();
            let Left::Partial(t) = &e.left else { panic!("{e:?}") };
            assert!(e.op == SyncOp::Place && matches!(e.why, SyncWhy::Full), "{e:?}");
            assert_eq!(std::fs::read_to_string(t).unwrap(), "entero");
            assert!(e.to_string().contains(t.as_str()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Un turno que se cae no deja la cola parada.
    #[test]
    fn la_cola_sigue_si_uno_se_cae() {
        let key = ("test-cae".to_string(), 22, "/a".to_string());
        let (tx, rx) = channel();
        enqueue(key.clone(), Box::new(|| std::panic::resume_unwind(Box::new("a propósito"))));
        enqueue(key, Box::new(move || tx.send(()).unwrap()));
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn ssh_options() {
        let mut c = RemoteConn { host: "ana@srv".into(), port: 2222, mode: "jump".into(), jumps: "a@b, c".into(), ..Default::default() };
        let a = c.ssh_args(true).join(" ");
        assert!(a.contains("-p 2222") && a.contains("-J a@b,c") && a.contains("BatchMode=yes"));
        c.mode = "proxy".into();
        c.proxy = "socks5://10.0.0.1:1080".into();
        // En Windows sin `nc` se usa el `connect` de Git.
        if !cfg!(windows) {
            assert!(c.ssh_args(false).join(" ").contains("ProxyCommand=nc -X 5 -x 10.0.0.1:1080 %h %p"));
            c.proxy = "http://proxy:3128/".into();
            assert!(c.ssh_args(false).join(" ").contains("nc -X connect -x proxy:3128 %h %p"));
        }
        assert_eq!(parent("/home/ana/x"), "/home/ana");
        assert_eq!(parent("/home"), "/");
        assert_eq!(quote("it's"), "'it'\\''s'");
    }
}
