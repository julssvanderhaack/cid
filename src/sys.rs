//! Lo que cambia de un sistema a otro: las carpetas del usuario, cómo se
//! lanzan los programas, la fecha, los avisos y el portapapeles. En Linux
//! todo sigue como estaba (XDG, `date`, `notify-send`, `wl-paste`); en
//! Windows se usan `%APPDATA%` y `%LOCALAPPDATA%` y lo propio del sistema.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn var(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// La carpeta del usuario: `$HOME` o, en Windows, `%USERPROFILE%`.
pub fn home() -> Option<PathBuf> {
    var("HOME").or_else(|| if cfg!(windows) { var("USERPROFILE") } else { None })
}

fn base(xdg: &str, win: &str, unix: &str) -> Option<PathBuf> {
    var(xdg).or_else(|| if cfg!(windows) { var(win) } else { None }).or_else(|| home().map(|h| h.join(unix)))
}

/// En las pruebas, nada de lo del usuario: ni se lee ni se escribe.
#[cfg(test)]
fn test_base(name: &str) -> Option<PathBuf> {
    Some(std::env::temp_dir().join(format!("cid-pruebas-{}", std::process::id())).join(name))
}

/// Donde van los ajustes (`~/.config`, `%APPDATA%`); dentro, `cid/…`.
pub fn config_base() -> Option<PathBuf> {
    #[cfg(test)]
    return test_base("config");
    #[cfg(not(test))]
    base("XDG_CONFIG_HOME", "APPDATA", ".config")
}

/// Donde van los datos (`~/.local/share`, `%APPDATA%`).
pub fn data_base() -> Option<PathBuf> {
    base("XDG_DATA_HOME", "APPDATA", ".local/share")
}

/// Donde va el estado (`~/.local/state`, `%LOCALAPPDATA%`).
pub fn state_base() -> Option<PathBuf> {
    #[cfg(test)]
    return test_base("state");
    #[cfg(not(test))]
    base("XDG_STATE_HOME", "LOCALAPPDATA", ".local/state")
}

/// Donde va lo que se puede volver a bajar (`~/.cache`, `%LOCALAPPDATA%`).
pub fn cache_base() -> Option<PathBuf> {
    base("XDG_CACHE_HOME", "LOCALAPPDATA", ".cache")
}

/// La ruta real. En Windows, sin el prefijo `\\?\` de `canonicalize`, que
/// ni `cmd` ni muchos programas entienden.
pub fn canon(p: &Path) -> PathBuf {
    let c = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    plain(c)
}

#[cfg(not(windows))]
fn plain(p: PathBuf) -> PathBuf {
    p
}

#[cfg(windows)]
fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{r}"));
    }
    if let Some(r) = s.strip_prefix(r"\\?\") {
        if r.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(r);
        }
    }
    p
}

/// `file:///…` de una ruta.
pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// La ruta de un `file://…` (sin descodificar los `%xx`).
pub fn path_of_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    Some(url_path(rest))
}

/// Lo que va después de `file://`, como ruta: en Windows `/C:/x` es `C:\x`.
pub fn url_path(rest: &str) -> PathBuf {
    let b = rest.as_bytes();
    if cfg!(windows) && b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        let mut s = rest[1..].replace('/', "\\");
        s[..1].make_ascii_uppercase();
        return PathBuf::from(s);
    }
    PathBuf::from(rest)
}

#[cfg(windows)]
fn candidates(p: &Path) -> Vec<PathBuf> {
    // Primero con las extensiones de %PATHEXT% (`claude` → `claude.exe`,
    // `claude.cmd`); tal cual solo si ya trae una de ellas.
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let exts: Vec<String> = exts.split(';').filter(|e| !e.is_empty()).map(|e| e.to_lowercase()).collect();
    let own = p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    let mut v = Vec::new();
    if own.as_ref().is_some_and(|o| exts.contains(o)) {
        v.push(p.to_path_buf());
    }
    for e in &exts {
        let mut s = p.as_os_str().to_os_string();
        s.push(e);
        v.push(PathBuf::from(s));
    }
    v
}

#[cfg(not(windows))]
fn candidates(p: &Path) -> Vec<PathBuf> {
    vec![p.to_path_buf()]
}

fn is_program(p: &Path) -> bool {
    // symlink_metadata: los alias de la Tienda de Windows no se dejan abrir.
    std::fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir())
}

/// Dónde está un programa: en el `PATH` (en Windows, con sus extensiones) o,
/// si trae carpeta, ahí.
pub fn which(tool: &str) -> Option<PathBuf> {
    let t = Path::new(tool);
    if t.components().count() > 1 {
        return candidates(t).into_iter().find(|p| is_program(p));
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let first = in_dirs(tool, &paths).next();
    first.or_else(|| known(tool))
}

/// Todos los que hay con ese nombre, por el orden del `PATH`.
pub fn which_all(tool: &str) -> Vec<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    in_dirs(tool, &paths).chain(known(tool)).collect()
}

