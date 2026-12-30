//! La sesión de cada carpeta, como Notepad++: al salir (y cada pocos
//! segundos) se apunta qué ficheros hay abiertos y por dónde iba cada uno, y
//! el texto de los que tienen cambios sin guardar se copia aparte. Al volver
//! a abrir la carpeta está todo como se dejó, sin haber preguntado nada.
//! Vive en ~/.local/state/cid/sessions/<carpeta>/.

use crate::app::App;
use crate::diag::{self, Area, Level, Val};
use crate::doc::Doc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Default)]
struct SDoc {
    path: Option<String>,
    name: String,
    /// El fichero con el texto sin guardar, si lo hay.
    backup: Option<String>,
    caret: usize,
    top: f64,
    syntax: Option<String>,
    preview: bool,
    /// La copia de aquí de un fichero de otra máquina: cuál.
    #[serde(default)]
    remote: Option<crate::remote::RemoteFile>,
    /// Con cambios sin guardar: cómo se iba a guardar (la codificación también
    /// se cambia) y de cuándo era el fichero sobre el que se escribía.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shape: Option<crate::textio::Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mtime: Option<std::time::SystemTime>,
}

#[derive(Serialize, Deserialize, Default)]
struct Session {
    docs: Vec<SDoc>,
    active: usize,
    untitled: usize,
    /// Los puntos de parada: fichero → líneas.
    #[serde(default)]
    breakpoints: std::collections::BTreeMap<String, Vec<usize>>,
    /// Y los que llevan condición, con ella.
    #[serde(default)]
    rules: std::collections::BTreeMap<String, Vec<(usize, crate::breakpoint::Rule)>>,
    /// Las pruebas que se repiten al guardar.
    #[serde(default)]
    retest: std::collections::BTreeSet<(PathBuf, String)>,
}

type Points = std::collections::BTreeMap<PathBuf, crate::breakpoint::Lines>;
/// Las líneas de cada fichero (como las guardaban los Cid de antes) y las condiciones.
type Kept = (std::collections::BTreeMap<String, Vec<usize>>, std::collections::BTreeMap<String, Vec<(usize, crate::breakpoint::Rule)>>);

pub fn points_out(all: &Points) -> Kept {
    let name = |p: &PathBuf| p.to_string_lossy().into_owned();
    let lines = all.iter().map(|(p, l)| (name(p), l.keys().copied().collect())).collect();
    let rules = all
        .iter()
        .map(|(p, l)| (name(p), l.iter().filter(|r| !r.1.plain()).map(|(l, r)| (*l, r.clone())).collect::<Vec<_>>()))
        .filter(|r| !r.1.is_empty())
        .collect();
    (lines, rules)
}

pub fn points_in((lines, mut rules): Kept) -> Points {
    let mut out = Points::new();
    for (p, l) in lines.into_iter().filter(|l| !l.1.is_empty()) {
        let mut set: crate::breakpoint::Lines = l.into_iter().map(|l| (l, Default::default())).collect();
        for (l, r) in rules.remove(&p).unwrap_or_default() {
            if let Some(there) = set.get_mut(&l) {
                *there = r;
            }
        }
        out.insert(PathBuf::from(p), set);
    }
    out
}

fn dir_for(root: &Path) -> Option<PathBuf> {
    let base = crate::sys::state_base()?;
    // Un nombre estable para la carpeta: FNV-1a de su ruta.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in root.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').take(24).collect();
    Some(base.join("cid").join("sessions").join(format!("{name}-{h:016x}")))
}

