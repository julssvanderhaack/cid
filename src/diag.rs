//! El registro de diagnóstico: qué ha ido haciendo Cid por dentro, para saber
//! qué falló y poder contarlo.
//!
//! Se apunta en memoria, lo último y nada más. No lleva el texto de los
//! ficheros, ni sus nombres, ni las carpetas, ni lo hablado con la IA, ni
//! contraseñas; y no porque se limpie después: un apunte es una frase del
//! propio programa con números o palabras suyas (`Val`), y no hay forma de
//! meterle un texto de fuera.
//!
//! El informe (Cid → Informe de diagnóstico) se abre en una pestaña normal,
//! sin guardar: se lee entero, se borra lo que no se quiera contar y se
//! guarda o se copia. Cid no lo manda a ningún sitio.
//!
//! Si Cid se cierra de golpe, deja en `~/.local/state/cid/caida.json` dónde ha
//! sido y los últimos apuntes; la próxima vez se dice y va en el informe.

use crate::app::App;
use crate::i18n::tr;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Los apuntes que se guardan (los últimos).
const KEEP: usize = 300;
/// Un trabajo que tarda más que esto se apunta aparte.
const LONG: Duration = Duration::from_secs(20);
/// Un fotograma que tarda más que esto se nota: es un tirón.
const JERK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Cid,
    Save,
    Sync,
    Session,
    Job,
    Code,
    Agent,
    Debug,
}

impl Area {
    fn name(self) -> &'static str {
        match self {
            Area::Cid => "Cid",
            Area::Save => "Guardar",
            Area::Sync => "Sincronizar",
            Area::Session => "Sesión",
            Area::Job => "Trabajo",
            Area::Code => "Código",
            Area::Agent => "Agente",
            Area::Debug => "Depurador",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// Lo que puede acompañar a un apunte. Ninguno lleva un texto de fuera: así no
/// se apunta por descuido un nombre, lo que hay en un fichero o una clave.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    N(u64),
    Ms(u64),
    Bytes(u64),
    /// Una palabra del propio programa.
    Is(&'static str),
    Io(std::io::ErrorKind),
    /// Un sitio del código de Cid o de una de sus bibliotecas.
    At(Place),
}

/// Un sitio del código, sin la carpeta donde se compiló.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Place {
    file: String,
    line: u32,
}

impl Place {
    pub fn new(file: &str, line: u32) -> Self {
        let parts: Vec<&str> = file.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        // `…/registry/src/…/lopdf-0.48.0/src/reader.rs` → `lopdf-0.48.0/src/reader.rs`
        let from = parts.iter().rposition(|p| *p == "src").map_or(parts.len().saturating_sub(1), |i| i.saturating_sub(1));
        Place { file: plain(&parts[from..].join("/")), line }
    }
}

impl std::fmt::Display for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Val::N(n) => write!(f, "{n}"),
            Val::Ms(n) => write!(f, "{n} ms"),
            Val::Bytes(n) => write!(f, "{}", size(*n)),
            Val::Is(s) => write!(f, "{}", tr(s)),
            Val::Io(k) => write!(f, "{k:?}"),
            Val::At(p) => write!(f, "{}:{}", p.file, p.line),
        }
    }
}

struct Entry {
    at: Instant,
    area: Area,
    level: Level,
    what: &'static str,
    vals: Vec<(&'static str, Val)>,
    /// Las veces seguidas que ha pasado lo mismo.
    times: u32,
}

impl Entry {
    fn line(&self) -> String {
        let s = self.at.saturating_duration_since(start()).as_secs();
        let mut out = format!("+{:02}:{:02}:{:02} · {} · ", s / 3600, s / 60 % 60, s % 60, tr(self.area.name()));
        out.push_str(match self.level {
            Level::Info => "",
            Level::Warn => "⚠ ",
            Level::Error => "✗ ",
        });
        out.push_str(&tr(self.what));
        if !self.vals.is_empty() {
            let v: Vec<String> = self.vals.iter().map(|(k, v)| format!("{}: {v}", tr(k))).collect();
            out.push_str(&format!(" ({})", v.join(", ")));
        }
        if self.times > 1 {
            out.push_str(&format!(" ×{}", self.times));
        }
        out
    }
}

static LOG: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cuándo empezó esto (la primera vez que se pregunta: al arrancar).
fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Apunta algo que ha pasado.
pub fn note(area: Area, level: Level, what: &'static str, vals: &[(&'static str, Val)]) {
    start();
    push(&mut lock(&LOG), area, level, what, vals);
}

