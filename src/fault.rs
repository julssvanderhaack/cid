//! Los fallos al guardar en el disco y al subir un fichero a otra máquina.
//!
//! Aquí van como datos: en qué paso ha sido, por qué y qué ha quedado de lo
//! que había. La frase se escribe (y se traduce) al enseñarla, y dice siempre
//! tres cosas: qué ha fallado, qué se conserva y cómo seguir. Al registro de
//! diagnóstico pasa el tipo, nunca una ruta ni lo que conteste ssh.

use crate::app::{Action, App};
use crate::diag::{self, Area, Level, Val};
use crate::dialogs::Dialog;
use crate::i18n::tr;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

// ---- guardar en el disco -----------------------------------------------------

/// En qué paso de guardar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOp {
    /// Preparar lo que se va a escribir (un PDF se monta entero antes).
    Build,
    /// Crear el temporal, o abrir el fichero para escribir encima.
    Open,
    /// Escribir el temporal.
    Write,
    /// Que el disco confirme que lo tiene.
    Flush,
    /// Cambiar el fichero por el temporal, ya escrito.
    Replace,
    /// Escribir encima (enlaces duros, otro dueño, una carpeta en la que no se
    /// puede crear nada).
    Overwrite,
}

#[derive(Debug)]
pub enum SaveWhy {
    Io(Error),
    /// El documento no se escribe: una vista, un Word.
    ReadOnly,
    /// El fichero cambió en el disco mientras se le daba formato al texto.
    Changed,
    /// Lo que dice quien prepara el contenido.
    Text(String),
}

/// Qué hay ahora en el sitio del fichero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Lo mismo que había.
    Old,
    /// Se había empezado a escribir encima: se ha vuelto a poner lo de antes.
    Restored,
    /// Está a medias. Lo que tenía, en esa copia.
    Rescued(PathBuf),
    /// Está a medias, y no se ha podido dejar copia de lo que tenía.
    Broken,
}

#[derive(Debug)]
pub struct SaveError {
    pub op: SaveOp,
    pub why: SaveWhy,
    pub kept: Kept,
}

/// Lo que se dice de un fallo del sistema: con palabras, los corrientes.
fn io_text(e: &Error) -> String {
    // En Windows: lo tiene abierto otro programa y no deja.
    let busy = cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    let s = match e.kind() {
        _ if busy => "lo está usando otro programa",
        ErrorKind::StorageFull => "no queda sitio en el disco",
        ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => "se ha llegado al tope de espacio que deja el sistema",
        ErrorKind::PermissionDenied => "no hay permiso para escribir ahí",
        ErrorKind::ReadOnlyFilesystem => "el disco está montado solo para leer",
        ErrorKind::NotFound | ErrorKind::NotADirectory => "la carpeta ya no está",
        ErrorKind::IsADirectory => "hay una carpeta con ese nombre",
        ErrorKind::ResourceBusy | ErrorKind::ExecutableFileBusy => "lo está usando otro programa",
        _ => return e.to_string(),
    };
    tr(s).into_owned()
}

impl SaveError {
    pub fn io(op: SaveOp, e: Error, kept: Kept) -> Self {
        SaveError { op, why: SaveWhy::Io(e), kept }
    }

    /// Algo que se ha parado antes de tocar el fichero.
    pub fn before(why: SaveWhy) -> Self {
        SaveError { op: SaveOp::Build, why, kept: Kept::Old }
    }

    /// La causa, para decirla en una línea.
    pub fn why(&self) -> String {
        match &self.why {
            SaveWhy::Io(e) => io_text(e),
            SaveWhy::ReadOnly => tr("este documento es solo para leer").into_owned(),
            SaveWhy::Changed => tr("el fichero ha cambiado en el disco mientras se le daba formato").into_owned(),
            SaveWhy::Text(t) => tr(t).into_owned(),
        }
    }

    /// Qué ha fallado: el paso y la causa.
    pub fn what(&self) -> String {
        let step = match self.op {
            SaveOp::Build => "No se ha llegado a escribir",
            SaveOp::Open => "No se ha podido abrir para escribir",
            SaveOp::Write => "No se ha podido escribir entero",
            SaveOp::Flush => "El disco no ha confirmado lo escrito",
            SaveOp::Replace => "Se ha escrito aparte, pero no se ha podido poner en su sitio",
            SaveOp::Overwrite => "Se ha cortado mientras se escribía encima",
        };
        format!("{}: {}.", tr(step), self.why())
    }

