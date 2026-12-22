//! Sesiones remotas: editar ficheros de otra máquina con el `ssh` del sistema.
//! Se conecta directo (red local), por un proxy (SOCKS5 o HTTP, o una orden
//! propia) o saltando por otras máquinas (`ProxyJump`). La primera conexión
//! se abre en una terminal (para la contraseña o el 2FA) y deja una conexión
//! maestra (`ControlMaster`) que reutilizan listar, abrir y guardar; esa
//! terminal, y las que se abran con un fichero remoto activo, entran en la
//! carpeta remota.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::widgets::{button, field, outline_button, text_w, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Ui};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver};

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

pub struct Upload {
    result: Receiver<Result<String, String>>,
    pub close_after: bool,
}

// Una cola por destino, compartida por todas las ventanas. El cerrojo solo
// protege la cola, nunca se mantiene mientras se espera a SSH.
type Job = Box<dyn FnOnce() + Send>;
type Destination = (String, u16, String);
fn enqueue(key: Destination, job: Job) {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{LazyLock, Mutex};
    static QUEUES: LazyLock<Mutex<HashMap<Destination, VecDeque<Job>>>> = LazyLock::new(Default::default);
    let mut queues = QUEUES.lock().unwrap();
    if let Some(queue) = queues.get_mut(&key) {
        queue.push_back(job);
        return;
    }
    queues.insert(key.clone(), VecDeque::new());
    drop(queues);
    std::thread::spawn(move || {
        let mut current = job;
        loop {
            current();
            let mut queues = QUEUES.lock().unwrap();
            match queues.get_mut(&key).and_then(VecDeque::pop_front) {
                Some(next) => current = next,
                None => {
                    queues.remove(&key);
                    break;
                }
            }
        }
    });
}

enum RMsg {
    List(RemoteConn, String, Result<Vec<(String, bool, u64)>, String>),
    /// La suma (`cksum`) y el contenido.
    Opened(RemoteConn, String, Result<(String, Vec<u8>), String>),
    /// Ha cambiado allí: la suma nueva y el contenido.
    Changed(RemoteConn, String, String, Vec<u8>),
    /// La suma de uno que no se conocía (traído de la sesión) y no ha cambiado.
    Known(RemoteConn, String, String),
    PollDone,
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
    rx: Vec<Receiver<RMsg>>,
    /// La conexión que se está editando en Ajustes.
    pub sel: usize,
    pub busy: bool,
    /// La suma de cada fichero remoto abierto, tal como se conoce aquí.
    sums: std::collections::HashMap<String, String>,
    last_poll: Option<std::time::Instant>,
    polling: bool,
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