fn push(log: &mut VecDeque<Entry>, area: Area, level: Level, what: &'static str, vals: &[(&'static str, Val)]) {
    // Lo mismo otra vez (aunque haya tardado otra cosa): una línea y las veces.
    let same = |a: &[(&'static str, Val)], b: &[(&'static str, Val)]| {
        let bare = |v: &(&'static str, Val)| !matches!(v.1, Val::Ms(_) | Val::Bytes(_));
        a.iter().filter(|v| bare(v)).eq(b.iter().filter(|v| bare(v)))
    };
    if let Some(e) = log.back_mut().filter(|e| (e.area, e.level, e.what) == (area, level, what) && same(&e.vals, vals)) {
        e.times += 1;
        e.at = Instant::now();
        return;
    }
    if log.len() >= KEEP {
        log.pop_front();
    }
    log.push_back(Entry { at: Instant::now(), area, level, what, vals: vals.to_vec(), times: 1 });
}

// ---- los trabajos en segundo plano ----------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Done,
    /// Ya no hacía falta (se cerró la pestaña, se pidió otro).
    Stopped,
    Crashed,
}

/// Lo que se sabe de una clase de trabajo.
#[derive(Clone, Debug)]
pub struct JobStat {
    pub name: &'static str,
    pub runs: u32,
    pub stopped: u32,
    pub crashed: u32,
    total: Duration,
    max: Duration,
}

static JOBS: Mutex<Vec<JobStat>> = Mutex::new(Vec::new());

/// Un trabajo que ha acabado (lo llama `job.rs`).
pub fn job(name: &'static str, took: Duration, end: End) {
    {
        let mut jobs = lock(&JOBS);
        let k = jobs.iter().position(|j| j.name == name).unwrap_or_else(|| {
            jobs.push(JobStat { name, runs: 0, stopped: 0, crashed: 0, total: Duration::ZERO, max: Duration::ZERO });
            jobs.len() - 1
        });
        let j = &mut jobs[k];
        j.runs += 1;
        j.stopped += u32::from(end == End::Stopped);
        j.crashed += u32::from(end == End::Crashed);
        j.total += took;
        j.max = j.max.max(took);
    }
    if end == End::Crashed {
        note(Area::Job, Level::Error, "Se ha caído un trabajo", &[("cuál", Val::Is(name))]);
    } else if end == End::Done && took > LONG {
        note(Area::Job, Level::Info, "Un trabajo ha tardado mucho", &[("cuál", Val::Is(name)), ("tardó", Val::Ms(took.as_millis() as u64))]);
    }
}

pub fn jobs() -> Vec<JobStat> {
    let mut v = lock(&JOBS).clone();
    v.sort_by_key(|j| std::cmp::Reverse(j.total));
    v
}

// ---- los fotogramas -----------------------------------------------------------

static FRAMES: AtomicU64 = AtomicU64::new(0);
static JERKS: AtomicU64 = AtomicU64::new(0);
static WORST: AtomicU64 = AtomicU64::new(0);

/// Lo que ha tardado un fotograma entero (con los trabajos que recoge).
pub fn frame(took: Duration) {
    // El primero abre los ficheros y las letras: no es un tirón.
    if FRAMES.fetch_add(1, Ordering::Relaxed) == 0 || took < JERK {
        return;
    }
    JERKS.fetch_add(1, Ordering::Relaxed);
    WORST.fetch_max(took.as_millis() as u64, Ordering::Relaxed);
}