    /// Qué se conserva.
    pub fn kept(&self) -> String {
        let file = match &self.kept {
            Kept::Old => tr("El fichero del disco sigue como estaba.").into_owned(),
            Kept::Restored => tr("En el fichero se ha vuelto a poner lo que tenía.").into_owned(),
            Kept::Rescued(p) => tr(&format!("El fichero ha quedado a medias; lo que tenía está en {}.", p.display())).into_owned(),
            Kept::Broken => tr("El fichero ha quedado a medias y no se ha podido dejar copia de lo que tenía.").into_owned(),
        };
        if matches!(self.why, SaveWhy::ReadOnly) {
            return file;
        }
        format!("{file} {}", tr("Tu texto sigue en la pestaña, sin guardar."))
    }

    /// Cómo seguir.
    pub fn how(&self) -> String {
        let s = match &self.why {
            SaveWhy::ReadOnly => "Copia lo que necesites a un documento nuevo.",
            SaveWhy::Changed => "Mira qué ha cambiado y vuelve a guardar.",
            SaveWhy::Io(e) => match e.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => "Libera sitio y vuelve a guardar, o guárdalo en otro disco.",
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "Guárdalo en otro sitio, o cambia los permisos y vuelve a guardar.",
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::IsADirectory => "Guárdalo en otra carpeta o con otro nombre.",
                _ => "Vuelve a guardar; si sigue igual, guárdalo en otro sitio.",
            },
            SaveWhy::Text(_) => "Vuelve a guardar; si sigue igual, guárdalo en otro sitio.",
        };
        tr(s).into_owned()
    }

    /// Lo apunta en el registro: el paso, la clase de fallo y qué ha quedado.
    fn log(&self, path: Option<&Path>) {
        let step = match self.op {
            SaveOp::Build => "preparar",
            SaveOp::Open => "abrir",
            SaveOp::Write => "escribir",
            SaveOp::Flush => "asegurar",
            SaveOp::Replace => "sustituir",
            SaveOp::Overwrite => "escribir encima",
        };
        let why = match &self.why {
            SaveWhy::Io(e) => Val::Io(e.kind()),
            SaveWhy::ReadOnly => Val::Is("solo lectura"),
            SaveWhy::Changed => Val::Is("cambió en el disco"),
            SaveWhy::Text(_) => Val::Is("otra"),
        };
        let kept = match self.kept {
            Kept::Old => "como estaba",
            Kept::Restored => "repuesto",
            Kept::Rescued(_) => "a medias, con copia",
            Kept::Broken => "a medias",
        };
        let kind = path.map_or("sin guardar nunca", diag::ext);
        diag::note(
            Area::Save,
            Level::Error,
            "No se pudo guardar",
            &[("tipo", Val::Is(kind)), ("paso", Val::Is(step)), ("causa", why), ("el fichero", Val::Is(kept))],
        );
    }
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.what(), self.kept(), self.how())
    }
}

impl From<SaveError> for String {
    fn from(e: SaveError) -> String {
        e.to_string()
    }
}

/// Para lo que solo quiere saber si se ha escrito (los ajustes, una copia).
impl From<SaveError> for Error {
    fn from(e: SaveError) -> Error {
        match e.why {
            SaveWhy::Io(io) => io,
            _ => Error::other(e.to_string()),
        }
    }
}

/// Deja `bytes` en `~/.local/state/cid/rescate`: lo que tenía un fichero que
/// se ha quedado a medias y en el que no se ha podido volver a poner.
pub fn rescue(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    let dir = if cfg!(test) { std::env::temp_dir().join("cid-rescate-prueba") } else { crate::sys::state_base()?.join("cid").join("rescate") };
    rescue_in(&dir, path, bytes)
}

fn rescue_in(dir: &Path, path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir).ok()?;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let to = dir.join(format!("{ms}-{name}"));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    // El fichero podía ser privado: la copia, solo para su dueño.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&to).ok()?;
    if f.write_all(bytes).and_then(|_| f.sync_all()).is_err() {
        let _ = std::fs::remove_file(&to);
        return None;
    }
    Some(to)
}

// ---- otra máquina ----------------------------------------------------------------

/// En qué paso de tratar con otra máquina.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncOp {
    /// Ver una carpeta de allí.
    List,
    /// Traer un fichero.
    Fetch,
    /// Leer la copia de aquí para subirla.
    Local,
    /// Mandarlo (no se sabe más: ha fallado la propia conexión).
    Send,
    /// Crear allí un temporal.
    Stage,
    /// Que llegue entero al temporal.
    Arrive,
    /// Pasarlo del temporal a su sitio.
    Place,
    /// Comprobar cómo ha quedado.
    Check,
}

