//! Escribir ficheros sin dejarlos a medias.

use std::io::Write;
use std::path::{Path, PathBuf};

/// La carpeta personal: `HOME` y, en Windows, `USERPROFILE`.
pub fn home() -> Option<std::ffi::OsString> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).or_else(|| std::env::var_os("USERPROFILE"))
}

/// La carpeta personal como texto.
pub fn home_var() -> Result<String, std::env::VarError> {
    std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
}

/// Si hay un programa con ese nombre en el PATH (en Windows, también con .exe, .cmd o .bat).
pub fn have(tool: &str) -> bool {
    crate::sys::have(tool)
}

/// Una orden de shell: `sh -c` (en Windows, `cmd /C`).
pub fn shell(cmd: &str) -> std::process::Command {
    crate::sys::shell(cmd)
}

/// Si conviene escribir encima en vez de sustituir: con enlaces duros o con
/// otro dueño, sustituirlo rompería los enlaces o cambiaría el dueño.
#[cfg(unix)]
fn in_place(target: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(target) else { return false };
    if meta.nlink() > 1 || !meta.is_file() {
        return true;
    }
    // El dueño de lo que creamos: el del proceso (se mira con un fichero propio).
    std::fs::metadata("/proc/self").map(|me| me.uid() != meta.uid()).unwrap_or(false)
}

#[cfg(not(unix))]
fn in_place(_target: &Path) -> bool {
    false
}

/// Escribe encima del fichero (cuando no se puede con un temporal): sin
/// vaciarlo antes, y si algo falla a medias (disco lleno…) vuelve a poner lo
/// que había. (`fs::write` lo vaciaba primero: un fallo lo dejaba a medias.)
fn write_in_place(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let old = std::fs::read(path).ok();
    let res = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
        f.write_all(bytes)?;
        f.set_len(bytes.len() as u64)?;
        f.sync_all()
    })();
    if res.is_err() {
        if let Some(old) = old {
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
                let _ = f.write_all(&old);
                let _ = f.set_len(old.len() as u64);
                let _ = f.sync_all();
            }
        }
    }
    res
}

/// Escribe `bytes` en `path` de forma que, si algo falla a medias (disco
/// lleno, corte de luz, cierre del programa), quede el contenido de antes:
/// primero a un temporal en la misma carpeta y luego `rename`. Conserva los
/// permisos y sigue los enlaces simbólicos. Si no se puede crear el temporal
/// (carpeta sin permiso de escritura), escribe encima como antes.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return write_in_place(path, bytes);
    };
    if in_place(&target) {
        return write_in_place(&target, bytes);
    }
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    // Uno distinto por escritura: también se escribe desde otros hilos.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.cid-{}-{n}.tmp", name.to_string_lossy(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) else {
        return write_in_place(&target, bytes);
    };
    let res = (|| {
        f.write_all(bytes)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            let _ = f.set_permissions(meta.permissions());
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Aparta un fichero que no se ha podido leer (`x.toml` → `x.toml.bad`), para
/// que lo que se guarde después no se lo lleve por delante.
pub fn keep_bad(path: &Path) -> Option<PathBuf> {
    let mut name = path.file_name()?.to_os_string();
    name.push(".bad");
    let bad = path.with_file_name(name);
    std::fs::copy(path, &bad).ok().map(|_| bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cid-fsutil-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writes_and_replaces() {
        let d = tmp_dir("w");
        let f = d.join("a.txt");
        write_atomic(&f, b"uno").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"uno");
        write_atomic(&f, b"dos").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"dos");
        // No deja temporales.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_mode_and_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp_dir("m");
        let f = d.join("run.sh");
        std::fs::write(&f, "a").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o750)).unwrap();
        let link = d.join("link.sh");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        write_atomic(&link, b"b").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&f).unwrap(), b"b");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o750);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_stay_linked() {
        let d = tmp_dir("h");
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::write(&a, "1").unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        write_atomic(&a, b"2").unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"2");
        let _ = std::fs::remove_dir_all(&d);
    }
}
