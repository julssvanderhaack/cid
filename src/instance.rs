//! Un solo Cid: lanzarlo otra vez no arranca otro programa,
//! sino que le pide al que ya está abierto una ventana (o una pestaña) con lo
//! que se le pasa. El que está abierto escucha en un puerto de esta máquina
//! (127.0.0.1) y deja el puerto y una clave en `instance.json`, en la carpeta
//! de estado del usuario; solo quien puede leer ese fichero puede pedirle
//! nada. `cid --new` (o la variable `CID_NEW_INSTANCE`) arranca uno aparte.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// Lo que pide un Cid lanzado después: lo que se le pasó y desde dónde.
pub struct Open {
    pub args: Vec<PathBuf>,
    pub cwd: PathBuf,
    /// 0: esperando; 1: la ventana lo ha cogido; 2: tardó y se dejó estar.
    taken: Arc<AtomicU8>,
}

impl Open {
    /// La interfaz lo coge, si aún vale: `false` si el otro Cid se cansó de
    /// esperar y ya ha arrancado por su cuenta.
    pub fn take(&self) -> bool {
        self.taken.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

/// Lo que se espera a que la interfaz coja lo pedido. Una ventana que no se
/// ve (en otro escritorio, minimizada) no pinta, y sin pintar no lee nada:
/// pasado esto, el Cid nuevo arranca por su cuenta.
const WAIT: Duration = Duration::from_millis(1500);

/// El fichero es de este proceso.
static OURS: AtomicBool = AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    crate::sys::state_base().map(|d| d.join("cid").join("instance.json"))
}

pub(crate) fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState se siembra con el azar del sistema.
    (0..4)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u32(std::process::id() ^ i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Le pasa lo pedido al Cid que ya está abierto. `false` si no hay ninguno
/// (o no contesta): este será el que se quede.
pub fn hand_over(args: &[PathBuf], cwd: &Path) -> bool {
    let Some(text) = file().and_then(|f| std::fs::read_to_string(f).ok()) else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else { return false };
    let addr = SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else { return false };
    let _ = s.set_read_timeout(Some(WAIT + Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    allow_foreground();
    let args: Vec<String> = args.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let msg = serde_json::json!({
        "token": token,
        "args": args,
        // El primero también suelto, para un Cid de antes que siga abierto.
        "arg": args.first(),
        "cwd": cwd.to_string_lossy(),
    });
    if writeln!(s, "{msg}").is_err() {
        return false;
    }
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).is_ok() && line.trim() == "ok"
}

/// Empieza a escuchar a los Cid que se lancen después. Lo que piden llega
/// por el canal (y se despierta a la interfaz).
pub fn listen(ctx: egui::Context) -> Option<mpsc::Receiver<Open>> {
    let f = file()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = token();
    std::fs::create_dir_all(f.parent()?).ok()?;
    let text = serde_json::json!({ "port": port, "token": token, "pid": std::process::id() }).to_string();
    write_private(&f, &text).ok()?;
    OURS.store(true, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let Ok(mut out) = s.try_clone() else { continue };
            // Una línea, y no muy larga (pero que quepan los ficheros de un `cid *`).
            if BufReader::new(s).take(4 << 20).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            if v["token"].as_str() != Some(token.as_str()) {
                continue;
            }
            let Some(cwd) = v["cwd"].as_str().filter(|c| !c.is_empty()) else { continue };
            let taken = Arc::new(AtomicU8::new(0));
            // Un Cid de antes manda solo `arg`.
            let args = match v["args"].as_array() {
                Some(a) => a.iter().filter_map(|s| s.as_str()).map(PathBuf::from).collect(),
                None => v["arg"].as_str().map(PathBuf::from).into_iter().collect(),
            };
            let open = Open { args, cwd: PathBuf::from(cwd), taken: taken.clone() };
            if tx.send(open).is_err() {
                break;
            }
            ctx.request_repaint();
            // Solo se dice que sí cuando la interfaz lo ha cogido de verdad.
            let start = std::time::Instant::now();
            while taken.load(Ordering::Acquire) == 0 && start.elapsed() < WAIT {
                std::thread::sleep(Duration::from_millis(15));
            }
            let ok = taken.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire).is_err();
            let _ = out.write_all(if ok { b"ok\n" } else { b"no\n" });
        }
    });
    Some(rx)
}

/// Al salir: el fichero se va, para que el próximo Cid no llame a nadie.
pub fn forget() {
    if !OURS.swap(false, Ordering::Relaxed) {
        return;
    }
    let Some(f) = file() else { return };
    let ours = std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| v["pid"].as_u64() == Some(std::process::id() as u64));
    if ours {
        let _ = std::fs::remove_file(f);
    }
}

/// El fichero con la clave, que solo lo lea su dueño.
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(path);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        f.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        // En Windows, %LOCALAPPDATA% ya es solo del usuario.
        std::fs::write(path, text)
    }
}

/// Windows no deja que un programa se ponga delante si no es el que el
/// usuario está usando: el que acaba de lanzarse (este) le cede ese derecho
/// al que ya estaba abierto.
fn allow_foreground() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(pid: u32) -> i32;
        }
        // ASFW_ANY: solo cambia quién puede pedir el primer plano.
        unsafe {
            AllowSetForegroundWindow(u32::MAX);
        }
    }
}