// ---- si se cae --------------------------------------------------------------------

/// Que un fallo por dentro quede apuntado: el de un hilo, en el registro; el
/// del programa entero, en un fichero para la próxima vez. Del mensaje no se
/// guarda nada (puede llevar un trozo del texto), solo el sitio del código.
pub fn watch_crashes() {
    start();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| Place::new(l.file(), l.line())).unwrap_or_default();
        // Sin esperar al cerrojo: podría tenerlo justo el hilo que se cae.
        if std::thread::current().name() == Some("main") {
            let last: Vec<String> = LOG.try_lock().map(|l| l.iter().rev().take(60).map(Entry::line).collect()).unwrap_or_default();
            if let Some(f) = crash_file() {
                write_crash(&f, &at, last);
            }
        } else if let Ok(mut log) = LOG.try_lock() {
            push(&mut log, Area::Cid, Level::Error, "Se ha caído un hilo", &[("en", Val::At(at))]);
        }
        before(info);
    }));
}

fn crash_file() -> Option<PathBuf> {
    // Las pruebas no tocan lo del usuario.
    if cfg!(test) {
        return None;
    }
    Some(crate::sys::state_base()?.join("cid").join("caida.json"))
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Crash {
    version: String,
    at: String,
    /// Lo último apuntado, de lo más nuevo a lo más viejo.
    last: Vec<String>,
    /// Ya se le ha dicho al usuario.
    #[serde(default)]
    told: bool,
}

fn write_crash(file: &Path, at: &Place, last: Vec<String>) {
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let c = Crash { version: env!("CARGO_PKG_VERSION").into(), at: format!("{}:{}", at.file, at.line), last, told: false };
    if let Ok(t) = serde_json::to_string_pretty(&c) {
        let _ = std::fs::write(file, t);
    }
}

fn read_crash(file: &Path) -> Option<Crash> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// Si la última vez se cerró de golpe y aún no se ha dicho.
pub fn crashed_before() -> bool {
    crash_file().is_some_and(|f| tell_crash(&f))
}

fn tell_crash(file: &Path) -> bool {
    let Some(mut c) = read_crash(file).filter(|c| !c.told) else { return false };
    c.told = true;
    if let Ok(t) = serde_json::to_string_pretty(&c) {
        let _ = std::fs::write(file, t);
    }
    true
}

// ---- el informe ----------------------------------------------------------------------

/// La tarjeta gráfica, dicha por OpenGL al arrancar.
static GPU: OnceLock<String> = OnceLock::new();

pub fn gpu(name: &str) {
    let _ = GPU.set(plain(name));
}

/// Lo que dice el sistema (su nombre, el de la tarjeta…), sin nada raro y corto.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || " .,-_/()+:".contains(*c)).take(90).collect::<String>().trim().to_string()
}

fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.0} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1048576.0),
    }
}

/// La clase de un fichero por su extensión, solo si es de las conocidas: una
/// rara podría decir algo del fichero.
pub fn ext(path: &Path) -> &'static str {
    const KNOWN: &[&str] = &[
        "rs", "c", "h", "cpp", "cc", "hpp", "hh", "adb", "ads", "ada", "gpr", "py", "sh", "bash", "toml", "json", "yml", "yaml", "md", "txt", "log", "html",
        "css", "js", "ts", "tsx", "jsx", "go", "java", "kt", "cs", "rb", "php", "lua", "sql", "xml", "svg", "tex", "csv", "tsv", "ini", "conf", "cmake", "mk",
        "lock", "diff", "patch", "pdf", "docx", "xlsx", "ods", "png", "jpg", "jpeg", "gif", "webp", "fp",
    ];
    let e = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match KNOWN.iter().find(|k| **k == e) {
        Some(k) => k,
        None if e.is_empty() => "sin extensión",
        None => "otra",
    }
}