#[derive(Debug)]
pub enum SyncWhy {
    /// No se ha podido lanzar `ssh`.
    NoSsh(Error),
    /// No hay una máquina con ese nombre.
    Host,
    /// No contesta.
    Silent,
    /// No acepta la clave.
    Auth,
    /// No es la máquina que se conocía.
    HostKey,
    /// Se ha cortado a medias.
    Cut,
    Denied,
    Full,
    Missing,
    /// Leyendo aquí.
    Io(Error),
    /// El hilo que lo hacía se ha caído.
    Crashed(crate::job::Crashed),
    /// Lo que dice ssh, o la máquina, y no es nada de lo de arriba.
    Other(String),
}

impl SyncWhy {
    /// Lo que dice `ssh` cuando el que falla es él (siempre en inglés).
    pub fn from_ssh(text: &str) -> Self {
        let l = text.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| l.contains(w));
        if has(&["host key verification failed", "identification has changed"]) {
            SyncWhy::HostKey
        } else if has(&["permission denied (", "too many authentication failures", "no supported authentication"]) {
            SyncWhy::Auth
        } else if has(&["could not resolve", "name or service not known", "nodename nor servname"]) {
            SyncWhy::Host
        } else if has(&["connection refused", "no route to host", "timed out", "unreachable"]) {
            SyncWhy::Silent
        } else if has(&["connection reset", "broken pipe", "closed by", "lost connection", "not responding"]) || l.trim().is_empty() {
            SyncWhy::Cut
        } else {
            SyncWhy::Other(last_line(text))
        }
    }

    /// Lo que dice una orden de allí (se lanza con `LC_ALL=C`: en inglés).
    pub fn from_there(text: &str) -> Self {
        let l = text.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| l.contains(w));
        if has(&["no space left", "quota exceeded"]) {
            SyncWhy::Full
        } else if has(&["no such file", "not a directory", "nonexistent"]) {
            SyncWhy::Missing
        } else if has(&["permission denied", "read-only file system", "not permitted", "cannot create"]) {
            SyncWhy::Denied
        } else {
            SyncWhy::Other(last_line(text))
        }
    }

    /// Si la conexión no ha llegado ni a abrirse (allí no ha pasado nada).
    fn never_in(&self) -> bool {
        matches!(self, SyncWhy::NoSsh(_) | SyncWhy::Host | SyncWhy::Silent | SyncWhy::Auth | SyncWhy::HostKey)
    }
}

fn last_line(t: &str) -> String {
    t.trim().lines().last().unwrap_or("").chars().take(200).collect()
}

/// Qué ha quedado en la otra máquina.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    Same,
    /// Puede estar a medias; lo mandado está entero allí, en ese temporal.
    Partial(String),
    /// Se cortó y no se sabe hasta dónde llegó.
    Unknown,
    /// Ya está puesto: ha fallado solo la comprobación.
    Placed,
}

#[derive(Debug)]
pub struct SyncError {
    pub op: SyncOp,
    pub why: SyncWhy,
    pub left: Left,
}

impl SyncError {
    /// Lo que no llega a cambiar nada allí.
    pub fn read(op: SyncOp, why: SyncWhy) -> Self {
        SyncError { op, why, left: Left::Same }
    }

    /// Un fallo de la conexión mientras se subía.
    pub fn sending(why: SyncWhy) -> Self {
        let left = if why.never_in() { Left::Same } else { Left::Unknown };
        SyncError { op: SyncOp::Send, why, left }
    }

    pub fn why(&self) -> String {
        let s = match &self.why {
            SyncWhy::NoSsh(e) => return format!("{} ({e})", tr("no se ha podido lanzar ssh")),
            SyncWhy::Io(e) => return io_text(e),
            SyncWhy::Crashed(c) => return c.to_string(),
            SyncWhy::Other(t) if t.is_empty() => "no ha dicho por qué",
            SyncWhy::Other(t) => return t.clone(),
            SyncWhy::Host => "no se encuentra esa máquina",
            SyncWhy::Silent => "la máquina no contesta",
            SyncWhy::Auth => "la máquina no acepta la clave",
            SyncWhy::HostKey => "la máquina no es la que se conocía (su clave ha cambiado)",
            SyncWhy::Cut => "se ha cortado la conexión",
            SyncWhy::Denied => "allí no hay permiso",
            SyncWhy::Full => "allí no queda sitio",
            SyncWhy::Missing => "allí no está esa carpeta o ese fichero",
        };
        tr(s).into_owned()
    }