    /// Ejecuta una orden allí y devuelve su salida.
    fn run(&self, cmd: &str, input: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let mut c = crate::sys::command("ssh");
        c.args(self.ssh_args(true)).arg(&self.host).arg("--").arg(cmd);
        c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("ssh: {e}"))?;
        if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
            if let Err(e) = stdin.write_all(data) {
                // Que no quede el ssh colgado (ni sin recoger).
                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() { format!("ssh: {}", out.status) } else { err.lines().last().unwrap_or("").to_string() })
        }
    }

    fn list(&self, dir: &str) -> Result<(String, Vec<(String, bool, u64)>), String> {
        // `cd` primero para resolver «~» y las rutas relativas; luego cada entrada
        // con su tipo y tamaño (sin depender de GNU find).
        // «~» sin comillas: entre comillas no es la carpeta personal.
        let d = if dir.is_empty() || dir == "~" { "~".to_string() } else { quote(dir) };
        let d = if dir.starts_with("~/") { format!("~/{}", quote(&dir[2..])) } else { d };
        let script = format!(
            "cd {d} && pwd && for f in .[!.]* *; do [ -e \"$f\" ] || continue; if [ -d \"$f\" ]; then printf 'd\\t0\\t%s\\n' \"$f\"; else printf 'f\\t%s\\t%s\\n' \"$([ -f \"$f\" ] && wc -c < \"$f\" 2>/dev/null || echo 0)\" \"$f\"; fi; done"
        );
        let out = self.run(&script, None)?;
        let text = String::from_utf8_lossy(&out);
        let mut lines = text.lines();
        let pwd = lines.next().unwrap_or("/").to_string();
        let mut v: Vec<(String, bool, u64)> = lines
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
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            // Si la terminal aún está pidiendo la contraseña, esperar un poco a la conexión maestra.
            let mut res = conn.list(&dir);
            for _ in 0..20 {
                if res.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(3));
                res = conn.list(&dir);
            }
            let msg = match res {
                Ok((pwd, v)) => RMsg::List(conn, pwd, Ok(v)),
                Err(e) => RMsg::List(conn, dir, Err(e)),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
        self.remote.rx.push(rx);
        self.remote.busy = true;
        self.say("Conectando…", false);
    }

    pub fn remote_open(&mut self, conn: RemoteConn, path: String) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let q = quote(&path);
            let r = conn.run(&format!("cksum {q} && cat {q}"), None).map(split_sum);
            let _ = tx.send(RMsg::Opened(conn, path, r));
            ctx.request_repaint();
        });
        self.remote.rx.push(rx);
        self.remote.busy = true;
    }

    /// Tras guardar la copia local de un fichero remoto: subirla.
    pub fn remote_upload(&mut self, i: usize) {
        let Some(d) = self.docs.get_mut(i) else { return };
        let (Some(rf), Some(local)) = (d.remote.as_mut(), d.path.as_ref()) else { return };
        rf.unsynced = true;
        // Solo la última versión puede confirmar el guardado.
        d.upload = None;
        self.session_saved.clear();
        let bytes = match std::fs::read(local) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.say(format!("{}: {e}", tr("No se pudo subir")), true);
                return;
            }
        };
        let rf = rf.clone();
        let key = sum_key(&rf.conn, &rf.path);
        self.remote.uploaded.insert(key.clone(), std::time::Instant::now());
        let (tx, rx) = channel();
        d.upload = Some(Upload { result: rx, close_after: false });
        let ctx = self.ctx.clone();
        enqueue((rf.conn.host.clone(), rf.conn.port, rf.path.clone()), Box::new(move || {
            let q = quote(&rf.path);
            // Primero a un temporal allí, comprobado que ha llegado entero, y
            // luego copiado encima (así se queda con sus permisos y su dueño).
            // Con `cat > fichero` directamente, si se cortaba la conexión a
            // medias el fichero de allí se quedaba vacío o a medias.
            let n = bytes.len();
            let cmd = format!(
                "t=$(mktemp) || exit 1; if cat > \"$t\" && [ \"$(wc -c < \"$t\" | tr -d ' ')\" = {n} ] && cat \"$t\" > {q}; then rm -f \"$t\"; cksum {q}; else rm -f \"$t\"; echo 'no ha llegado entero' >&2; exit 1; fi"
            );
            let r = rf.conn.run(&cmd, Some(&bytes)).map(|o| String::from_utf8_lossy(&o).split_whitespace().next().unwrap_or("").to_string());
            let _ = tx.send(r);
            ctx.request_repaint();
        }));
        self.say(format!("Subiendo a {key}…"), false);
    }

    fn finish_uploads(&mut self) {
        for i in (0..self.docs.len()).rev() {
            let d = &mut self.docs[i];
            let Some(upload) = &d.upload else { continue };
            let close = upload.close_after;
            let result = match upload.result.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                Err(_) => Err("Se interrumpió la subida".into()),
            };
            d.upload = None;
            let Some(rf) = d.remote.as_mut() else { continue };
            let key = sum_key(&rf.conn, &rf.path);
            rf.unsynced = result.is_err();
            self.session_saved.clear();
            match result {
                Ok(sum) => {
                    self.remote.sums.insert(key.clone(), sum);
                    self.say(format!("{} {key}", tr("Subido a")), false);
                    if close && !self.docs[i].dirty() {
                        self.close_doc_pub(i);
                    }
                }
                Err(e) => self.say(format!("{} {key}: {e}", tr("No se pudo subir")), true),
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
        if self.remote.polling || !self.remote.rx.is_empty() || self.remote.last_poll.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(15)) {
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
        self.remote.polling = true;
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for (conn, path, known) in files {
                let q = quote(&path);
                if let Some(known) = known {
                    let Ok(out) = conn.run(&format!("cksum {q}"), None) else { continue };
                    let now = String::from_utf8_lossy(&out).split_whitespace().next().unwrap_or("").to_string();
                    if now.is_empty() || now == known {
                        continue;
                    }
                }
                if let Ok(out) = conn.run(&format!("cksum {q} && cat {q}"), None) {
                    let (sum, bytes) = split_sum(out);
                    // Uno de la sesión: si lo de allí es lo mismo que la copia de aquí, nada.
                    let same = std::fs::read(cache_path(&conn, &path)).is_ok_and(|b| b == bytes);
                    let _ = tx.send(if same { RMsg::Known(conn, path, sum) } else { RMsg::Changed(conn, path, sum, bytes) });
                }
            }
            let _ = tx.send(RMsg::PollDone);
            ctx.request_repaint();
        });
        self.remote.rx.push(rx);
    }

    pub fn remote_tick(&mut self) {
        self.finish_uploads();
        self.remote_poll();
        let mut msgs = Vec::new();
        self.remote.rx.retain(|rx| loop {
            match rx.try_recv() {
                Ok(RMsg::PollDone) => {
                    msgs.push(RMsg::PollDone);
                    break false;
                }
                Ok(m @ RMsg::Changed(..)) => msgs.push(m),
                Ok(m) => {
                    msgs.push(m);
                    break false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break true,
                Err(_) => break false,
            }
        });
        for m in msgs {
            self.remote.busy = !self.remote.rx.is_empty();
            match m {
                RMsg::List(conn, dir, Ok(entries)) => {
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
                RMsg::List(conn, _, Err(e)) => self.say(format!("{}: {e}", conn.label()), true),
                RMsg::Opened(conn, path, Ok((sum, bytes))) => {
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
                RMsg::Opened(conn, path, Err(e)) => self.say(format!("{}:{path}: {e}", conn.label()), true),
                RMsg::Changed(conn, path, sum, bytes) => {
                    // Si se ha subido después de empezar a mirar, lo leído es
                    // viejo o está a medias: no se toca la copia de aquí.
                    let key = sum_key(&conn, &path);
                    if self.has_unsynced(&conn, &path) || self.remote.uploaded.get(&key).is_some_and(|up| self.remote.last_poll.is_none_or(|p| *up >= p)) {
                        continue;
                    }
                    // Se escribe en la copia de aquí; el vigilante de los
                    // ficheros la vuelve a leer o, si hay cambios sin guardar,
                    // pregunta qué hacer.
                    self.remote.sums.insert(key, sum);
                    let local = cache_path(&conn, &path);
                    if crate::fsutil::write_atomic(&local, &bytes).is_ok() {
                        self.say(format!("{}: {}", sum_key(&conn, &path), tr("ha cambiado en el servidor")), false);
                    }
                }
                RMsg::Known(conn, path, sum) => {
                    self.remote.sums.insert(sum_key(&conn, &path), sum);
                }
                RMsg::PollDone => self.remote.polling = false,
            }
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
    #[allow(clippy::too_many_arguments)]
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

    #[test]
    fn only_a_confirmed_upload_can_close_a_clean_tab() {
        let root = std::env::temp_dir().join(format!("cid-upload-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut app = App::new_window(&egui::Context::default(), root.clone(), 1);
        let mut d = crate::doc::Doc::untitled(1, 1, &app.syn);
        d.remote = Some(RemoteFile { conn: Default::default(), path: "/a".into(), unsynced: true });
        app.docs = vec![d];
        let finish = |app: &mut App, result| {
            let (tx, rx) = channel();
            tx.send(result).unwrap();
            app.docs[0].upload = Some(Upload { result: rx, close_after: true });
            app.finish_uploads();
        };
        finish(&mut app, Err("sin conexión".into()));
        assert!(app.docs[0].needs_explicit_save());
        app.docs[0].insert_text("edición posterior");
        finish(&mut app, Ok("1".into()));
        assert!(app.docs[0].dirty() && !app.docs[0].needs_explicit_save());
        app.docs[0].buf.mark_saved();
        finish(&mut app, Ok("2".into()));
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
