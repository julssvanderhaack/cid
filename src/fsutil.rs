//! Escribir ficheros sin dejarlos a medias.

use std::io::{Seek, Write};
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
fn write_in_place(path: &Path, body: Body) -> std::io::Result<()> {
    let old = std::fs::read(path).ok();
    let res = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
        put(&mut f, body)?;
        let end = f.stream_position()?;
        f.set_len(end)?;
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
    write_atomic_with(path, &mut |w| w.write_all(bytes))
}

/// Lo que escribe el contenido, por trozos.
type Body<'a> = &'a mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>;

fn put(f: &mut std::fs::File, body: Body) -> std::io::Result<()> {
    let mut w = std::io::BufWriter::with_capacity(256 << 10, f);
    body(&mut w)?;
    w.flush()
}

/// Como `write_atomic`, con el contenido por trozos: no hace falta tenerlo
/// entero en memoria.
pub fn write_atomic_with(path: &Path, body: Body) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return write_in_place(path, body);
    };
    if in_place(&target) {
        return write_in_place(&target, body);
    }
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    // Uno distinto por escritura: también se escribe desde otros hilos.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.cid-{}-{n}.tmp", name.to_string_lossy(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) else {
        return write_in_place(&target, body);
    };
    let res = (|| {
        put(&mut f, body)?;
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

/// Copia un fichero, una carpeta (con todo lo que tiene) o un enlace.
pub fn copy_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return copy_link(src, dst);
    }
    if meta.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_path(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = std::fs::set_permissions(dst, meta.permissions());
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

#[cfg(unix)]
fn copy_link(src: &Path, dst: &Path) -> std::io::Result<()> {
    let target = std::fs::read_link(src)?;
    std::os::unix::fs::symlink(target, dst)
}

#[cfg(not(unix))]
fn copy_link(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        // Sin enlaces simbólicos portables: copiar el contenido.
        let meta = std::fs::metadata(src)?;
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_path(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = std::fs::set_permissions(dst, meta.permissions());
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Borra un fichero o una carpeta (sin seguir un enlace simbólico).
pub fn remove_path(path: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// Mueve un fichero o una carpeta; si es otro sistema de ficheros, copia y borra.
pub fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            copy_path(src, dst)?;
            if let Err(rm) = remove_path(src) {
                let _ = remove_path(dst);
                return Err(rm);
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// Un nombre libre para copiar en `dest`: `a.txt` → `a (copia).txt`,
/// `a (copia 2).txt`… si ya existe.
pub fn unique_copy_dest(dest: &Path, is_dir: bool) -> PathBuf {
    if !dest.exists() {
        return dest.to_path_buf();
    }
    let Some(parent) = dest.parent() else { return dest.to_path_buf() };
    let Some(name) = dest.file_name().map(|n| n.to_string_lossy().into_owned()) else { return dest.to_path_buf() };
    let (stem, ext) = if is_dir {
        (name, String::new())
    } else {
        match dest.extension() {
            Some(e) => (
                dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone()),
                format!(".{}", e.to_string_lossy()),
            ),
            None => (name, String::new()),
        }
    };
    for n in 1u32.. {
        let label = if n == 1 { format!("{stem} (copia){ext}") } else { format!("{stem} (copia {n}){ext}") };
        let cand = parent.join(label);
        if !cand.exists() {
            return cand;
        }
    }
    dest.to_path_buf()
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

    #[test]
    fn copies_moves_and_renames_copies() {
        let d = tmp_dir("copy");
        let src = d.join("origen");
        let sub = src.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(src.join("a.txt"), "hola").unwrap();
        std::fs::write(sub.join("b.txt"), "mundo").unwrap();
        let dst = d.join("destino");
        std::fs::create_dir(&dst).unwrap();
        let copied = unique_copy_dest(&dst.join("origen"), true);
        assert_eq!(copied, dst.join("origen"));
        copy_path(&src, &copied).unwrap();
        assert_eq!(std::fs::read(copied.join("a.txt")).unwrap(), b"hola");
        assert_eq!(std::fs::read(copied.join("sub/b.txt")).unwrap(), b"mundo");
        // Copiar otra vez en la misma carpeta no pisa la anterior.
        assert_eq!(unique_copy_dest(&copied, true), dst.join("origen (copia)"));
        let f = d.join("x.txt");
        std::fs::write(&f, "x").unwrap();
        assert_eq!(unique_copy_dest(&f, false), d.join("x (copia).txt"));
        std::fs::write(d.join("x (copia).txt"), "y").unwrap();
        assert_eq!(unique_copy_dest(&f, false), d.join("x (copia 2).txt"));
        // Mover.
        let moved = d.join("movido.txt");
        move_path(&f, &moved).unwrap();
        assert!(!f.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"x");
        remove_path(&moved).unwrap();
        remove_path(&d.join("destino")).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }
}