fn read_line(path: &str, key: &str) -> Option<String> {
    let t = std::fs::read_to_string(path).ok()?;
    let v = t.lines().find_map(|l| l.strip_prefix(key))?;
    Some(plain(v.trim().trim_matches('"')))
}

/// Cuánto contar de un ajuste cambiado: los que se eligen de una lista se
/// dicen; lo que escribe el usuario (una ruta, un nombre, una orden), solo que
/// lo ha cambiado.
fn setting(key: &str, v: &toml::Value) -> String {
    const LISTS: &[&str] = &[
        "lang",
        "explorer_sort",
        "explorer_info",
        "agent_permission",
        "agent_effort",
        "coverage_level",
        "print_paper",
        "toolbar_style",
        "logo_style",
        "cid_menu_position",
        "window_buttons",
        "window_buttons_position",
        "f11_mode",
        "spell_lang",
    ];
    match v {
        toml::Value::Boolean(b) => tr(if *b { "sí" } else { "no" }).into_owned(),
        toml::Value::Integer(n) => n.to_string(),
        toml::Value::Float(n) => format!("{:.2}", n).trim_end_matches('0').trim_end_matches('.').to_string(),
        toml::Value::String(s) if LISTS.contains(&key) => plain(s),
        toml::Value::String(s) if key == "agent_active" => match s.as_str() {
            "copilot" | "opencode" | "codex" | "antigravity" | "gemini" => s.clone(),
            _ => tr("otro").into_owned(),
        },
        toml::Value::Array(a) => tr(&format!("{} apuntados", a.len())).into_owned(),
        toml::Value::Table(t) => tr(&format!("{} apuntados", t.len())).into_owned(),
        _ => tr("cambiado").into_owned(),
    }
}

/// Los ajustes que no están como vienen de fábrica.
fn settings(now: &crate::settings::Settings) -> Vec<String> {
    let table = |s: &crate::settings::Settings| toml::Value::try_from(s).ok().and_then(|v| v.as_table().cloned()).unwrap_or_default();
    let (now, base) = (table(now), table(&Default::default()));
    now.iter().filter(|(k, v)| base.get(*k) != Some(*v)).map(|(k, v)| format!("- {k}: {}", setting(k, v))).collect()
}

fn yes(b: bool) -> std::borrow::Cow<'static, str> {
    tr(if b { "sí" } else { "no" })
}

impl App {
    /// El sistema y la compilación.
    fn diag_system(&self) -> Vec<String> {
        let mut v = vec![format!("- Cid {} ({})", env!("CARGO_PKG_VERSION"), tr(if cfg!(debug_assertions) { "de pruebas" } else { "publicado" }))];
        let mut with = Vec::new();
        if cfg!(feature = "una-instancia") {
            with.push("una-instancia");
        }
        if cfg!(feature = "wayland") {
            with.push("wayland");
        }
        v.push(format!("- {}: {}", tr("Compilado con"), if with.is_empty() { tr("nada de lo opcional").into_owned() } else { with.join(", ") }));
        let os = read_line("/etc/os-release", "PRETTY_NAME=").unwrap_or_else(|| std::env::consts::OS.to_string());
        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").map(|k| plain(&k)).unwrap_or_default();
        v.push(format!("- {}: {os} {kernel} ({})", tr("Sistema"), std::env::consts::ARCH));
        let env = |k: &str| std::env::var(k).ok().map(|s| plain(&s)).filter(|s| !s.is_empty());
        let desk: Vec<String> = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"].iter().filter_map(|k| env(k)).collect();
        if !desk.is_empty() {
            v.push(format!("- {}: {}", tr("Escritorio"), desk.join(", ")));
        }
        if let Some(g) = GPU.get().filter(|g| !g.is_empty()) {
            v.push(format!("- {}: {g}", tr("Dibuja")));
        }
        let (r, k) = (self.ctx.content_rect(), self.ctx.pixels_per_point());
        v.push(format!("- {}: {:.0} × {:.0}, {} {k:.2}", tr("Ventana"), r.width(), r.height(), tr("escala")));
        let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
        let ram = read_line("/proc/meminfo", "MemTotal:").unwrap_or_default();
        let mine = read_line("/proc/self/status", "VmRSS:").unwrap_or_default();
        v.push(format!("- {}: {threads} · {}: {ram} · {}: {mine}", tr("Hilos del procesador"), tr("Memoria"), tr("Cid ocupa")));
        let (n, j, w) = (FRAMES.load(Ordering::Relaxed), JERKS.load(Ordering::Relaxed), WORST.load(Ordering::Relaxed));
        v.push(format!("- {}: {n} · {}: {j} ({}: {w} ms)", tr("Fotogramas"), tr("tirones de más de 100 ms"), tr("el peor")));
        v
    }