fn in_dirs<'a>(tool: &'a str, paths: &'a OsStr) -> impl Iterator<Item = PathBuf> + 'a {
    std::env::split_paths(paths).filter(|d| !d.as_os_str().is_empty()).filter_map(move |d| candidates(&d.join(tool)).into_iter().find(|p| is_program(p)))
}

/// Programas que en Windows suelen estar instalados sin estar en el `PATH`
/// (el de la sesión no cambia hasta volver a entrar).
#[cfg(windows)]
fn known(tool: &str) -> Option<PathBuf> {
    let pf = || ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].into_iter().filter_map(var);
    let rel: &[&str] = match tool {
        "git" => &[r"Git\cmd\git.exe"],
        "sh" => &[r"Git\bin\sh.exe"],
        "connect" => &[r"Git\mingw64\bin\connect.exe"],
        "tesseract" => &[r"Tesseract-OCR\tesseract.exe"],
        "cargo" | "rustc" | "rustfmt" | "rust-analyzer" => {
            return home().map(|h| h.join(".cargo").join("bin").join(format!("{tool}.exe"))).filter(|p| p.is_file());
        }
        _ => return None,
    };
    pf().flat_map(|d| rel.iter().map(move |r| d.join(r))).find(|p| p.is_file())
}

#[cfg(not(windows))]
fn known(_tool: &str) -> Option<PathBuf> {
    None
}

pub fn have(tool: &str) -> bool {
    which(tool).is_some()
}

/// Un `Command` para `program`. En Windows se busca con sus extensiones (un
/// `.cmd` de npm no se encuentra solo) y no abre una ventana de consola.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let p = program.as_ref();
        let found = p.to_str().and_then(which);
        let mut c = match &found {
            Some(f) => Command::new(f),
            None => Command::new(p),
        };
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}

/// Una orden de la shell: `sh -c` o, en Windows, `cmd /C` (en UTF-8).
pub fn shell(cmd: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = command("cmd");
        c.raw_arg(format!("/S /C \"chcp 65001 >nul & {cmd}\""));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    }
}

/// Hyprland recibe la petición de minimizar de una ventana y la descarta, y la
/// de maximizar se suele desactivar en su configuración (Omarchy lo hace): hay
/// que pedírselo por sus órdenes, que actúan sobre la ventana con el foco, la
/// que se acaba de pulsar. `false` si aquí no se puede: se pide como siempre.
pub fn hypr_minimize() -> bool {
    hypr("omarchy-hyprland-window-minimize", &[])
}

/// Maximiza la ventana o la devuelve a su tamaño (ver `hypr_minimize`).
pub fn hypr_toggle_maximized() -> bool {
    // Con la configuración en Lua y, si no, con la de antes.
    const MAXIMIZE: &str =
        r#"[ "$(hyprctl dispatch 'hl.dsp.window.fullscreen({ mode = "maximized", action = "toggle" })')" = ok ] || hyprctl dispatch fullscreen 1"#;
    hypr("sh", &["-c", MAXIMIZE])
}

fn hypr(program: &str, args: &[&str]) -> bool {
    use std::process::Stdio;
    // Las pruebas no deben tocar las ventanas del escritorio.
    if cfg!(test) || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return false;
    }
    let child = command(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    child.map(|mut c| std::thread::spawn(move || c.wait())).is_ok()
}

/// Para un proceso y los que haya lanzado (en Windows `kill` solo para el
/// primero: `cmd` se iría y `cargo` seguiría).
pub fn kill_tree(child: &mut Child) {
    crate::procs::kill_tree(child);
}

/// Abre un fichero con el programa que tenga asignado.
pub fn open(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = command("cmd");
        c.raw_arg(format!("/S /C \"start \"\" \"{}\"\"", path.display()));
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }
    #[cfg(not(windows))]
    {
        let tool = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        Command::new(tool).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(reap).is_ok()
    }
}