    pub fn what(&self) -> String {
        let step = match self.op {
            SyncOp::List => "No se ha podido ver la carpeta",
            SyncOp::Fetch => "No se ha podido traer el fichero",
            SyncOp::Local => "No se ha podido leer la copia de este equipo",
            SyncOp::Send => "No se ha podido mandar",
            SyncOp::Stage => "No se ha podido preparar un temporal allí",
            SyncOp::Arrive => "No ha llegado entero",
            SyncOp::Place => "Ha llegado, pero no se ha podido poner en su sitio",
            SyncOp::Check => "Está subido, pero no se ha podido comprobar",
        };
        format!("{}: {}.", tr(step), self.why())
    }

    pub fn kept(&self) -> String {
        if matches!(self.op, SyncOp::List | SyncOp::Fetch) {
            return String::new();
        }
        let there = match &self.left {
            Left::Same => tr("Lo de allí sigue como estaba.").into_owned(),
            Left::Partial(t) => tr(&format!("El fichero de allí puede haber quedado a medias; lo que has guardado está entero allí, en {t}.")).into_owned(),
            Left::Unknown => tr("No se sabe si allí ha llegado a cambiar.").into_owned(),
            Left::Placed => tr("Lo de allí ya es lo que has guardado.").into_owned(),
        };
        format!("{there} {}", tr("Lo tuyo está guardado en este equipo y sigue en la pestaña."))
    }

    pub fn how(&self) -> String {
        let s = match (&self.why, self.op) {
            (SyncWhy::Auth, _) => "Entra en esa máquina desde una terminal, para dar la clave o la contraseña, y vuelve a intentarlo.",
            (SyncWhy::HostKey, _) => "Averigua por qué ha cambiado antes de seguir: podría no ser tu máquina.",
            (SyncWhy::NoSsh(_), _) => "Comprueba que está instalado.",
            (SyncWhy::Host, _) => "Revisa el nombre en Ajustes → Sesiones remotas.",
            (_, SyncOp::List | SyncOp::Fetch) => return String::new(),
            (SyncWhy::Denied, _) => "Cambia los permisos allí, o guárdalo con otro nombre.",
            (SyncWhy::Full, _) => "Libera sitio allí y vuelve a subirlo.",
            (SyncWhy::Missing, _) => "Crea la carpeta allí y vuelve a subirlo.",
            (SyncWhy::Silent | SyncWhy::Cut, _) => "Comprueba la conexión y vuelve a subirlo: va otra vez entero.",
            _ => "Vuelve a subirlo: va otra vez entero.",
        };
        tr(s).into_owned()
    }

    pub fn log(&self) {
        let step = match self.op {
            SyncOp::List => "ver la carpeta",
            SyncOp::Fetch => "traer",
            SyncOp::Local => "leer lo de aquí",
            SyncOp::Send => "mandar",
            SyncOp::Stage => "temporal",
            SyncOp::Arrive => "llegar entero",
            SyncOp::Place => "poner en su sitio",
            SyncOp::Check => "comprobar",
        };
        let why = match &self.why {
            SyncWhy::NoSsh(_) => Val::Is("sin ssh"),
            SyncWhy::Host => Val::Is("no se encuentra"),
            SyncWhy::Silent => Val::Is("no contesta"),
            SyncWhy::Auth => Val::Is("no acepta la clave"),
            SyncWhy::HostKey => Val::Is("otra clave"),
            SyncWhy::Cut => Val::Is("se cortó"),
            SyncWhy::Denied => Val::Is("sin permiso"),
            SyncWhy::Full => Val::Is("sin sitio"),
            SyncWhy::Missing => Val::Is("no está"),
            SyncWhy::Io(e) => Val::Io(e.kind()),
            SyncWhy::Crashed(_) => Val::Is("se cayó"),
            SyncWhy::Other(_) => Val::Is("otra"),
        };
        let left = match self.left {
            Left::Same => "como estaba",
            Left::Partial(_) => "a medias, con copia",
            Left::Unknown => "no se sabe",
            Left::Placed => "puesto",
        };
        diag::note(Area::Sync, Level::Error, "Falló con otra máquina", &[("paso", Val::Is(step)), ("causa", why), ("lo de allí", Val::Is(left))]);
    }
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all: Vec<String> = [self.what(), self.kept(), self.how()].into_iter().filter(|s| !s.is_empty()).collect();
        write!(f, "{}", all.join(" "))
    }
}

