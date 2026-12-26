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

/// El proceso y todos los que han salido de él, el primero primero.
#[cfg(target_os = "linux")]
pub fn family(pid: u32) -> Vec<u32> {
    tree(pid).into_iter().map(|x| x.0).collect()
}

/// Lo mismo, cada uno con el que lo ha lanzado.
#[cfg(target_os = "linux")]
pub fn tree(pid: u32) -> Vec<(u32, u32)> {
    let mut all = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(p) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if let Some(pp) = stat(p, 1).and_then(|n| n.parse::<u32>().ok()) {
            all.push((p, pp));
        }
    }
    let mut v = vec![(pid, 0)];
    let mut i = 0;
    while i < v.len() {
        v.extend(all.iter().filter(|(p, pp)| *pp == v[i].0 && !v.iter().any(|x| x.0 == *p)).copied().collect::<Vec<_>>());
        i += 1;
    }
    v
}

#[cfg(not(target_os = "linux"))]
pub fn family(pid: u32) -> Vec<u32> {
    vec![pid]
}

/// Un dato de `/proc/<pid>/stat`, contando desde el estado (0). El nombre del
/// programa, que va antes, puede llevar paréntesis.
#[cfg(target_os = "linux")]
fn stat(pid: u32, n: usize) -> Option<String> {
    let st = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    st.rsplit_once(')')?.1.split_whitespace().nth(n).map(str::to_string)
}

/// Para un proceso que no es hijo directo de Cid (el de una terminal) y todo
/// lo que haya lanzado: se le pide y, si sigue al poco, se le mata.
pub fn kill_family(pid: u32) {
    #[cfg(target_os = "linux")]
    {
        // Con cuándo empezó: el número podría ser ya de otro.
        let born = |p: u32| stat(p, 19);
        let all: Vec<(u32, Option<String>)> = family(pid).into_iter().map(|p| (p, born(p))).collect();
        let send = move |sig: i32| {
            for (p, _) in all.iter().rev().filter(|(p, b)| b.is_some() && born(*p) == *b) {
                unsafe {
                    libc::kill(*p as i32, sig);
                }
            }
        };
        send(libc::SIGTERM);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            send(libc::SIGKILL);
        });
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    unsafe {
        libc::kill(-(pid as i32), libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).creation_flags(0x0800_0000).status();
    }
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
    fn la_familia_de_un_proceso() {
        // Uno que no hace caso a que se lo pidan.
        let mut c = Command::new("sh").args(["-c", "trap '' TERM; sleep 60 & wait; sleep 60"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let f = family(c.id());
        assert_eq!(f.len(), 2, "{f:?}");
        kill_family(c.id());
        let start = std::time::Instant::now();
        while matches!(c.try_wait(), Ok(None)) {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(stat(f[1], 0).is_none_or(|s| s == "Z"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stops_grandchildren() {
        let dir = std::env::temp_dir().join(format!("cid-procs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("nieto");
        let mut child = own_group(&mut Command::new("sh")).arg("-c").arg(format!("sleep 300 & echo $! > {}; wait", pidfile.display())).spawn().unwrap();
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