/// Abre una dirección con el navegador (o el correo) del usuario. Quien
/// llama ya ha mirado que sea de esas (`links::is_web`).
pub fn open_url(url: &str) -> Result<(), String> {
    // Las pruebas no abren nada en el escritorio.
    if cfg!(test) {
        return Ok(());
    }
    let mut c = if cfg!(windows) {
        let mut c = command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    c.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(reap).map_err(|e| e.to_string())
}

#[cfg(test)]
thread_local! {
    /// En las pruebas: lo que este hilo habría abierto en el navegador.
    pub static BROWSED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Abre un fichero con el navegador, y nunca con el programa que tenga
/// asignado: `instalar.sh` le da los `.html` a Cid, y con [`open`] volverían a él.
pub fn open_in_browser(path: &Path) -> Result<(), String> {
    // Las pruebas no abren nada en el escritorio: lo apuntan.
    #[cfg(test)]
    BROWSED.with_borrow_mut(|b| b.push(path.to_path_buf()));
    if cfg!(test) {
        return Ok(());
    }
    let url = file_uri(path);
    // Si no se sabe cuál abre los enlaces, uno que haya.
    let other = || {
        let mut c = Command::new(which("firefox").or_else(crate::print::chromium)?);
        c.arg(&url);
        Some(c)
    };
    let Some(mut c) = browser(&url).or_else(other) else { return Err("no hay ningún navegador".into()) };
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(reap).map_err(|e| e.to_string())
}

/// El navegador del usuario (el que abre los enlaces), listo para abrir `url`.
fn browser(url: &str) -> Option<Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        #[link(name = "shlwapi")]
        extern "system" {
            fn AssocQueryStringW(flags: u32, what: i32, of: *const u16, verb: *const u16, out: *mut u16, len: *mut u32) -> i32;
        }
        let https: Vec<u16> = "https\0".encode_utf16().collect();
        let mut buf = [0u16; 2048];
        let mut len = buf.len() as u32;
        // Solo pregunta: ASSOCF_IS_PROTOCOL (0x1000) y ASSOCSTR_COMMAND (1).
        if unsafe { AssocQueryStringW(0x1000, 1, https.as_ptr(), std::ptr::null(), buf.as_mut_ptr(), &mut len) } != 0 {
            return None;
        }
        let line = String::from_utf16_lossy(buf.split(|c| *c == 0).next()?);
        let (program, args) = registry_command(&line, url)?;
        let mut c = Command::new(program);
        c.raw_arg(args);
        Some(c)
    }
    // En macOS los `.html` van con el navegador que se elija.
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg(url);
        Some(c)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut ask = Command::new("xdg-mime");
        crate::procs::own_group(&mut ask).args(["query", "default", "x-scheme-handler/https"]).stdin(Stdio::null());
        // Con tiempo máximo: la ventana espera a que conteste.
        let (out, _) = output_limited(&mut ask, std::time::Duration::from_secs(3), 4096).ok()?;
        let system = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let dirs: Vec<PathBuf> = data_base().into_iter().chain(std::env::split_paths(&system)).collect();
        desktop_command(&dirs, String::from_utf8_lossy(&out.stdout).trim(), url)
    }
}

