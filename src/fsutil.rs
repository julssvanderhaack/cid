//! Escribir ficheros sin dejarlos a medias.

use crate::fault::{Kept, SaveError, SaveOp};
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
fn write_in_place(path: &Path, body: Body) -> Result<(), SaveError> {
    let new = !path.exists();
    let old = std::fs::read(path).ok();
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path).map_err(|e| SaveError::io(SaveOp::Open, e, Kept::Old))?;
    let res = put(&mut f, body).and_then(|_| f.stream_position()).and_then(|end| f.set_len(end)).and_then(|_| f.sync_all());
    drop(f);
    let Err(e) = res else { return Ok(()) };
    let kept = match old {
        // No estaba: que no quede uno a medias.
        None if new && std::fs::remove_file(path).is_ok() => Kept::Old,
        None => Kept::Broken,
        Some(old) => put_back(path, &old, |p, b| {
            let mut f = std::fs::OpenOptions::new().write(true).open(p)?;
            f.write_all(b)?;
            f.set_len(b.len() as u64)?;
            f.sync_all()
        }),
    };
    Err(SaveError::io(SaveOp::Overwrite, e, kept))
}

/// Vuelve a poner lo que tenía un fichero que se ha quedado a medias; si ni
/// eso se puede, deja lo que tenía en una copia aparte.
fn put_back(path: &Path, old: &[u8], write: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>) -> Kept {
    if write(path, old).is_ok() {
        return Kept::Restored;
    }
    crate::fault::rescue(path, old).map_or(Kept::Broken, Kept::Rescued)
}

/// Escribe `bytes` en `path` de forma que, si algo falla a medias (disco
/// lleno, corte de luz, cierre del programa), quede el contenido de antes:
/// primero a un temporal en la misma carpeta y luego `rename`. Conserva los
/// permisos y sigue los enlaces simbólicos. Si no se puede crear el temporal
/// (carpeta sin permiso de escritura), escribe encima como antes.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    Ok(save_file(path, &mut |w| w.write_all(bytes))?)
}

/// Lo que escribe el contenido, por trozos.
type Body<'a> = &'a mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>;

fn put(f: &mut std::fs::File, body: Body) -> std::io::Result<()> {
    let mut w = std::io::BufWriter::with_capacity(256 << 10, f);
    body(&mut w)?;
    w.flush()
}