    /// Qué hay abierto, sin decir cómo se llama.
    fn diag_open_things(&self) -> Vec<String> {
        let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
        for d in &self.docs {
            *kinds.entry(d.path.as_deref().map_or("sin guardar nunca", ext)).or_default() += 1;
        }
        let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{} {n}", tr(k))).collect();
        let count = |f: &dyn Fn(&crate::doc::Doc) -> bool| self.docs.iter().filter(|d| f(d)).count();
        let mut v =
            vec![format!("- {}: {}{}", tr("Pestañas"), self.docs.len(), if kinds.is_empty() { String::new() } else { format!(" ({})", kinds.join(", ")) })];
        v.push(format!(
            "- {}: {} · {}: {} · {}: {}",
            tr("Con cambios sin guardar"),
            count(&|d| d.dirty()),
            tr("De otra máquina"),
            count(&|d| d.remote.is_some()),
            tr("Sin subir"),
            count(&|d| d.remote.as_ref().is_some_and(|r| r.unsynced))
        ));
        if let Some(d) = self.docs.iter().max_by_key(|d| d.buf.rope().len_bytes()) {
            v.push(format!("- {}: {}, {} {}", tr("La mayor"), size(d.buf.rope().len_bytes() as u64), d.buf.len_lines(), tr("líneas")));
        }
        v.push(format!("- {}: {} · {}: {}", tr("Ventanas"), self.others.len() + 1, tr("Terminales"), self.terms.len()));
        v.push(format!(
            "- {}: {} · {}: {}",
            tr("Con git"),
            yes(self.git.repo.is_some()),
            tr("Carpeta de confianza"),
            self.trust.map_or_else(|| tr("sin preguntar"), yes)
        ));
        let mut servers: Vec<String> =
            self.lsps.values().map(|l| format!("{} ({})", plain(&l.name), tr(if l.ready() { "listo" } else { "arrancando" }))).collect();
        servers.sort();
        if !servers.is_empty() {
            v.push(format!("- {}: {}", tr("Servidores de lenguaje"), servers.join(", ")));
        }
        let agent = match self.agent.cur.as_str() {
            "" => "Claude",
            "copilot" => "GitHub Copilot",
            "opencode" => "OpenCode",
            "codex" => "Codex",
            "antigravity" => "Antigravity",
            "gemini" => "Gemini CLI",
            _ => "otro",
        };
        v.push(format!(
            "- {}: {} · {}: {} · {}: {}",
            tr("Agente"),
            tr(agent),
            tr("trabajando"),
            yes(self.agent.running),
            tr("Depurando"),
            yes(self.debug.session.is_some())
        ));
        v
    }