/// El programa y lo que lleva detrás una orden del registro de Windows
/// (`"C:\…\firefox.exe" -osint -url "%1"`), con `url` en su sitio.
#[cfg_attr(not(windows), allow(dead_code))]
fn registry_command(line: &str, url: &str) -> Option<(String, String)> {
    let line = line.trim();
    let (program, rest) = match line.strip_prefix('"') {
        Some(l) => l.split_once('"')?,
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    let rest = rest.trim();
    let args = if rest.contains("%1") { rest.replace("%1", url) } else { format!("{rest} \"{url}\"").trim_start().to_string() };
    (!program.is_empty()).then(|| (program.to_string(), args))
}

/// La orden de un `.desktop` para abrir `url`. `id` es el nombre que da
/// `xdg-mime`, y vale el primero que haya por el orden de las carpetas.
#[cfg(not(any(windows, target_os = "macos")))]
fn desktop_command(dirs: &[PathBuf], id: &str, url: &str) -> Option<Command> {
    // `kde-nav.desktop` también puede ser `kde/nav.desktop`.
    let names = [id.to_string(), id.replacen('-', "/", 1)];
    let text = dirs.iter().flat_map(|d| names.iter().map(move |n| d.join("applications").join(n))).find_map(|f| std::fs::read_to_string(f).ok())?;
    // Solo la suya: más abajo van las de sus acciones («Ventana de incógnito»).
    let main = text.lines().skip_while(|l| l.trim_end() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    let (_, exec) = main.filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim_end() == "Exec")?;
    let mut words = exec_args(exec, url).into_iter();
    let mut c = Command::new(which(&words.next()?)?);
    c.args(words);
    Some(c)
}

/// Las palabras de la línea `Exec` de un `.desktop`, con `url` donde la pide
/// (`%u`, `%U`…) o, si no la pide, al final.
#[cfg(not(any(windows, target_os = "macos")))]
fn exec_args(exec: &str, url: &str) -> Vec<String> {
    let code = regex::Regex::new("%(.)").unwrap();
    let mut asked = false;
    let mut out = Vec::new();
    for word in crate::debug::split_args(exec) {
        let arg = code.replace_all(&word, |c: &regex::Captures| match &c[1] {
            "u" | "U" | "f" | "F" => {
                asked = true;
                url
            }
            "%" => "%",
            // El icono, el nombre…: no hacen falta.
            _ => "",
        });
        if !arg.is_empty() {
            out.push(arg.into_owned());
        }
    }
    if !asked {
        out.push(url.to_string());
    }
    out
}

/// Cómo se llama en los menús lo que hace [`reveal`].
pub const REVEAL: &str = if cfg!(windows) {
    "Mostrar en el Explorador de archivos"
} else if cfg!(target_os = "macos") {
    "Mostrar en el Finder"
} else {
    "Abrir la carpeta que lo contiene"
};

/// Abre la carpeta donde está `path` con el explorador de archivos del
/// sistema, con él señalado si ese explorador sabe hacerlo.
pub fn reveal(path: &Path) -> bool {
    let quiet = |c: &mut Command| {
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `explorer` termina con 1 aunque abra la ventana: basta con que arranque.
        let mut c = Command::new("explorer.exe");
        c.raw_arg(select_arg(path));
        quiet(&mut c);
        c.spawn().is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        quiet(&mut c);
        c.spawn().is_ok()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // Lo señala el gestor de archivos que atienda a FileManager1 (Nautilus,
        // Dolphin, Thunar…); si no hay ninguno, se abre la carpeta y ya.
        let uri = file_uri(path);
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(path).to_path_buf();
        std::thread::spawn(move || {
            let mut c = Command::new("dbus-send");
            c.args(["--session", "--print-reply", "--reply-timeout=3000", "--dest=org.freedesktop.FileManager1", "--type=method_call"]);
            c.args(["/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"]);
            c.arg(format!("array:string:{uri}")).arg("string:");
            quiet(&mut c);
            if !c.status().is_ok_and(|s| s.success()) {
                let mut c = Command::new("xdg-open");
                c.arg(&dir);
                quiet(&mut c);
                let _ = c.spawn();
            }
        });
        true
    }
}

/// `/select,"C:\…"`: lo que entiende `explorer` (con `\`, que con `/` abre
/// otra carpeta, y sin el prefijo `\\?\`).
#[cfg_attr(not(windows), allow(dead_code))]
fn select_arg(path: &Path) -> String {
    #[cfg(windows)]
    let path = plain(path.to_path_buf());
    format!("/select,\"{}\"", path.to_string_lossy().replace('/', "\\"))
}

/// `file:///…` de una ruta, con lo que no sea letra, cifra o `/-._~` en
/// `%xx` (FileManager1 y los navegadores quieren URI de verdad, y `dbus-send`
/// parte las listas por las comas).
fn file_uri(path: &Path) -> String {
    let url = file_url(path);
    let (head, rest) = url.split_at("file://".len());
    let mut out = head.to_string();
    for b in rest.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// El intérprete de Python que de verdad funciona (en Windows `python3`
/// suele ser solo el enlace a la Tienda).
pub fn python() -> &'static str {
    static FOUND: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| {
        if cfg!(windows) {
            ["python", "py", "python3"]
                .into_iter()
                .find(|py| {
                    have(py)
                        && command(py).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
                })
                .unwrap_or("python")
        } else if have("python3") {
            "python3"
        } else {
            "python"
        }
    })
}

/// Si ese punto de la pantalla (en píxeles) cae en algún monitor: una ventana
/// que se recuerda de otra vez puede haber estado en uno que ya no está.
pub fn on_screen(x: f32, y: f32) -> bool {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Point {
            x: i32,
            y: i32,
        }
        #[link(name = "user32")]
        extern "system" {
            fn MonitorFromPoint(pt: Point, flags: u32) -> *mut core::ffi::c_void;
        }
        // MONITOR_DEFAULTTONULL (0): nada si el punto no está en ninguno. Solo pregunta.
        unsafe { !MonitorFromPoint(Point { x: x as i32, y: y as i32 }, 0).is_null() }
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        true
    }
}

/// Si el proceso con ese número sigue vivo y es un Cid (el cerrojo de la sesión).
#[cfg(windows)]
pub fn cid_alive(pid: u32) -> bool {
    use core::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn GetExitCodeProcess(h: *mut c_void, code: *mut u32) -> i32;
        fn QueryFullProcessImageNameW(h: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    // Solo pregunta: PROCESS_QUERY_LIMITED_INFORMATION (0x1000) y STILL_ACTIVE (259).
    unsafe {
        let h = OpenProcess(0x1000, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let running = GetExitCodeProcess(h, &mut code) != 0 && code == 259;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        let name = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]).to_lowercase();
        running && (!named || name.rsplit(['\\', '/']).next().is_some_and(|n| n.contains("cid")))
    }
}

// ---- la fecha ----

#[cfg(any(windows, test))]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

#[cfg(windows)]
fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(windows)]
mod win {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub dow: u16,
        pub day: u16,
        pub hour: u16,
        pub min: u16,
        pub sec: u16,
        pub ms: u16,
    }

    #[repr(C)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(ft: *const FileTime, st: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(tz: *const core::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    }

    /// La hora local (con la zona y el horario de verano del sistema) de
    /// unos segundos desde 1970.
    pub fn local(secs: i64) -> Option<SystemTime> {
        let ticks = (secs + 11_644_473_600).max(0) as u64 * 10_000_000;
        let ft = FileTime { lo: ticks as u32, hi: (ticks >> 32) as u32 };
        let mut utc = SystemTime::default();
        let mut loc = SystemTime::default();
        // Las dos funciones solo escriben en las estructuras que se les pasan.
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut loc) == 0 {
                return None;
            }
        }
        Some(loc)
    }
}

