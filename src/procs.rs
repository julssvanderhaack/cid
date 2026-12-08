//! Parar de verdad lo que se lanza: una tarea es `sh -c "make && ./prog"`, y
//! matar solo la shell deja a sus hijos corriendo. Cada lanzamiento va en su
//! propio grupo de procesos y se para el grupo entero.

use std::process::{Child, Command};

/// Que el proceso abra su propio grupo (en Windows no hace falta).
pub fn own_group(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

/// Para el proceso y todo lo que haya lanzado: primero se le pide que
/// termine y, si sigue al poco, se le mata.
pub fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let pid = child.id() as i32;
        if matches!(child.try_wait(), Ok(None)) {
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                // Si el grupo ya no existe, no hace nada.
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000) // sin ventana
            .status();
    }
    let _ = child.kill();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn stops_grandchildren() {
        let dir = std::env::temp_dir().join(format!("cid-procs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("nieto");
        let mut child = own_group(&mut Command::new("sh"))
            .arg("-c")
            .arg(format!("sleep 300 & echo $! > {}; wait", pidfile.display()))
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        while !pidfile.exists() || std::fs::read_to_string(&pidfile).unwrap().trim().is_empty() {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let nieto: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        kill_tree(&mut child);
        let _ = child.wait();
        std::thread::sleep(std::time::Duration::from_millis(200));
        // Ya no existe (o es un zombi de init, que no cuenta).
        let alive = std::fs::read_to_string(format!("/proc/{nieto}/stat")).is_ok_and(|s| !s.contains(") Z "));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!alive, "el nieto {nieto} sigue vivo");
    }
}