    /// El informe entero, tal como se va a ver.
    pub fn diag_report(&self) -> String {
        let mut out = format!("# {}\n\n", tr("Informe de diagnóstico de Cid"));
        out.push_str(&tr("Esto es todo lo que lleva: ni nombres ni texto de tus ficheros, ni carpetas, ni lo hablado con la IA, ni contraseñas. Léelo, borra lo que no quieras contar y guárdalo o cópialo. Cid no lo manda a ningún sitio."));
        out.push('\n');
        let mut part = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                out.push_str(&format!("\n## {}\n\n{}\n", tr(title), lines.join("\n")));
            }
        };
        part("Lo que pasó", vec![tr("(Cuéntalo aquí: qué hacías, qué esperabas y qué pasó.)").into_owned()]);
        part("Cid y el equipo", self.diag_system());
        part("Lo que hay abierto", self.diag_open_things());
        part("Ajustes cambiados", settings(&self.settings));
        let all = jobs();
        if !all.is_empty() {
            let mut t = vec![
                format!("| {} | {} | {} | {} | {} | {} |", tr("Trabajo"), tr("Veces"), tr("De media"), tr("El que más"), tr("Dejados"), tr("Caídos")),
                "| --- | --- | --- | --- | --- | --- |".to_string(),
            ];
            t.extend(all.iter().map(|j| {
                format!(
                    "| {} | {} | {} ms | {} ms | {} | {} |",
                    tr(j.name),
                    j.runs,
                    j.total.as_millis() / j.runs.max(1) as u128,
                    j.max.as_millis(),
                    j.stopped,
                    j.crashed
                )
            }));
            part("Trabajos en segundo plano", t);
        }
        part("Lo último que ha pasado", lock(&LOG).iter().map(|e| format!("- {}", e.line())).collect());
        if let Some(c) = crash_file().and_then(|f| read_crash(&f)) {
            part("La última vez que se cerró de golpe", crash_lines(&c));
        }
        out
    }

    /// Abre el informe en una pestaña sin guardar, para revisarlo.
    pub fn diag_show(&mut self) {
        let text = self.diag_report();
        self.new_doc();
        self.untitled -= 1;
        let name = format!("{}.md", tr("diagnostico-cid"));
        if let Some(d) = self.docs.last_mut() {
            *d = crate::doc::Doc::from_text(d.id, &text, None, name, &self.syn);
        }
        self.say("Revísalo y borra lo que no quieras contar antes de guardarlo o copiarlo", false);
    }
}

fn crash_lines(c: &Crash) -> Vec<String> {
    let mut v = vec![format!("- Cid {} · {}", plain(&c.version), plain(&c.at))];
    v.extend(c.last.iter().rev().map(|l| format!("- {l}")));
    v
}

/// Se avisa una vez por ventana de lo que se cayó la otra vez.
static TOLD: AtomicBool = AtomicBool::new(false);