/// Año, mes, día, hora, minuto y segundo locales, y la diferencia con UTC.
#[cfg(windows)]
fn local_parts(secs: i64) -> ([i64; 6], i64) {
    match win::local(secs) {
        Some(t) => {
            let p = [t.year as i64, t.month as i64, t.day as i64, t.hour as i64, t.min as i64, t.sec as i64];
            let as_utc = days_from_civil(p[0], p[1], p[2]) * 86400 + p[3] * 3600 + p[4] * 60 + p[5];
            (p, as_utc - secs)
        }
        None => ([1970, 1, 1, 0, 0, 0], 0),
    }
}

#[cfg(windows)]
fn strftime(fmt: &str, p: [i64; 6], off: i64) -> String {
    let mut out = String::new();
    let mut it = fmt.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('Y') => out.push_str(&p[0].to_string()),
            Some('y') => out.push_str(&format!("{:02}", p[0] % 100)),
            Some('m') => out.push_str(&format!("{:02}", p[1])),
            Some('d') => out.push_str(&format!("{:02}", p[2])),
            Some('e') => out.push_str(&format!("{:2}", p[2])),
            Some('H') => out.push_str(&format!("{:02}", p[3])),
            Some('M') => out.push_str(&format!("{:02}", p[4])),
            Some('S') => out.push_str(&format!("{:02}", p[5])),
            Some('z') => out.push_str(&format!("{}{:02}{:02}", if off < 0 { '-' } else { '+' }, off.abs() / 3600, off.abs() % 3600 / 60)),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

/// La fecha local de unos segundos desde 1970: año, mes, día, hora y minuto.
pub fn local_ymdhm(secs: i64) -> Option<[i64; 5]> {
    #[cfg(windows)]
    {
        let (p, _) = local_parts(secs);
        Some([p[0], p[1], p[2], p[3], p[4]])
    }
    #[cfg(unix)]
    {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
        ok.then(|| [tm.tm_year as i64 + 1900, tm.tm_mon as i64 + 1, tm.tm_mday as i64, tm.tm_hour as i64, tm.tm_min as i64])
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = secs;
        None
    }
}

/// La fecha local con el formato de `date` (`%Y-%m-%d %H:%M`…): la de
/// ahora, o la de `at` (segundos desde 1970).
pub fn date(fmt: &str, at: Option<i64>) -> String {
    #[cfg(windows)]
    {
        let (p, off) = local_parts(at.unwrap_or_else(now_secs));
        strftime(fmt, p, off)
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("date");
        // GNU (Linux) quiere `-d @segundos`; BSD (macOS), `-r segundos`.
        if let Some(secs) = at {
            if cfg!(target_os = "macos") {
                c.args(["-r", &secs.to_string()]);
            } else {
                c.args(["-d", &format!("@{secs}")]);
            }
        }
        c.arg(format!("+{fmt}")).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
    }
}

/// Los segundos de diferencia entre la hora local y UTC, ahora.
pub fn tz_offset() -> i64 {
    #[cfg(windows)]
    {
        local_parts(now_secs()).1
    }
    #[cfg(not(windows))]
    {
        let s = date("%z", None);
        let sign = if s.starts_with('-') { -1 } else { 1 };
        let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok());
        match (n(1, 3), n(3, 5)) {
            (Some(h), Some(m)) => sign * (h * 3600 + m * 60),
            _ => 0,
        }
    }
}

// ---- los avisos ----

/// Un aviso del escritorio.
pub fn notify(title: &str, body: &str) {
    #[cfg(windows)]
    {
        // Con el identificador de PowerShell: uno sin registrar no enseña nada.
        const SCRIPT: &str = "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
            $t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
            $n = $t.GetElementsByTagName('text'); \
            $n.Item(0).AppendChild($t.CreateTextNode($env:CID_TITLE)) | Out-Null; \
            $n.Item(1).AppendChild($t.CreateTextNode($env:CID_BODY)) | Out-Null; \
            [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($t))";
        let _ = command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("CID_TITLE", title)
            .env("CID_BODY", body)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("notify-send").args(["-a", "Cid", "-i", "x-office-calendar", title, body]).spawn().map(reap);
    }
}

// ---- el portapapeles (lo que egui no da: HTML e imágenes) ----