// ---- en la ventana -----------------------------------------------------------------

/// El último fallo de un documento, hasta que se guarda o se sube bien.
#[derive(Debug)]
pub enum Fault {
    Save(SaveError),
    Sync(SyncError),
}

impl Fault {
    /// Para la barra de abajo.
    pub fn title(&self) -> &'static str {
        match self {
            Fault::Save(_) => "No se pudo guardar",
            Fault::Sync(_) => "No se pudo subir",
        }
    }

    fn why(&self) -> String {
        match self {
            Fault::Save(e) => e.why(),
            Fault::Sync(e) => e.why(),
        }
    }

    /// Los tres párrafos del diálogo.
    fn parts(&self) -> [String; 3] {
        match self {
            Fault::Save(e) => [e.what(), e.kept(), e.how()],
            Fault::Sync(e) => [e.what(), e.kept(), e.how()],
        }
    }
}

impl App {
    /// Un documento que no se ha podido guardar o subir. Se dice abajo y se
    /// queda con él; `ask`, si lo acaba de pedir el usuario: entonces, además,
    /// se le cuenta entero y con lo que puede hacer.
    pub(crate) fn failed(&mut self, id: u64, f: Fault, ask: bool) {
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
        match &f {
            Fault::Save(e) => e.log(d.path.as_deref()),
            Fault::Sync(e) => e.log(),
        }
        let text = format!("{} «{}»: {}", tr(f.title()), d.name, f.why());
        d.fault = Some(Box::new(f));
        self.say(text, true);
        if ask && self.dialog.is_none() {
            self.show_fault(id);
        }
    }

    /// Qué pasó con un documento, qué se conserva y cómo seguir.
    pub fn show_fault(&mut self, id: u64) {
        let Some(d) = self.docs.iter().find(|d| d.id == id) else { return };
        let Some(f) = &d.fault else { return };
        let [what, kept, how] = f.parts();
        let text = format!("{} «{}».\n\n{what}\n{kept}\n\n{how}", tr(f.title()), d.name);
        let again = if matches!(**f, Fault::Sync(_)) { "Volver a subirlo" } else { "Volver a guardar" };
        let mut b: Vec<(String, Action, bool)> = Vec::new();
        match &**f {
            Fault::Save(SaveError { kept: Kept::Rescued(p), .. }) => b.push(("Ver lo que tenía".into(), Action::OpenPath(p.clone()), false)),
            Fault::Save(SaveError { why: SaveWhy::Changed, .. }) => b.push(("Comparar".into(), Action::CompareDisk(id), false)),
            _ => {}
        }
        if !matches!(&**f, Fault::Save(SaveError { why: SaveWhy::ReadOnly, .. })) {
            b.push(("Guardar como…".into(), Action::SaveElsewhere(id), false));
            b.push((again.into(), Action::SaveAgain(id), true));
        }
        self.dialog = Some(Dialog::confirm(text, b));
    }