impl App {
    /// Al arrancar: si la última vez se cerró de golpe, se dice.
    pub fn diag_tell(&mut self) {
        if !TOLD.swap(true, Ordering::Relaxed) && crashed_before() {
            self.say("Cid se cerró de golpe la última vez. Lo cuenta el informe de diagnóstico (menú de Cid)", true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_sitio_sin_la_carpeta_del_que_compila() {
        let p = |f: &str| Place::new(f, 7).file;
        assert_eq!(p("/home/ana/.cargo/registry/src/index.crates.io-1949/lopdf-0.48.0/src/reader.rs"), "lopdf-0.48.0/src/reader.rs");
        assert_eq!(p("src/doc.rs"), "src/doc.rs");
        assert_eq!(p(r"C:\Users\Ana\cid\src\doc.rs"), "cid/src/doc.rs");
        assert_eq!(p("/home/ana/secreto.rs"), "secreto.rs");
    }

    #[test]
    fn lo_repetido_va_en_una_linea() {
        let mut log = VecDeque::new();
        for ms in [3, 9, 12] {
            push(&mut log, Area::Save, Level::Info, "Guardado", &[("tipo", Val::Is("rs")), ("tardó", Val::Ms(ms))]);
        }
        push(&mut log, Area::Save, Level::Info, "Guardado", &[("tipo", Val::Is("md"))]);
        assert_eq!(log.len(), 2);
        assert!(log[0].line().ends_with("×3"), "{}", log[0].line());
        for _ in 0..KEEP + 50 {
            push(&mut log, Area::Save, Level::Info, "Guardado", &[]);
            push(&mut log, Area::Sync, Level::Error, "No se pudo subir", &[("causa", Val::Io(std::io::ErrorKind::PermissionDenied))]);
        }
        assert_eq!(log.len(), KEEP);
        assert!(log.back().unwrap().line().contains("Sincronizar · ✗ No se pudo subir (causa: PermissionDenied)"));
    }

    /// Nada de lo del usuario sale en el informe, esté donde esté.
    #[test]
    fn el_informe_no_cuenta_nada_suyo() {
        let root = std::env::temp_dir().join(format!("cid-secreto-carpeta-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("secreto-nombre.rs");
        std::fs::write(&file, "fn secreto_del_texto() {}\n").unwrap();
        let raro = root.join("notas.secretoext");
        std::fs::write(&raro, "nada").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.open_path(&file);
        app.open_path(&raro);
        app.docs[0].insert_text("let clave = \"secreto-clave\";");
        let conn = crate::remote::RemoteConn {
            name: "secreto-conexion".into(),
            host: "secreto@secreto-maquina".into(),
            key: "~/.ssh/secreto".into(),
            proxy: "socks5://u:secreto@p:1".into(),
            ..Default::default()
        };
        app.docs[0].remote = Some(crate::remote::RemoteFile { conn: conn.clone(), path: "/secreto/ruta".into(), unsynced: true });
        let s = &mut app.settings;
        s.remotes = vec![conn];
        s.agent_cli = "/opt/secreto/claude".into();
        s.pdf_author = "Secreto Apellido".into();
        s.pdf_signature = Some("/secreto/firma.png".into());
        s.license = "secreto".into();
        s.theme = "secreto-tema".into();
        s.agent_active = "secreto-agente".into();
        s.trusted_folders = vec!["/secreto".into()];
        s.recent_files = vec!["/secreto/x".into()];
        s.keys.insert("secreto".into(), "Ctrl+K".into());
        s.projects.insert("/secreto".into(), crate::settings::Project { run_cmd: "secreto --token".into(), ..Default::default() });
        s.vim = true;
        s.font_size = 17.0;
        app.agent.cur = "secreto-agente".into();
        app.agent.input = "secreto pregunta".into();
        app.say("secreto en el aviso", true);
        note(Area::Save, Level::Error, "No se pudo guardar", &[("tipo", Val::Is(ext(&raro)))]);
        let r = app.diag_report();
        assert!(!r.to_lowercase().contains("secreto"), "{r}");
        // Y sí lo que sirve.
        assert!(r.contains("- vim: sí") && r.contains("- font_size: 17") && r.contains("- remotes: 1 apuntados") && r.contains("- agent_cli: cambiado"), "{r}");
        assert!(r.contains(env!("CARGO_PKG_VERSION")) && r.contains("Sin subir: 1") && r.contains("No se pudo guardar"), "{r}");
        // Se ve antes de guardarlo: una pestaña sin fichero, que se puede tocar.
        app.diag_show();
        let d = app.docs.last().unwrap();
        assert!(d.path.is_none() && !d.temp && d.buf.text().starts_with("# Informe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn la_caida_se_dice_una_vez() {
        let f = std::env::temp_dir().join(format!("cid-caida-{}", std::process::id())).join("caida.json");
        assert!(!tell_crash(&f));
        write_crash(&f, &Place::new("/x/src/doc.rs", 12), vec!["lo último".into()]);
        assert!(tell_crash(&f));
        assert!(!tell_crash(&f));
        let l = crash_lines(&read_crash(&f).unwrap()).join("\n");
        assert!(l.contains("x/src/doc.rs:12") && l.contains("lo último"), "{l}");
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }
}