/// Los tipos de lo que hay en el portapapeles (`text/plain`, `text/html`,
/// `image/png`…).
pub fn clip_types() -> Vec<String> {
    #[cfg(windows)]
    {
        let Ok(mut c) = arboard::Clipboard::new() else { return vec![] };
        let mut v = Vec::new();
        if c.get().html().is_ok_and(|h| !h.trim().is_empty()) {
            v.push("text/html".to_string());
        }
        if c.get_text().is_ok_and(|t| !t.is_empty()) {
            v.push("text/plain".to_string());
        }
        if c.get_image().is_ok() {
            v.push("image/png".to_string());
        }
        v
    }
    #[cfg(not(windows))]
    {
        Command::new("wl-paste")
            .arg("--list-types")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect())
            .unwrap_or_default()
    }
}

/// Lo del portapapeles con ese tipo.
pub fn clip(mime: &str) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        let mut c = arboard::Clipboard::new().ok()?;
        if mime == "text/html" {
            return c.get().html().ok().map(|h| html_fragment(&h).into_bytes()).filter(|b| !b.is_empty());
        }
        if mime.starts_with("image/") {
            let im = c.get_image().ok()?;
            let rgba = image::RgbaImage::from_raw(im.width as u32, im.height as u32, im.bytes.into_owned())?;
            let mut png = std::io::Cursor::new(Vec::new());
            rgba.write_to(&mut png, image::ImageFormat::Png).ok()?;
            return Some(png.into_inner());
        }
        c.get_text().ok().map(String::into_bytes).filter(|b| !b.is_empty())
    }
    #[cfg(not(windows))]
    {
        // Con tiempo máximo: si el programa dueño del portapapeles no contesta,
        // pegar no puede dejar la ventana congelada.
        let mut c = Command::new("wl-paste");
        c.args(["--no-newline", "-t", mime]).stdin(std::process::Stdio::null());
        output_limited(&mut c, std::time::Duration::from_secs(3), 256 << 20)
            .ok()
            .filter(|(o, late)| !late && o.status.success() && !o.stdout.is_empty())
            .map(|(o, _)| o.stdout)
    }
}

/// El texto del portapapeles.
pub fn clip_text() -> Option<String> {
    #[cfg(windows)]
    {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }
    #[cfg(not(windows))]
    {
        ["wl-paste", "xclip", "xsel"].iter().find_map(|cmd| {
            let args: &[&str] = match *cmd {
                "wl-paste" => &["-n"],
                "xclip" => &["-o", "-selection", "clipboard"],
                _ => &["-ob"],
            };
            let mut c = Command::new(cmd);
            c.args(args).stdin(std::process::Stdio::null());
            output_limited(&mut c, std::time::Duration::from_secs(3), 256 << 20)
                .ok()
                .filter(|(o, late)| !late && o.status.success())
                .map(|(o, _)| String::from_utf8_lossy(&o.stdout).into_owned())
        })
    }
}

/// Como `Command::output`, pero con un tiempo máximo (pasado, se para el
/// proceso y se dice) y un tope de lo que se guarda de su salida (lo demás
/// se lee y se tira, para que el proceso no se quede bloqueado).
pub fn output_limited(c: &mut std::process::Command, timeout: std::time::Duration, cap: usize) -> std::io::Result<(std::process::Output, bool)> {
    output_until(c, timeout, cap, &std::sync::atomic::AtomicBool::new(false))
}

/// Lo mismo, y parándolo también si ya no hace falta (`stop`).
pub fn output_until(
    c: &mut std::process::Command,
    timeout: std::time::Duration,
    cap: usize,
    stop: &std::sync::atomic::AtomicBool,
) -> std::io::Result<(std::process::Output, bool)> {
    use std::io::Read;
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = c.spawn()?;
    let read = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut keep = Vec::new();
            if let Some(mut r) = r {
                let mut buf = [0u8; 8192];
                while let Ok(n) = r.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if keep.len() < cap {
                        keep.extend_from_slice(&buf[..n.min(cap - keep.len())]);
                    }
                }
            }
            keep
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
    let start = std::time::Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > timeout || stop.load(std::sync::atomic::Ordering::Relaxed) {
            timed_out = true;
            // Con todo lo que haya lanzado (si se le dio su propio grupo): un
            // hijo que siguiera vivo tendría la salida abierta y se quedaría
            // esperando aquí abajo para siempre.
            crate::procs::kill_tree(&mut child);
            break child.wait()?;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    Ok((std::process::Output { status, stdout, stderr }, timed_out))
}

