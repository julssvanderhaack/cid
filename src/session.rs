//! La sesión de cada carpeta, como Notepad++: al salir (y cada pocos
//! segundos) se apunta qué ficheros hay abiertos y por dónde iba cada uno, y
//! el texto de los que tienen cambios sin guardar se copia aparte. Al volver
//! a abrir la carpeta está todo como se dejó, sin haber preguntado nada.
//! Vive en ~/.local/state/cid/sessions/<carpeta>/.

use crate::app::App;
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
}

#[derive(Serialize, Deserialize, Default)]
struct Session {
    docs: Vec<SDoc>,
    active: usize,
    untitled: usize,
    /// Los puntos de parada: fichero → líneas.
    #[serde(default)]
    breakpoints: std::collections::BTreeMap<String, Vec<usize>>,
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
            for b in p.to_string_lossy().bytes().chain(lines.iter().flat_map(|l| l.to_le_bytes())) {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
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
        let mut s = Session { active: self.active, untitled: self.untitled, ..Default::default() };
        s.breakpoints = self.debug.breakpoints.iter().map(|(p, l)| (p.to_string_lossy().into_owned(), l.iter().copied().collect())).collect();
        for d in &self.docs {
            if d.diff.is_some() || d.temp {
                continue; // una comparación o una vista de git no se guardan
            }
            let dirty = !d.is_media() && (d.buf.dirty() || (d.path.is_none() && d.buf.len_chars() > 0));
            let backup = if dirty {
                let name = format!("backup-{}.txt", d.id);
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
                        std::thread::spawn(move || {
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
                    let name = format!("backup-w{}-{}.txt", g.win, g.id);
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
            self.save_session(false);
        }
        self.ctx.request_repaint_after(std::time::Duration::from_secs(5));
    }

    /// Abre lo que había la última vez en esta carpeta.
    pub fn restore_session(&mut self) {
        if !self.session_owned() {
            return;
        }
        let Some(dir) = dir_for(&self.root) else { return };
        let Ok(json) = std::fs::read_to_string(dir.join("session.json")) else { return };
        let Ok(s) = serde_json::from_str::<Session>(&json) else {
            // La lista no se entiende (se quedó a medias): las copias de lo
            // que estaba sin guardar se apartan, que el próximo guardado
            // borraría las que no reconoce.
            let _ = crate::fsutil::keep_bad(&dir.join("session.json"));
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with("backup-") {
                        let _ = std::fs::rename(e.path(), dir.join(format!("recuperado-{n}")));
                    }
                }
            }
            self.say(format!("No se pudo leer la sesión; lo que estaba sin guardar queda en {}", dir.display()), true);
            return;
        };
        self.untitled = self.untitled.max(s.untitled);
        for sd in s.docs {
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
                if !hit {
                    continue;
                }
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
            self.active = s.active.min(self.docs.len() - 1);
        }
        for (p, lines) in s.breakpoints {
            if !lines.is_empty() {
                self.debug.breakpoints.insert(PathBuf::from(p), lines.into_iter().collect());
            }
        }
        self.say("", false);
        self.session_saved = self.session_key();
    }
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
    crate::fsutil::write_atomic_with(file, &mut |w| crate::textio::write(text, &Default::default(), w))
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
