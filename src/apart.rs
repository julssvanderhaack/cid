//! Cada cosa que lanza Cid (el agente, una compilación, una terminal…), en su
//! propia unidad de systemd, donde lo haya.
//!
//! En los escritorios de hoy cada programa va en una unidad, con todo lo que
//! lanza. Si el equipo se queda sin memoria, el núcleo mata al que más gasta y
//! systemd cierra la unidad entera; y `systemd-oomd` directamente elige una
//! unidad y la mata. Por un enlazador glotón se cerraba Cid, con todo lo que
//! tenía abierto. Con cada cosa en la suya, solo cae esa.

use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

/// Si aquí se puede.
static ON: AtomicBool = AtomicBool::new(false);

/// Al arrancar: mira si se puede, sin hacer esperar a la ventana.
pub fn check() {
    if !cfg!(target_os = "linux") || !free() || !crate::fsutil::have("systemd-run") {
        return;
    }
    crate::job::detach("unidades de systemd", || {
        let ok = crate::sys::output_limited(&mut wrap(&Command::new("true")), Duration::from_secs(5), 1000);
        ON.store(ok.is_ok_and(|(o, late)| !late && o.status.success()), Relaxed);
    });
}

/// Cid está en una unidad de la sesión del usuario, y nadie le ha puesto un
/// tope de memoria (en otra unidad se lo saltaría lo que lanza).
fn free() -> bool {
    let Some(dir) = std::fs::read_to_string("/proc/self/cgroup").ok().and_then(|t| unit(&t)) else { return false };
    ["memory.max", "memory.high"].iter().all(|f| std::fs::read_to_string(format!("/sys/fs/cgroup{dir}/{f}")).is_ok_and(|v| v.trim() == "max"))
}

/// Dónde está la unidad, de lo que pone en `/proc/self/cgroup`.
fn unit(text: &str) -> Option<String> {
    let dir = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    dir.contains("/user@").then(|| dir.to_string())
}

/// Lo que se le pone delante a la orden. `systemd-run --scope` acaba siendo el
/// propio programa: mismo número de proceso, misma entrada y salida y mismo
/// código al acabar.
fn args() -> Vec<String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let unit = format!("--unit=app-cid-{}x{}", std::process::id(), N.fetch_add(1, Relaxed));
    // Con `continue`, si el núcleo mata a uno los demás siguen: el agente ve
    // que la compilación ha fallado, y no se cierra él. Y sin tocar los `$` de
    // la orden, que son cosa de su shell.
    ["--user", "--scope", "--slice-inherit", "--quiet", "--collect", &unit, "--description=Cid", "--expand-environment=no", "-p", "OOMPolicy=continue", "--"]
        .map(String::from)
        .to_vec()
}

fn wrap(c: &Command) -> Command {
    let mut w = Command::new("systemd-run");
    w.args(args());
    for (k, v) in c.get_envs() {
        match v {
            // Es por donde se habla con systemd: solo para el programa.
            Some(v) if k == "DBUS_SESSION_BUS_ADDRESS" => drop(w.arg("env").arg(format!("DBUS_SESSION_BUS_ADDRESS={}", v.to_string_lossy()))),
            Some(v) => drop(w.env(k, v)),
            None => drop(w.env_remove(k)),
        }
    }
    if let Some(d) = c.get_current_dir() {
        w.current_dir(d);
    }
    w.arg(c.get_program()).args(c.get_args());
    w
}

/// La misma orden, en una unidad para ella sola si se puede. Antes de decirle
/// de dónde lee, a dónde escribe y su grupo de procesos: eso no se copia.
pub fn with(c: Command) -> Command {
    if ON.load(Relaxed) {
        wrap(&c)
    } else {
        c
    }
}

/// Lo mismo, para una terminal (sin orden, la shell del usuario).
#[cfg_attr(windows, allow(dead_code))]
pub fn shell(command: Option<(String, Vec<String>)>) -> Option<(String, Vec<String>)> {
    let on = ON.load(Relaxed);
    let command = command.or_else(|| Some((std::env::var("SHELL").ok().filter(|s| on && !s.is_empty())?, vec![])));
    match command {
        Some((p, a)) if on => Some(("systemd-run".into(), args().into_iter().chain([p]).chain(a).collect())),
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn en_qué_unidad_está() {
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-cid.scope\n";
        assert_eq!(unit(app).as_deref(), Some("/user.slice/user-1000.slice/user@1000.service/app.slice/app-cid.scope"));
        // La sesión entera (sin una unidad por programa), un contenedor y la versión de antes.
        for t in ["0::/user.slice/user-1000.slice/session-2.scope\n", "0::/\n", "12:memory:/user.slice\n1:name=systemd:/user.slice\n", ""] {
            assert_eq!(unit(t), None, "{t:?}");
        }
    }

    /// De verdad, donde haya un systemd del usuario: el programa es el mismo
    /// (argumentos, entorno, carpeta, código al acabar y número de proceso),
    /// pero en otra unidad.
    #[cfg(target_os = "linux")]
    #[test]
    fn en_su_propia_unidad() {
        let run = |c: &mut Command| {
            crate::sys::output_limited(c, Duration::from_secs(10), 10_000).ok().map(|o| (o.0.status.code(), String::from_utf8_lossy(&o.0.stdout).into_owned()))
        };
        if !crate::fsutil::have("systemd-run") || run(&mut wrap(&Command::new("true"))).is_none_or(|r| r.0 != Some(0)) {
            return;
        }
        let mut c = Command::new("sh");
        c.args(["-c", "echo \"$1|$UNO|${HOME-nada}|$DBUS_SESSION_BUS_ADDRESS|$PWD|$$\"; cat /proc/self/cgroup; exit 7", "sh", "a b"])
            .env("UNO", "1 2")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/no/existe")
            .env_remove("HOME")
            .current_dir("/usr");
        let mut w = wrap(&c);
        let child = w.stdout(std::process::Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        let t = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!((out.status.code(), t.lines().next().unwrap()), (Some(7), format!("a b|1 2|nada|unix:path=/no/existe|/usr|{pid}").as_str()));
        let mine = std::fs::read_to_string("/proc/self/cgroup").unwrap();
        assert!(t.contains(&format!("/app-cid-{}x", std::process::id())) && !t.contains(mine.trim()), "{t}");
    }
}