    /// Los botones de ese diálogo.
    pub fn save_again(&mut self, id: u64) {
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.save_for_command(i);
        }
    }

    pub fn save_elsewhere(&mut self, id: u64) {
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.active = i;
            self.open_file_dialog(crate::dialogs::FileMode::SaveAs { doc: id, close: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada fallo dice las tres cosas: qué, qué se conserva y cómo seguir.
    #[test]
    fn cada_fallo_dice_las_tres_cosas() {
        for op in [SaveOp::Build, SaveOp::Open, SaveOp::Write, SaveOp::Flush, SaveOp::Replace, SaveOp::Overwrite] {
            for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied, ErrorKind::NotFound, ErrorKind::ResourceBusy, ErrorKind::Other] {
                for kept in [Kept::Old, Kept::Restored, Kept::Rescued("/copia".into()), Kept::Broken] {
                    let e = SaveError::io(op, Error::from(kind), kept);
                    assert!(!e.what().is_empty() && e.kept().contains("pestaña") && !e.how().is_empty(), "{e}");
                }
            }
        }
        for op in [SyncOp::Local, SyncOp::Send, SyncOp::Stage, SyncOp::Arrive, SyncOp::Place, SyncOp::Check] {
            for why in [
                SyncWhy::Host,
                SyncWhy::Silent,
                SyncWhy::Auth,
                SyncWhy::HostKey,
                SyncWhy::Cut,
                SyncWhy::Denied,
                SyncWhy::Full,
                SyncWhy::Missing,
                SyncWhy::Other("raro".into()),
            ] {
                let e = SyncError { op, why, left: Left::Partial("/tmp/tmp.1".into()) };
                assert!(e.kept().contains("/tmp/tmp.1") && e.kept().contains("pestaña") && !e.how().is_empty(), "{e}");
            }
        }
    }

    #[test]
    fn lo_que_dice_ssh() {
        let s = |t: &str| SyncWhy::from_ssh(t);
        assert!(matches!(s("ssh: Could not resolve hostname srv: Name or service not known"), SyncWhy::Host));
        assert!(matches!(s("ssh: connect to host srv port 22: Connection refused"), SyncWhy::Silent));
        assert!(matches!(s("ssh: connect to host srv port 22: Connection timed out"), SyncWhy::Silent));
        assert!(matches!(s("ana@srv: Permission denied (publickey,password)."), SyncWhy::Auth));
        assert!(matches!(s("Host key verification failed."), SyncWhy::HostKey));
        assert!(matches!(s("client_loop: send disconnect: Broken pipe"), SyncWhy::Cut));
        assert!(matches!(s(""), SyncWhy::Cut));
        assert!(matches!(s("algo\nraro de verdad"), SyncWhy::Other(t) if t == "raro de verdad"));
        let t = |t: &str| SyncWhy::from_there(t);
        assert!(matches!(t("sh: 1: cannot create /etc/x: Permission denied"), SyncWhy::Denied));
        assert!(matches!(t("sh: 1: cannot create /no/x: Directory nonexistent"), SyncWhy::Missing));
        assert!(matches!(t("bash: /no/x: No such file or directory"), SyncWhy::Missing));
        assert!(matches!(t("cat: write error: No space left on device"), SyncWhy::Full));
    }

    /// Se cuenta entero, se queda con el documento y se va al guardar bien.
    #[test]
    fn el_fallo_se_queda_hasta_que_se_arregla() {
        let root = std::env::temp_dir().join(format!("cid-fallo-{}", std::process::id()));
        let dir = root.join("carpeta");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "antes").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.format_on_save = false;
        app.settings.local_history = false;
        let mut d = crate::doc::Doc::open(1, &file, &app.syn).unwrap();
        d.insert_text("mío, ");
        app.docs.push(d);
        app.active = 0;
        // Un fichero donde estaba la carpeta: no se puede ni como administrador.
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, "").unwrap();
        app.run(Action::Save, &ctx);
        let Some(Dialog::Confirm { text, buttons }) = &app.dialog else { panic!("no se cuenta") };
        assert!(
            text.contains("«a.txt»")
                && text.contains("la carpeta ya no está")
                && text.contains("sigue como estaba")
                && text.contains("sin guardar")
                && text.contains("otra carpeta"),
            "{text}"
        );
        assert!(buttons.iter().any(|b| matches!(b.1, Action::SaveAgain(1))) && buttons.iter().any(|b| matches!(b.1, Action::SaveElsewhere(1))));
        assert!(app.docs[0].dirty() && app.docs[0].fault.is_some() && app.note_bad);
        // El autoguardado lo dice abajo y no se pone delante.
        app.dialog = None;
        app.quiet_save = true;
        assert!(!app.save_doc_pub(0) && app.dialog.is_none() && app.note.contains("a.txt"));
        app.quiet_save = false;
        app.run(Action::ShowFault(1), &ctx);
        assert!(app.dialog.is_some());
        // Arreglado: se guarda y ya no hay nada que contar.
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        app.run(Action::SaveAgain(1), &ctx);
        assert!(app.docs[0].fault.is_none() && !app.docs[0].dirty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mío, antes");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn el_rescate_no_pisa_otro() {
        let dir = std::env::temp_dir().join(format!("cid-rescate-{}", std::process::id()));
        let a = rescue_in(&dir, Path::new("/x/nota.txt"), b"uno").unwrap();
        assert!(a.file_name().unwrap().to_string_lossy().ends_with("-nota.txt"));
        assert_eq!(std::fs::read(&a).unwrap(), b"uno");
        // El mismo nombre en el mismo instante: no se escribe encima.
        std::fs::write(&a, b"otro").unwrap();
        while let Some(b) = rescue_in(&dir, Path::new("/x/nota.txt"), b"dos") {
            assert_ne!(a, b);
            if std::fs::read_dir(&dir).unwrap().count() > 3 {
                break;
            }
        }
        assert_eq!(std::fs::read(&a).unwrap(), b"otro");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
