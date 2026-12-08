//! El historial local: una copia de cada fichero cada vez que se guarda, para
//! poder volver a como estaba hace una hora aunque no haya git. Va en
//! `~/.local/state/cid/historial/<nombre>-<suma de la ruta>/`, una copia por
//! guardado (sin repetir la última), hasta 50 por fichero y 30 días.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const KEEP: usize = 50;
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const MAX_SIZE: usize = 4 << 20;

fn base() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("cid").join("historial"))
}

/// La carpeta de las copias de un fichero.
fn dir_for(path: &Path) -> Option<PathBuf> {
    dir_in(&base()?, path)
}

fn dir_in(base: &Path, path: &Path) -> Option<PathBuf> {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let name: String = path.file_name()?.to_string_lossy().chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')).take(40).collect();
    Some(base.join(format!("{name}-{h:016x}")))
}

/// Las copias de un fichero, de la más nueva a la más vieja: (copia, cuándo, tamaño).
pub fn versions(path: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    dir_for(path).map(|d| list(&d)).unwrap_or_default()
}

fn list(dir: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<(PathBuf, SystemTime, u64)> = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((e.path(), m.modified().ok()?, m.len()))
        })
        .collect();
    // El nombre lleva los milisegundos: ordena aunque dos tengan la misma fecha.
    v.sort_by(|a, b| b.0.file_name().cmp(&a.0.file_name()));
    v
}

/// Guarda una copia de lo que se acaba de guardar (en otro hilo).
pub fn record(path: &Path, text: String) {
    if text.len() > MAX_SIZE {
        return;
    }
    let Some(dir) = dir_for(path) else { return };
    let path = path.to_path_buf();
    std::thread::spawn(move || save_copy(&dir, &path, &text));
}

fn save_copy(dir: &Path, path: &Path, text: &str) {
    {
        let old = list(dir);
        if old.first().is_some_and(|(p, ..)| std::fs::read(p).is_ok_and(|b| b == text.as_bytes())) {
            return; // igual que la última
        }
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let _ = std::fs::write(dir.join("ruta"), path.to_string_lossy().as_bytes());
        let ms = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = crate::fsutil::write_atomic(&dir.join(format!("{ms:015}.txt")), text.as_bytes());
        // Las que sobran: más allá de las 50, o de hace más de 30 días.
        let now = SystemTime::now();
        for (i, (p, when, _)) in old.iter().enumerate() {
            if i + 1 >= KEEP || now.duration_since(*when).is_ok_and(|d| d > MAX_AGE) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// «hace 5 min», «hace 2 h», «hace 3 días».
pub fn ago(when: SystemTime) -> String {
    let s = SystemTime::now().duration_since(when).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => tr("hace un momento").into_owned(),
        60..=3599 => tr("hace {} min").replace("{}", &(s / 60).to_string()),
        3600..=86399 => tr("hace {} h").replace("{}", &(s / 3600).to_string()),
        _ => tr("hace {} días").replace("{}", &(s / 86400).to_string()),
    }
}

/// La hora local de una fecha («14:32», o «3/12 14:32» si no es de hoy).
#[cfg(unix)]
pub fn clock(when: SystemTime) -> String {
    let local = |t: SystemTime| {
        let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&secs, &mut tm) };
        tm
    };
    let (t, now) = (local(when), local(SystemTime::now()));
    if (t.tm_year, t.tm_yday) == (now.tm_year, now.tm_yday) {
        format!("{:02}:{:02}", t.tm_hour, t.tm_min)
    } else {
        format!("{}/{} {:02}:{:02}", t.tm_mday, t.tm_mon + 1, t.tm_hour, t.tm_min)
    }
}

#[cfg(not(unix))]
pub fn clock(_: SystemTime) -> String {
    String::new()
}

fn size(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

impl App {
    /// Las versiones guardadas del fichero activo, para elegir una.
    pub fn local_history(&mut self) {
        let Some(path) = self.doc().and_then(|d| d.path.clone()) else { return };
        let vs = versions(&path);
        if vs.is_empty() {
            self.say(tr("Aún no hay copias de este fichero: se hace una cada vez que se guarda"), false);
            return;
        }
        let items = vs.into_iter().map(|(p, when, len)| (format!("{}\t{} · {}", ago(when), clock(when), size(len)), Action::HistoryPick(p))).collect();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&format!("{} · {name}", tr("Historial local")), items));
    }

    /// Una versión elegida: compararla con lo de ahora o volver a ella.
    pub fn history_pick(&mut self, copy: PathBuf) {
        let when = std::fs::metadata(&copy).and_then(|m| m.modified()).map(ago).unwrap_or_default();
        self.dialog = Some(crate::dialogs::Dialog::confirm(
            format!("{} ({when})", tr("La versión guardada")),
            vec![
                (tr("Comparar con lo de ahora").into_owned(), Action::HistoryCompare(copy.clone()), false),
                (tr("Volver a ella").into_owned(), Action::HistoryRestore(copy), true),
            ],
        ));
    }

    pub fn history_compare(&mut self, copy: &Path) {
        let Some(d) = self.doc() else { return };
        let now = d.buf.text();
        let name = d.name.clone();
        let Ok(old) = std::fs::read_to_string(copy) else { return };
        let when = std::fs::metadata(copy).and_then(|m| m.modified()).map(ago).unwrap_or_default();
        self.open_diff(&format!("{name} ({when})"), &old, &format!("{name} ({})", tr("ahora")), &now);
    }

    /// Pone el texto de la copia en el documento (se puede deshacer; no se guarda solo).
    pub fn history_restore(&mut self, copy: &Path) {
        let Ok(old) = std::fs::read_to_string(copy) else { return };
        let Some(d) = self.docs.get_mut(self.active) else { return };
        crate::session::restore_text(d, &old);
        self.say(tr("Vuelto a la versión guardada; Ctrl+Z lo deshace"), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_one_copy_per_change() {
        let tmp = std::env::temp_dir().join(format!("cid-hist-{}", std::process::id()));
        let f = tmp.join("a.txt");
        let dir = dir_in(&tmp, &f).unwrap();
        save_copy(&dir, &f, "uno");
        std::thread::sleep(Duration::from_millis(5));
        save_copy(&dir, &f, "uno"); // igual: no se copia
        std::thread::sleep(Duration::from_millis(5));
        save_copy(&dir, &f, "dos");
        let v = list(&dir);
        assert_eq!(v.len(), 2);
        assert_eq!(std::fs::read_to_string(&v[0].0).unwrap(), "dos");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