#[cfg(test)]
thread_local! {
    /// En las pruebas: cuántos ficheros más se escriben en este hilo antes de
    /// que todo falle, como si el programa se parara ahí.
    pub static WRITES_LEFT: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Como `write_atomic`, con el contenido por trozos (no hace falta tenerlo
/// entero en memoria) y, si falla, diciendo en qué paso y qué ha quedado.
pub fn save_file(path: &Path, body: Body) -> Result<(), SaveError> {
    #[cfg(test)]
    if WRITES_LEFT.replace(WRITES_LEFT.get().saturating_sub(1)) == 0 {
        return Err(SaveError::io(SaveOp::Write, std::io::ErrorKind::StorageFull.into(), Kept::Old));
    }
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
    let step = |op: SaveOp| move |e| SaveError::io(op, e, Kept::Old);
    let res = (|| {
        put(&mut f, body).map_err(step(SaveOp::Write))?;
        if let Ok(meta) = std::fs::metadata(&target) {
            let _ = f.set_permissions(meta.permissions());
        }
        f.sync_all().map_err(step(SaveOp::Flush))?;
        drop(f);
        std::fs::rename(&tmp, &target).map_err(step(SaveOp::Replace))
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
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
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
            Some(e) => (dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone()), format!(".{}", e.to_string_lossy())),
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
    use crate::fault::SaveWhy;

    /// Escribe `half` y luego falla, como un disco que se llena.
    fn full<'a>(half: &'a [u8]) -> impl FnMut(&mut dyn Write) -> std::io::Result<()> + 'a {
        move |w| {
            w.write_all(half)?;
            w.flush()?;
            Err(std::io::ErrorKind::StorageFull.into())
        }
    }

    #[test]
    fn si_se_llena_el_disco_queda_lo_de_antes() {
        let d = tmp_dir("lleno");
        let f = d.join("a.txt");
        std::fs::write(&f, "lo de antes, entero").unwrap();
        // Con un temporal al lado: el fichero ni se toca, y no queda el temporal.
        let e = save_file(&f, &mut full(b"nuevo")).unwrap_err();
        assert!(e.op == SaveOp::Write && e.kept == Kept::Old && matches!(&e.why, SaveWhy::Io(e) if e.kind() == std::io::ErrorKind::StorageFull), "{e:?}");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "lo de antes, entero");
        // Escribiendo encima (tiene otro enlace): se vuelve a poner.
        std::fs::hard_link(&f, d.join("otro enlace")).unwrap();
        let e = write_in_place(&f, &mut full(b"nuevo")).unwrap_err();
        assert!(e.op == SaveOp::Overwrite && e.kept == Kept::Restored, "{e:?}");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "lo de antes, entero");
        // Uno que no existía no se queda a medias.
        let e = write_in_place(&d.join("nuevo.txt"), &mut full(b"medio")).unwrap_err();
        assert!(e.kept == Kept::Old && !d.join("nuevo.txt").exists(), "{e:?}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Falla en un punto cualquiera, sea como sea el fichero: queda lo de antes
    /// o lo nuevo, entero y nunca una mezcla, y el error dice la verdad.
    #[test]
    fn falle_donde_falle_queda_entero() {
        use crate::fuzz::{rounds, Rng};
        let d = tmp_dir("azar");
        for seed in 0..rounds() {
            let mut r = Rng::new(seed);
            let dir = d.join(seed.to_string());
            std::fs::create_dir(&dir).unwrap();
            let f = dir.join("a.txt");
            let bytes = |r: &mut Rng, c: u8| {
                // (a veces, más de lo que se junta antes de escribir)
                let max = if r.chance(10) { 700 << 10 } else { 2000 };
                vec![c; r.below(max)]
            };
            let old = r.chance(80).then(|| bytes(&mut r, b'v'));
            if let Some(b) = &old {
                std::fs::write(&f, b).unwrap();
            }
            let mut through = f.clone();
            match r.below(4) {
                0 if old.is_some() => std::fs::hard_link(&f, dir.join("otro enlace")).unwrap(),
                #[cfg(unix)]
                1 if old.is_some() => {
                    through = dir.join("enlace");
                    std::os::unix::fs::symlink(&f, &through).unwrap();
                }
                #[cfg(unix)]
                2 => {
                    // En una carpeta en la que no se puede crear nada.
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
                }
                _ => {}
            }
            let names = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name()).collect::<std::collections::BTreeSet<_>>();
            let before = names(&dir);
            let new = bytes(&mut r, b'n');
            let stop = r.chance(70).then(|| r.below(new.len() + 1));
            let piece = 1 + r.below(100 << 10);
            let res = save_file(&through, &mut |w| {
                for c in new[..stop.unwrap_or(new.len())].chunks(piece) {
                    w.write_all(c)?;
                }
                if stop.is_some() {
                    Err(std::io::ErrorKind::StorageFull.into())
                } else {
                    Ok(())
                }
            });
            let now = std::fs::read(&f).ok();
            let who = format!("semilla {seed}, se para en {stop:?} de {}: {res:?}", new.len());
            match &res {
                Ok(()) => assert!(stop.is_none() && now.as_ref() == Some(&new), "{who}"),
                Err(e) => {
                    assert!(now == old, "{who}: queda {:?} bytes de {:?}", now.map(|b| b.len()), old.map(|b| b.len()));
                    assert!(matches!(e.kept, Kept::Old | Kept::Restored), "{who}");
                }
            }
            // Ni un temporal, ni un fichero que no estaba (salvo el nuevo).
            let mut expected = before;
            if res.is_ok() {
                expected.insert(f.file_name().unwrap().into());
            }
            assert_eq!(names(&dir), expected, "{who}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Ni siquiera se puede volver a poner lo que había: queda una copia, y se dice dónde.
    #[test]
    fn lo_que_no_se_repone_se_rescata() {
        let kept = put_back(Path::new("/x/informe.txt"), b"lo de antes", |_, _| Err(std::io::ErrorKind::StorageFull.into()));
        let Kept::Rescued(p) = &kept else { panic!("{kept:?}") };
        assert_eq!(std::fs::read(p).unwrap(), b"lo de antes");
        let e = SaveError::io(SaveOp::Overwrite, std::io::ErrorKind::StorageFull.into(), kept.clone());
        assert!(e.to_string().contains(&*p.to_string_lossy()), "{e}");
        let _ = std::fs::remove_file(p);
    }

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