/// Recoge un proceso lanzado y olvidado cuando acabe (si no, se queda como
/// zombi hasta que se cierra Cid).
#[allow(dead_code)]
pub fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// El HTML del portapapeles de Windows trae una cabecera («Version:0.9…»)
/// y marcas de dónde empieza lo copiado.
#[cfg(windows)]
fn html_fragment(h: &str) -> String {
    let body = match (h.find("<!--StartFragment-->"), h.rfind("<!--EndFragment-->")) {
        (Some(a), Some(b)) if a + 20 <= b => &h[a + 20..b],
        _ => match h.find('<') {
            Some(i) => &h[i..],
            None => h,
        },
    };
    body.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        if cfg!(windows) {
            assert_eq!(file_url(Path::new(r"C:\a b\x.html")), "file:///C:/a b/x.html");
            assert_eq!(url_path("/c:/Users/x"), PathBuf::from(r"C:\Users\x"));
        } else {
            assert_eq!(file_url(Path::new("/a/x.html")), "file:///a/x.html");
            assert_eq!(url_path("/a/x"), PathBuf::from("/a/x"));
        }
    }

    #[test]
    fn reveal_args() {
        if cfg!(windows) {
            assert_eq!(select_arg(Path::new(r"C:\a b\src/x.rs")), r#"/select,"C:\a b\src\x.rs""#);
            assert_eq!(select_arg(Path::new(r"\\?\C:\x\y.rs")), r#"/select,"C:\x\y.rs""#);
            assert_eq!(file_uri(Path::new(r"C:\a b,c\ñ.rs")), "file:///C:/a%20b%2Cc/%C3%B1.rs");
        } else {
            assert_eq!(select_arg(Path::new("/a b/x.rs")), r#"/select,"\a b\x.rs""#);
            assert_eq!(file_uri(Path::new("/a b,c/ñ.rs")), "file:///a%20b%2Cc/%C3%B1.rs");
        }
    }

    #[test]
    fn el_navegador_de_windows() {
        let is = |line: &str| registry_command(line, "file:///C:/a%20b.html").map(|(p, a)| format!("{p} | {a}"));
        for (line, to) in [
            (r#""C:\Program Files\Chrome\chrome.exe" --single-argument %1"#, r"C:\Program Files\Chrome\chrome.exe | --single-argument file:///C:/a%20b.html"),
            (r#""C:\Mozilla Firefox\firefox.exe" -osint -url "%1""#, r#"C:\Mozilla Firefox\firefox.exe | -osint -url "file:///C:/a%20b.html""#),
            (r"C:\nav.exe", r#"C:\nav.exe | "file:///C:/a%20b.html""#),
        ] {
            assert_eq!(is(line).as_deref(), Some(to));
        }
        assert_eq!((is(""), is(r#""C:\sin cerrar"#)), (None, None));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn el_navegador_de_un_desktop() {
        let url = "file:///a%20b.html";
        let words = |exec: &str| exec_args(exec, url).join("|");
        assert_eq!(words("firefox"), format!("firefox|{url}"));
        assert_eq!(words("flatpak run --file-forwarding org.nav @@u %u @@"), format!("flatpak|run|--file-forwarding|org.nav|@@u|{url}|@@"));
        assert_eq!(words(r#""/opt/mi nav/nav" %i --zoom=100%% --abre=%u"#), format!("/opt/mi nav/nav|--zoom=100%|--abre={url}"));

        let d = std::env::temp_dir().join(format!("cid-nav-{}", std::process::id()));
        let put = |f: &str, text: &str| {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), text).unwrap();
        };
        let nav = d.join("mi nav");
        put("mi nav", "");
        put(
            "casa/applications/nav.desktop",
            &format!("# Mío\n[Desktop Entry]\nName=Nav\nExec=\"{0}\" --casa %U\n\n[Desktop Action nueva]\nExec=\"{0}\" --nueva\n", nav.display()),
        );
        put("sistema/applications/nav.desktop", &format!("[Desktop Entry]\nExec=\"{}\" --sistema %U\n", nav.display()));
        put("sistema/applications/kde/nav.desktop", &format!("[Desktop Entry]\nExec = \"{}\" --kde %u\n", nav.display()));
        put("sistema/applications/ido.desktop", &format!("[Desktop Entry]\nExec={}/desinstalado %u\n", d.display()));
        let dirs = [d.join("casa"), d.join("sistema")];
        let run = |id: &str| desktop_command(&dirs, id, url).map(|c| (PathBuf::from(c.get_program()), c.get_args().map(PathBuf::from).collect::<Vec<_>>()));
        // Manda el del usuario, y no se confunde con el de una acción.
        assert_eq!(run("nav.desktop"), Some((nav.clone(), vec!["--casa".into(), url.into()])));
        assert_eq!(run("kde-nav.desktop"), Some((nav.clone(), vec!["--kde".into(), url.into()])));
        // Desinstalado, uno que no está y cuando `xdg-mime` no dice nada.
        assert_eq!((run("ido.desktop"), run("otro.desktop"), run("")), (None, None, None));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn fecha() {
        let d = date("%Y-%m-%d %H:%M", Some(86_400 * 365));
        assert!(d.starts_with("1971-01-01") || d.starts_with("1970-12-31"), "{d}");
        assert!(tz_offset().abs() <= 14 * 3600);
        assert_eq!(days_from_civil(1970, 1, 2), 1);
        assert_eq!(date("%Y%m%d-%H%M%S", None).len(), 15);
    }

    #[cfg(windows)]
    #[test]
    fn windows() {
        assert_eq!(plain(PathBuf::from(r"\\?\C:\x")), PathBuf::from(r"C:\x"));
        assert_eq!(plain(PathBuf::from(r"\\?\UNC\srv\share")), PathBuf::from(r"\\srv\share"));
        assert_eq!(strftime("%d/%m/%Y %z", [2026, 12, 8, 9, 5, 0], 3600), "08/12/2026 +0100");
        assert_eq!(html_fragment("Version:0.9\r\n<html><!--StartFragment--><b>x</b><!--EndFragment--></html>"), "<b>x</b>");
        assert!(which("cmd").is_some());
        // Cuál es el navegador depende del equipo, pero se le pasa la dirección.
        if let Some(c) = browser("file:///C:/a%20b.html") {
            assert!(c.get_args().any(|a| a.to_string_lossy().contains("file:///C:/a%20b.html")), "{c:?}");
        }
        // Este proceso (la prueba, `cid-….exe`) está vivo; uno que no existe, no.
        assert!(cid_alive(std::process::id()));
        assert!(!cid_alive(u32::MAX - 7));
    }
}

// Hyprland puede anunciar «maximizada» por Wayland incluso en flotante.
// Cid puede tener varias ventanas. Asociamos cada una a su dirección al recibir
// el foco. Consultamos el estado al abrir
// y cuando cambia, fuera del hilo de dibujo.
pub fn hypr_maximized(address: &mut String, focused: bool, native: bool, repaint: impl Fn() + Send + 'static) -> bool {
    #[cfg(target_os = "linux")]
    if !cfg!(test) {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;
        use std::sync::{Once, RwLock};
        static START: Once = Once::new();
        static MAX: RwLock<Vec<HyprWindow>> = RwLock::new(Vec::new());
        START.call_once(|| {
            let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else { return };
            let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
            let dir = std::path::PathBuf::from(runtime).join("hypr").join(sig);
            std::thread::spawn(move || {
                let Ok(events) = UnixStream::connect(dir.join(".socket2.sock")) else { return };
                let update = |value| {
                    let mut state = MAX.write().unwrap();
                    if *state != value {
                        *state = value;
                        drop(state);
                        repaint();
                    }
                };
                let refresh = || {
                    if let Ok(out) = Command::new("hyprctl").args(["-j", "clients"]).output() {
                        update(hypr_windows(&out.stdout, std::process::id()));
                    }
                };
                refresh();
                for line in BufReader::new(events).lines().map_while(Result::ok) {
                    if matches!(line.split_once(">>"), Some(("fullscreen" | "openwindow" | "closewindow" | "changefloatingmode" | "activewindowv2", _))) {
                        refresh();
                    }
                }
                update(Vec::new());
            });
        });
        return hypr_restore(&MAX.read().unwrap(), address, focused).unwrap_or(native);
    }
    let _ = (address, focused, repaint);
    native
}

#[cfg(target_os = "linux")]
#[derive(PartialEq)]
struct HyprWindow {
    address: String,
    focused: bool,
    maximized: bool,
}

#[cfg(target_os = "linux")]
fn hypr_windows(json: &[u8], pid: u32) -> Vec<HyprWindow> {
    let clients: Vec<serde_json::Value> = serde_json::from_slice(json).unwrap_or_default();
    clients
        .iter()
        .filter(|c| c["pid"] == pid && c["mapped"] != false)
        .filter_map(|c| {
            Some(HyprWindow { address: c["address"].as_str()?.to_owned(), focused: c["focusHistoryID"] == 0, maximized: c["fullscreen"].as_u64()? & 1 != 0 })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn hypr_restore(windows: &[HyprWindow], address: &mut String, focused: bool) -> Option<bool> {
    // Al abrir sin foco aún no conocemos la dirección de la ventana.
    if let [only] = windows {
        if focused && only.focused && address.is_empty() {
            address.clone_from(&only.address);
        }
        return Some(only.maximized);
    }
    let window = windows.iter().find(|w| w.address == *address).or_else(|| windows.iter().find(|w| focused && w.focused))?;
    if address.is_empty() {
        address.clone_from(&window.address);
    }
    Some(window.maximized)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn hyprland_maximized() {
    let json = br#"[{"pid":1,"address":"a","fullscreen":1},{"pid":2,"address":"b","fullscreen":1},
        {"pid":2,"address":"c","focusHistoryID":0,"floating":true,"fullscreen":0,"fullscreenClient":1}]"#;
    let windows = hypr_windows(json, 2);
    assert_eq!(windows.len(), 2);
    assert_eq!(hypr_restore(&windows[..1], &mut String::new(), false), Some(true));
    let mut address = String::new();
    assert_eq!(hypr_restore(&windows, &mut address, true), Some(false));
    assert_eq!(hypr_restore(&windows, &mut address, false), Some(false));
    assert_eq!(hypr_restore(&windows, &mut "b".to_owned(), false), Some(true));
}