/// Si el proceso que dejó el cerrojo sigue vivo (y es otro Cid).
fn lock_alive(pid: u32) -> bool {
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.contains("cid"));
    }
    // Sin /proc: que el proceso exista basta.
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }
    #[cfg(windows)]
    {
        crate::sys::cid_alive(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Un fichero abierto en otra ventana: la sesión es una sola, la de la
/// ventana principal, y estos van en ella para no perderlos si el programa
/// se cierra de golpe. `text` solo si está sin guardar.
pub struct Guest {
    pub win: u64,
    pub id: u64,
    pub state: u64,
    pub caret: usize,
    pub top: f64,
    pub path: Option<PathBuf>,
    pub name: String,
    pub syntax: Option<String>,
    pub preview: bool,
    pub text: Option<ropey::Rope>,
    pub remote: Option<crate::remote::RemoteFile>,
    pub shape: crate::textio::Shape,
    pub mtime: Option<std::time::SystemTime>,
}

impl Guest {
    pub fn of(win: u64, d: &crate::doc::Doc, syn: &crate::syntax::Syntaxes) -> Option<Self> {
        if d.diff.is_some() || d.temp {
            return None;
        }
        let dirty = !d.is_media() && (d.buf.dirty() || (d.path.is_none() && d.buf.len_chars() > 0));
        if d.path.is_none() && !dirty {
            return None;
        }
        Some(Guest {
            win,
            id: d.id,
            state: d.buf.state(),
            caret: d.caret,
            top: d.top,
            path: d.path.clone(),
            name: d.name.clone(),
            syntax: d.path.is_none().then(|| syn.name(d.syn.syntax).to_string()),
            preview: d.preview.is_some(),
            text: dirty.then(|| d.buf.rope().clone()),
            remote: d.remote.clone(),
            shape: d.shape(),
            mtime: d.mtime,
        })
    }
}

impl App {
    /// Solo una ventana lleva la sesión de una carpeta: dos a la vez se
    /// pisarían las copias de lo que está sin guardar (los `backup-N.txt` se
    /// numeran igual en cada proceso). La segunda funciona sin sesión, y por
    /// eso pregunta al salir como cuando la sesión está desactivada.
    pub fn session_owned(&mut self) -> bool {
        if !self.settings.restore_session {
            return false;
        }
        if let Some(own) = self.session_owner {
            return own;
        }
        let own = (|| {
            let dir = dir_for(&self.root)?;
            std::fs::create_dir_all(&dir).ok()?;
            let lock = dir.join("lock");
            let me = std::process::id();
            let other = std::fs::read_to_string(&lock).ok().and_then(|t| t.trim().parse::<u32>().ok());
            if other.is_some_and(|pid| pid != me && lock_alive(pid)) {
                return Some(false);
            }
            std::fs::write(&lock, me.to_string()).ok()?;
            Some(true)
        })()
        .unwrap_or(false);
        self.session_owner = Some(own);
        own
    }

    /// Suelta el cerrojo de la sesión (al salir o al cambiar de carpeta).
    pub fn session_release(&mut self) {
        if self.session_owner.take() == Some(true) {
            if let Some(dir) = dir_for(&self.root) {
                let _ = std::fs::remove_file(dir.join("lock"));
            }
        }
    }

    fn session_key(&self) -> Vec<(u64, u64, usize)> {
        let mut k: Vec<(u64, u64, usize)> = self.docs.iter().map(|d| (d.id, d.buf.state(), d.caret)).collect();
        k.push((u64::MAX, self.active as u64, 0));
        k.extend(self.guests.iter().map(|g| ((g.win << 40) | g.id, g.state, g.caret)));
        // Los puntos de parada, resumidos en un número.
        let mut h: u64 = 0xcbf29ce484222325;
        for (p, lines) in &self.debug.breakpoints {
            for b in p.to_string_lossy().bytes().chain(lines.iter().flat_map(|(l, r)| {
                l.to_le_bytes().into_iter().chain(r.hits.to_le_bytes()).chain(r.cond.bytes()).chain([0]).chain(r.log.bytes()).chain([0]).collect::<Vec<u8>>()
            })) {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        for b in self.retest.chosen.iter().flat_map(|(p, n)| p.to_string_lossy().bytes().chain(n.bytes()).chain([0]).collect::<Vec<u8>>()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        k.push((u64::MAX - 1, h, 0));
        k
    }

    /// Guarda la sesión si ha cambiado algo desde la última vez. Devuelve si
    /// ha quedado todo guardado: quien sale sin preguntar depende de ello.
    pub fn save_session(&mut self, force: bool) -> bool {
        // La sesión de la carpeta es de la ventana principal; las demás se
        // juntan con ella al salir.
        if self.secondary || !self.session_owned() {
            return false;
        }
        let key = self.session_key();
        if !force && key == self.session_saved {
            return true;
        }
        let Some(dir) = dir_for(&self.root) else { return false };
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let mut ok = true;
        let mut later = false;
        let mut keep: Vec<String> = Vec::new();
        let tag = self.backups_tag;
        let mut s = Session { untitled: self.untitled, ..Default::default() };
        (s.breakpoints, s.rules) = points_out(&self.debug.breakpoints);
        s.retest = self.retest.chosen.clone();
        for (i, d) in self.docs.iter().enumerate() {
            if i == self.active {
                // (no todas las pestañas se guardan: el sitio entre las que sí)
                s.active = s.docs.len();
            }
            if d.diff.is_some() || d.temp {
                continue; // una comparación o una vista de git no se guardan
            }
            let dirty = !d.is_media() && (d.buf.dirty() || (d.path.is_none() && d.buf.len_chars() > 0));
            let backup = if dirty {
                let name = format!("backup-{tag:x}-{}.txt", d.id);
                // Solo se reescribe si el texto ha cambiado.
                let state = (d.id, d.buf.state());
                let written = self.backups_written.contains(&state) || async_done(state);
                if !written || !dir.join(&name).exists() {
                    // (la cuerda se comparte: copiarla no copia el texto)
                    let text = d.buf.rope().clone();
                    if !force && d.big() && backup_serves(&dir.join(&name), d.mtime) && !(d.buf.idle_for().as_secs() >= 2 && d.io_rested()) {
                        // Uno grande no se reescribe entero cada pocos segundos: vale
                        // la copia de antes hasta que se pare un poco, y se vuelve a mirar.
                        later = true;
                    } else if !force && text.len_bytes() > 256 * 1024 {
                        // Las copias periódicas de un fichero grande, aparte: escribirlo
                        // entero cada pocos segundos daba tirones al escribir. Cuenta
                        // como hecha cuando de verdad se ha escrito (al salir, si no,
                        // se escribe otra vez aquí).
                        let file = dir.join(&name);
                        let ticket = next_ticket();
                        crate::job::detach("copia de la sesión", move || {
                            if write_backup(&file, &text, ticket).is_ok() {
                                ASYNC_DONE.lock().unwrap_or_else(|e| e.into_inner()).push(state);
                            }
                        });
                    } else if write_backup(&dir.join(&name), &text, next_ticket()).is_err() {
                        ok = false;
                        continue;
                    } else {
                        self.backups_written.retain(|(id, _)| *id != d.id);
                        self.backups_written.push(state);
                    }
                }
                keep.push(name.clone());
                Some(name)
            } else {
                None
            };
            if d.path.is_none() && backup.is_none() {
                continue; // un «sin título» vacío
            }
            s.docs.push(SDoc {
                path: d.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                name: d.name.clone(),
                shape: backup.is_some().then(|| d.shape()),
                mtime: d.mtime.filter(|_| backup.is_some()),
                backup,
                caret: d.caret,
                top: d.top,
                syntax: d.path.is_none().then(|| self.syn.name(d.syn.syntax).to_string()),
                preview: d.preview.is_some(),
                remote: d.remote.clone(),
            });
        }
        // Los de las otras ventanas, detrás.
        for g in &self.guests {
            let backup = match &g.text {
                Some(text) => {
                    let name = format!("backup-{tag:x}-w{}-{}.txt", g.win, g.id);
                    let state = ((g.win << 40) | g.id, g.state);
                    if !self.backups_written.contains(&state) || !dir.join(&name).exists() {
                        if write_rope(&dir.join(&name), text).is_err() {
                            ok = false;
                            continue;
                        }
                        self.backups_written.retain(|(id, _)| *id != state.0);
                        self.backups_written.push(state);
                    }
                    keep.push(name.clone());
                    Some(name)
                }
                None => None,
            };
            s.docs.push(SDoc {
                path: g.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                name: g.name.clone(),
                shape: backup.is_some().then_some(g.shape),
                mtime: g.mtime.filter(|_| backup.is_some()),
                backup,
                caret: g.caret,
                top: g.top,
                syntax: g.syntax.clone(),
                preview: g.preview,
                remote: g.remote.clone(),
            });
        }
        match serde_json::to_string_pretty(&s) {
            Ok(json) => ok &= crate::fsutil::write_atomic(&dir.join("session.json"), json.as_bytes()).is_ok(),
            Err(_) => ok = false,
        }
        if !ok {
            // Sin la lista nueva escrita no se borra ninguna copia.
            return false;
        }
        // Las copias de lo que ya está guardado o cerrado sobran.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("backup-") && !keep.contains(&n) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        if !later {
            self.session_saved = key;
        }
        true
    }

    /// Cada pocos segundos, por si el programa se cierra de golpe.
    pub fn session_tick(&mut self) {
        if !self.session_owned() {
            return;
        }
        if self.session_at.elapsed().as_secs_f32() > 4.0 {
            self.session_at = std::time::Instant::now();
            if !self.save_session(false) {
                diag::note(Area::Session, Level::Error, "No se pudo guardar la sesión", &[]);
            }
        }
        self.ctx.request_repaint_after(std::time::Duration::from_secs(5));
    }

    /// Abre lo que había la última vez en esta carpeta.
    pub fn restore_session(&mut self) {
        if !self.session_owned() {
            return;
        }
        let Some(dir) = dir_for(&self.root) else { return };
        let list = std::fs::read(dir.join("session.json"));
        let never = matches!(&list, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let Some(s) = list.ok().and_then(|b| serde_json::from_slice::<Session>(&b).ok()) else {
            // La lista no se entiende (se quedó a medias) o no está: las copias
            // de lo que estaba sin guardar se apartan, que el próximo guardado
            // borraría las que no reconoce.
            let _ = crate::fsutil::keep_bad(&dir.join("session.json"));
            let n = set_aside(&dir, &[]);
            if never && n == 0 {
                return; // aquí nunca ha habido una sesión
            }
            diag::note(Area::Session, Level::Error, "No se pudo leer la sesión", &[("sin guardar", Val::N(n as u64))]);
            self.say(format!("No se pudo leer la sesión; lo que estaba sin guardar queda en {}", dir.display()), true);
            return;
        };
        self.untitled = self.untitled.max(s.untitled);
        diag::note(
            Area::Session,
            Level::Info,
            "Sesión recuperada",
            &[("pestañas", Val::N(s.docs.len() as u64)), ("sin guardar", Val::N(s.docs.iter().filter(|d| d.backup.is_some()).count() as u64))],
        );
        let mut used: Vec<String> = Vec::new();
        let mut active = None;
        for (k, sd) in s.docs.into_iter().enumerate() {
            let backup = sd.backup.as_ref().and_then(|b| std::fs::read_to_string(dir.join(b)).ok());
            let before = self.docs.len();
            match &sd.path {
                Some(p) if Path::new(p).is_file() => self.open_path(Path::new(p)),
                Some(p) if backup.is_some() => {
                    // El fichero ya no está, pero su texto sí.
                    self.new_doc();
                    let syn = &self.syn;
                    if let Some(d) = self.docs.last_mut() {
                        d.set_path(PathBuf::from(p), syn);
                    }
                }
                Some(_) => continue,
                None if backup.is_some() => {
                    self.new_doc();
                    let idx = sd.syntax.as_ref().and_then(|n| self.syn.names.iter().find(|(name, _)| name == n).map(|(_, i)| *i));
                    if let Some(d) = self.docs.last_mut() {
                        d.name = sd.name.clone();
                        if let Some(i) = idx {
                            d.syn.set_syntax(i);
                        }
                    }
                }
                None => continue,
            }
            let opened = self.docs.len() > before;
            let i = if opened { self.docs.len() - 1 } else { self.active };
            let Some(d) = self.docs.get_mut(i) else { continue };
            // Si no se abrió (sin permiso, demasiado grande), el activo es
            // otro fichero: su texto guardado no es para él.
            if !opened {
                let same = |a: &Path, b: &Path| a == b || a.canonicalize().ok().is_some_and(|ca| b.canonicalize().ok() == Some(ca));
                let hit = match (&sd.path, &d.path) {
                    (Some(p), Some(dp)) => same(Path::new(p), dp),
                    _ => false,
                };
                // (abierto dos veces, en dos ventanas, y cada una con lo suyo:
                // el segundo texto no se pone encima del primero)
                if !hit || (backup.is_some() && d.buf.dirty()) {
                    continue;
                }
            }
            if k == s.active {
                active = Some(i);
            }
            if let Some(r) = sd.remote.clone() {
                d.remote = Some(r);
                d.name = sd.name.clone();
            }
            if d.is_media() {
                continue;
            }
            if let Some(text) = backup {
                if *d.buf.rope() != text {
                    restore_text(d, &text);
                }
                used.extend(sd.backup);
                if let Some(shape) = sd.shape {
                    d.set_shape(shape);
                }
                // Si el fichero ha cambiado mientras tanto, que se pregunte antes de pisarlo.
                if d.mtime.is_some() && sd.mtime.is_some() {
                    d.mtime = sd.mtime;
                }
            }
            let pos = sd.caret.min(d.buf.len_chars());
            d.caret = pos;
            d.anchor = pos;
            d.top = sd.top;
            d.reveal = false;
            if sd.preview && !d.big() {
                if let Some(html) = d.previewable() {
                    d.preview = Some(Box::new(crate::preview::PreviewState::new(html).with_zoom(self.settings.preview_zoom)));
                }
            }
        }
        if !self.docs.is_empty() {
            self.active = active.unwrap_or(s.active).min(self.docs.len() - 1);
        }
        self.debug.breakpoints.extend(points_in((s.breakpoints, s.rules)));
        self.retest.chosen.extend(s.retest);
        self.say("", false);
        // Una copia que no se ha podido poner en su sitio no se pierde: el
        // próximo guardado borraría las que no reconoce.
        let lost = set_aside(&dir, &used);
        if lost > 0 {
            diag::note(Area::Session, Level::Error, "Quedan copias sin sitio", &[("sin guardar", Val::N(lost as u64))]);
            self.say(format!("Hay texto sin guardar que no se ha podido poner en su sitio: queda en {}", dir.display()), true);
        }
        self.session_saved = self.session_key();
    }
}

/// Aparta (con otro nombre) las copias de `dir` que no están en `used`.
fn set_aside(dir: &Path, used: &[String]) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let left = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("backup-") && !used.contains(n));
    left.filter(|n| {
        let to = crate::fsutil::unique_copy_dest(&dir.join(format!("recuperado-{n}")), false);
        std::fs::rename(dir.join(n), to).is_ok()
    })
    .count()
}

/// Pone el texto sin guardar encima del que hay en el disco, tocando solo
/// lo que cambia (así las marcas de línea dicen qué estaba sin guardar).
pub(crate) fn restore_text(d: &mut Doc, text: &str) {
    let old = d.buf.rope();
    let (n_old, n_new) = (old.len_chars(), text.chars().count());
    // Lo que tienen igual por delante y por detrás (caracteres y bytes).
    let (mut pre, mut pre_b) = (0, 0);
    for (a, b) in old.chars().zip(text.chars()) {
        if a != b {
            break;
        }
        pre += 1;
        pre_b += b.len_utf8();
    }
    let (mut suf, mut suf_b) = (0, 0);
    let rest = n_old.min(n_new) - pre;
    for (a, b) in old.chars_at(n_old).reversed().zip(text.chars().rev()).take(rest) {
        if a != b {
            break;
        }
        suf += 1;
        suf_b += b.len_utf8();
    }
    d.buf.break_group();
    d.replace_range(pre, n_old - suf, &text[pre_b..text.len() - suf_b]);
    d.buf.break_group();
}

/// Las copias grandes escritas desde otro hilo: (id, estado) ya en el disco.
static ASYNC_DONE: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());
/// La última copia escrita de cada fichero (por su número de turno).
static WRITTEN: std::sync::Mutex<Vec<(std::path::PathBuf, u64)>> = std::sync::Mutex::new(Vec::new());
static TICKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn async_done(state: (u64, u64)) -> bool {
    ASYNC_DONE.lock().unwrap_or_else(|e| e.into_inner()).contains(&state)
}

fn next_ticket() -> u64 {
    TICKET.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// Si la copia que ya hay vale mientras no se escribe otra: la ha escrito este
/// proceso (los números se repiten de una sesión a otra: podría ser de otro
/// documento) y no es anterior a lo último guardado en el fichero.
fn backup_serves(file: &std::path::Path, saved: Option<std::time::SystemTime>) -> bool {
    let ours = WRITTEN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(f, _)| f == file);
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    ours && at.is_some_and(|at| saved.is_none_or(|s| at > s))
}

fn write_rope(file: &std::path::Path, text: &ropey::Rope) -> std::io::Result<()> {
    Ok(crate::fsutil::save_file(file, &mut |w| crate::textio::write(text, &Default::default(), w))?)
}

/// Escribe una copia de seguridad, de una en una y sin que una más vieja
/// (de un hilo que se ha retrasado) pise a una más nueva.
fn write_backup(file: &std::path::Path, text: &ropey::Rope, ticket: u64) -> std::io::Result<()> {
    let mut w = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if w.iter().any(|(f, t)| f == file && *t > ticket) {
        return Ok(()); // ya hay una más nueva
    }
    write_rope(file, text)?;
    w.retain(|(f, _)| f != file);
    w.push((file.to_path_buf(), ticket));
    Ok(())
}

#[cfg(test)]
mod big_tests {
    use super::*;

    #[test]
    fn una_copia_ajena_o_vieja_no_vale() {
        let dir = std::env::temp_dir().join(format!("cid-copias-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("backup-2.txt");
        std::fs::write(&f, "de otra sesión").unwrap();
        assert!(!backup_serves(&f, None));
        write_backup(&f, &ropey::Rope::from_str("mío"), next_ticket()).unwrap();
        let at = std::fs::metadata(&f).unwrap().modified().unwrap();
        let sec = std::time::Duration::from_secs(1);
        assert!(backup_serves(&f, None) && backup_serves(&f, Some(at - sec)));
        // Se guardó el fichero después: la copia ya es más vieja.
        assert!(!backup_serves(&f, Some(at + sec)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restaurar_toca_solo_lo_que_cambia() {
        let syn = crate::syntax::Syntaxes::new();
        for (a, b) in [("uno\ndos ñ 👍\ntres", "uno\nDOS ñ é 👍\ntres"), ("aaa", "aa"), ("aa", "aaaa"), ("", "x"), ("ñ", ""), ("igual", "igual")] {
            let mut d = Doc::from_text(1, a, None, "a.txt".into(), &syn);
            restore_text(&mut d, b);
            assert_eq!(d.buf.text(), b);
            while d.buf.can_undo() {
                d.undo();
            }
            assert_eq!(d.buf.text(), a);
        }
    }
}

/// Recuperar la sesión con ediciones al azar, cierres de golpe y copias rotas.
#[cfg(test)]
mod recover {
    use super::*;
    use crate::fuzz::{rounds, text, Rng};

    fn window(ctx: &egui::Context, root: &Path) -> App {
        let mut app = App::new_window(ctx, root.to_path_buf(), 1);
        // Como la ventana principal, que es la que lleva la sesión.
        app.secondary = false;
        app.settings.restore_session = true;
        app
    }

    /// Un documento de la prueba: todos los textos por los que ha pasado y
    /// desde cuál se da por guardado; y cómo estaba la última vez.
    struct Past {
        name: String,
        texts: Vec<String>,
        safe: usize,
        last: (usize, bool, crate::textio::Shape),
    }

    impl Past {
        fn new(d: &Doc) -> Self {
            Past { name: d.name.clone(), texts: vec![d.buf.text()], safe: 0, last: Self::look(d) }
        }
        fn look(d: &Doc) -> (usize, bool, crate::textio::Shape) {
            (d.caret, d.path.is_some() && d.buf.dirty(), d.shape())
        }
        fn see(&mut self, d: &Doc) {
            self.texts.push(d.buf.text());
            self.last = Self::look(d);
        }
        fn saved(&mut self) {
            self.safe = self.texts.len() - 1;
        }
    }

    fn edit(r: &mut Rng, d: &mut Doc) {
        match r.below(16) {
            0..=5 => d.type_text(r.pick::<&str>(&["a", "b", "ñ", "日", " ", "👍"])),
            6 | 7 => d.backspace(false),
            8 => d.insert_text(&text(r, 5)),
            9 => d.undo(),
            10 => d.redo(),
            11 => d.set_shape(crate::textio::Shape { crlf: r.chance(50), bom: r.chance(50), ..Default::default() }),
            12 => {
                if let Some(p) = d.path.clone() {
                    d.save_to(&p).unwrap();
                }
            }
            _ => d.set_caret(r.below(d.buf.len_chars() + 1), false),
        }
        // (un «sin título» vacío no se guarda: que tenga algo)
        if d.path.is_none() && d.buf.len_chars() == 0 {
            d.type_text("x");
        }
    }

    /// Lo que hay en otra ventana, que va en la sesión de la principal.
    fn guests(app: &mut App, other: &App) {
        app.guests = other.docs.iter().filter_map(|d| Guest::of(7, d, &other.syn)).collect();
    }

    #[test]
    fn tras_un_cierre_de_golpe() {
        let ctx = egui::Context::default();
        let base = std::env::temp_dir().join(format!("cid-golpe-{}", std::process::id()));
        for seed in 0..rounds() / 5 {
            let mut r = Rng::new(seed);
            let root = base.join(seed.to_string());
            std::fs::create_dir_all(&root).unwrap();
            let mut app = window(&ctx, &root);
            let mut other = App::new_window(&ctx, root.clone(), 7);
            other.untitled = 100;
            let mut past: Vec<Past> = Vec::new();
            for k in 0..2 + r.below(4) {
                // La primera, aquí; las demás, a veces, en la otra ventana.
                let w = if k > 0 && r.chance(30) { &mut other } else { &mut app };
                if r.chance(50) {
                    let p = root.join(format!("f{k}.txt"));
                    std::fs::write(&p, text(&mut r, 20)).unwrap();
                    w.open_path(&p);
                } else {
                    w.new_doc();
                    w.docs.last_mut().unwrap().insert_text("x");
                }
                past.push(Past::new(w.docs.last().unwrap()));
            }
            // Una pestaña vacía por el medio: no se guarda, pero cuenta al contar.
            if r.chance(30) {
                app.new_doc();
                let d = app.docs.pop().unwrap();
                app.docs.insert(r.below(app.docs.len() + 1), d);
            }
            guests(&mut app, &other);
            app.save_session(true);
            // Unas cuantas vidas: cada una acaba saliendo bien o de golpe.
            for life in 0..1 + r.below(3) {
                let clean = r.chance(50);
                for _ in 0..r.below(60) {
                    let w = if !other.docs.is_empty() && r.chance(30) { &mut other } else { &mut app };
                    let i = r.below(w.docs.len());
                    w.active = i;
                    let d = &mut w.docs[i];
                    let Some(p) = past.iter_mut().find(|p| p.name == d.name) else { continue };
                    edit(&mut r, d);
                    p.see(d);
                    guests(&mut app, &other);
                    if r.chance(15) {
                        let whole = !r.chance(20);
                        if !whole {
                            crate::fsutil::WRITES_LEFT.set(r.below(4));
                        }
                        let done = app.save_session(false);
                        crate::fsutil::WRITES_LEFT.set(usize::MAX);
                        assert!(done || !whole);
                        if done {
                            past.iter_mut().for_each(Past::saved);
                        }
                    }
                }
                let front = app.docs[app.active].name.clone();
                if clean {
                    assert!(app.save_session(true));
                    past.iter_mut().for_each(Past::saved);
                } else if r.chance(50) {
                    crate::fsutil::WRITES_LEFT.set(r.below(4));
                    app.save_session(true);
                    crate::fsutil::WRITES_LEFT.set(usize::MAX);
                }
                app = window(&ctx, &root);
                other.docs.clear(); // (lo suyo vuelve en la principal)
                app.restore_session();
                // (de golpe puede quedar una copia más nueva que la lista: se dice)
                assert!(!clean || !app.note_bad, "semilla {seed}, vida {life}: {}", app.note);
                for p in &mut past {
                    let who = format!("semilla {seed}, vida {life}, {} (salida {})", p.name, if clean { "normal" } else { "de golpe" });
                    let Some(d) = app.docs.iter().find(|d| d.name == p.name) else { panic!("{who}: no está") };
                    let now = d.buf.text();
                    assert!(p.texts[p.safe..].contains(&now), "{who}: {now:?} no es de los últimos: {:?}", &p.texts[p.safe..]);
                    assert!(d.caret <= d.buf.len_chars() && d.anchor == d.caret);
                    let was = p.last;
                    if clean {
                        assert_eq!(d.caret, was.0, "{who}: el cursor");
                        assert!(!was.1 || d.shape() == was.2, "{who}: cómo se guarda");
                    }
                    // Lo que vuelve como guardado es lo que hay en el disco.
                    if let Some(f) = d.path.as_ref().filter(|_| !d.buf.dirty()) {
                        let disk = Doc::open(0, f, &app.syn).unwrap();
                        assert_eq!((disk.buf.text(), disk.shape()), (now.clone(), d.shape()), "{who}: no dice que esté sin guardar");
                    }
                    d.buf.check();
                    *p = Past::new(d);
                }
                if clean && past.iter().any(|p| p.name == front) {
                    assert_eq!(app.docs[app.active].name, front, "semilla {seed}, vida {life}: la pestaña de delante");
                }
            }
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// La lista o las copias se han estropeado: Cid arranca, y ningún texto
    /// sin guardar que siguiera entero desaparece, tampoco al guardar después.
    #[test]
    fn con_los_ficheros_estropeados() {
        let ctx = egui::Context::default();
        let base = std::env::temp_dir().join(format!("cid-rotas-{}", std::process::id()));
        for seed in 0..rounds() / 5 {
            let mut r = Rng::new(seed);
            let root = base.join(seed.to_string());
            std::fs::create_dir_all(&root).unwrap();
            let mut app = window(&ctx, &root);
            for k in 0..1 + r.below(4) {
                let p = root.join(format!("f{k}.txt"));
                std::fs::write(&p, "en el disco").unwrap();
                app.open_path(&p);
                app.docs[k].insert_text(&format!("mío {k} {}", text(&mut r, 10)));
            }
            assert!(app.save_session(true));
            let dir = dir_for(&app.root).unwrap();
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| !p.ends_with("lock")).collect();
            files.sort();
            // Se estropea uno: cortado, con un byte cambiado, borrado o ilegible.
            let bad = r.pick(&files).clone();
            let mut bytes = std::fs::read(&bad).unwrap();
            let at = r.below(bytes.len());
            match r.below(4) {
                0 => bytes.truncate(at),
                1 => bytes[at] = r.next() as u8,
                2 => bytes = vec![0xFF, 0xFE, 0x00],
                _ => {}
            }
            if r.chance(20) {
                std::fs::remove_file(&bad).unwrap();
            } else {
                std::fs::write(&bad, &bytes).unwrap();
            }
            // Y a veces uno de los documentos ya no se puede abrir como texto.
            if r.chance(20) {
                std::fs::write(root.join("f0.txt"), [0u8, 1, 2]).unwrap();
            }
            let good: Vec<String> =
                files.iter().filter(|f| **f != bad && f.to_string_lossy().contains("backup-")).map(|f| std::fs::read_to_string(f).unwrap()).collect();
            let mut app = window(&ctx, &root);
            app.restore_session();
            for again in [false, true] {
                if again {
                    assert!(app.save_session(true));
                }
                let kept: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
                for g in &good {
                    assert!(
                        kept.contains(g) || app.docs.iter().any(|d| d.buf.text() == *g),
                        "semilla {seed} (guardado: {again}): falta {g:?}; estropeado {} → {:?}",
                        bad.display(),
                        String::from_utf8_lossy(&bytes)
                    );
                }
            }
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn si_el_fichero_ha_cambiado_mientras_tanto_se_pregunta() {
        let ctx = egui::Context::default();
        let root = std::env::temp_dir().join(format!("cid-mientras-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let p = root.join("a.txt");
        std::fs::write(&p, "uno").unwrap();
        let mut app = window(&ctx, &root);
        app.open_path(&p);
        app.docs[0].insert_text("mío ");
        app.save_session(true);
        for changed in [false, true] {
            if changed {
                std::fs::write(&p, "de otro").unwrap();
                let at = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
                std::fs::File::options().write(true).open(&p).unwrap().set_modified(at).unwrap();
            }
            let mut app = window(&ctx, &root);
            app.restore_session();
            assert_eq!(app.docs[0].buf.text(), "mío uno");
            app.files_tick(&ctx);
            assert_eq!(app.dialog.is_some(), changed);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
