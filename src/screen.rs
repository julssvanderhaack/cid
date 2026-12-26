//! Dónde se ve el programa que se está probando: el escritorio del usuario o
//! una pantalla aparte que no ve nadie, para que el agente lo maneje sin
//! quitarle el ratón ni el teclado a quien está trabajando. La pantalla aparte
//! es un sway sin monitor (solo la hay si está instalado).
//!
//! De los dos sitios se sabe lo mismo: dónde está la ventana del programa,
//! cuál tiene el teclado, ponerla delante y hacerle una captura. En Hyprland y
//! Sway se encuentra por su proceso; en X11 también, con xdotool.

use crate::i18n::tr;
use crate::procs::family;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Con quién se habla para saber de las ventanas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Desk {
    Hypr,
    Sway,
    X11,
}

/// Una ventana a la vista.
#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    /// Cómo la llama el escritorio.
    pub id: String,
    pid: u32,
    /// Dónde está lo de dentro: x, y, ancho y alto.
    pub area: [i64; 4],
    /// Por encima de las que van en mosaico.
    floating: bool,
    /// Cuánto hace que se usó (0, la que tiene el teclado).
    rank: i64,
}

impl Win {
    #[cfg(test)]
    pub fn sample(area: [i64; 4]) -> Self {
        Win { id: "1".into(), pid: 1, area, floating: false, rank: 0 }
    }

    fn has(&self, x: f64, y: f64) -> bool {
        let [wx, wy, w, h] = self.area.map(|n| n as f64);
        x >= wx && x < wx + w && y >= wy && y < wy + h
    }
}

/// Un monitor: su nombre y el sitio que ocupa en el escritorio.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub area: [f64; 4],
}

// Los monitores solo hacen falta para el ratón virtual (`drive/wl.rs`).
#[cfg_attr(not(all(unix, not(target_os = "macos"), feature = "wayland")), allow(dead_code))]
impl Output {
    pub fn has(&self, x: f64, y: f64) -> bool {
        let [ox, oy, w, h] = self.area;
        x >= ox && x < ox + w && y >= oy && y < oy + h
    }
}

/// Lo que devuelve un programa (60 s y 64 MB como mucho).
pub fn out(c: &mut Command) -> Result<Vec<u8>, String> {
    let (o, late) = crate::sys::output_limited(c.stdin(Stdio::null()), Duration::from_secs(60), 64 << 20).map_err(|e| e.to_string())?;
    if late || !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        return Err(e.trim().lines().last().unwrap_or("error").to_string());
    }
    Ok(o.stdout)
}

/// Las ventanas a la vista, en la lista de Hyprland.
fn hypr_windows(clients: &Value, monitors: &Value) -> Vec<Win> {
    let seen: Vec<i64> = monitors
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| [m["activeWorkspace"]["id"].as_i64(), m["specialWorkspace"]["id"].as_i64().filter(|i| *i != 0)])
        .flatten()
        .collect();
    let one = |c: &Value| {
        let n = |k: &str, i: usize| c[k][i].as_i64();
        Some(Win {
            id: c["address"].as_str()?.to_string(),
            pid: c["pid"].as_u64()? as u32,
            area: [n("at", 0)?, n("at", 1)?, n("size", 0)?, n("size", 1)?],
            floating: c["floating"] == true,
            rank: c["focusHistoryID"].as_i64().unwrap_or(i64::MAX),
        })
    };
    let shown = |c: &&Value| c["mapped"] != false && c["hidden"] != true && c["workspace"]["id"].as_i64().is_some_and(|w| seen.contains(&w));
    clients.as_array().into_iter().flatten().filter(shown).filter_map(one).collect()
}

#[cfg_attr(not(all(unix, not(target_os = "macos"), feature = "wayland")), allow(dead_code))]
fn hypr_outputs(monitors: &Value) -> Vec<Output> {
    let one = |m: &Value| {
        let n = |k: &str| m[k].as_f64();
        let scale = n("scale").filter(|s| *s > 0.0).unwrap_or(1.0);
        let (w, h) = (n("width")? / scale, n("height")? / scale);
        // Girado un cuarto de vuelta, lo ancho es lo alto.
        let (w, h) = if m["transform"].as_i64().unwrap_or(0) % 2 == 1 { (h, w) } else { (w, h) };
        Some(Output { name: m["name"].as_str()?.to_string(), area: [n("x")?, n("y")?, w, h] })
    };
    monitors.as_array().into_iter().flatten().filter_map(one).collect()
}

/// Y en el árbol de Sway.
fn sway_windows(tree: &Value) -> Vec<Win> {
    fn walk(n: &Value, floating: bool, out: &mut Vec<Win>) {
        if let (Some(pid), true) = (n["pid"].as_u64(), n["visible"] == true) {
            // Lo de dentro, sin el marco ni el título.
            let (r, w) = (&n["rect"], &n["window_rect"]);
            let k = |v: &Value, k: &str| v[k].as_i64().unwrap_or(0);
            if k(w, "width") > 0 {
                out.push(Win {
                    id: n["id"].to_string(),
                    pid: pid as u32,
                    area: [k(r, "x") + k(w, "x"), k(r, "y") + k(w, "y"), k(w, "width"), k(w, "height")],
                    floating,
                    rank: if n["focused"] == true { 0 } else { 1 + out.len() as i64 },
                });
            }
        }
        for c in n["nodes"].as_array().into_iter().flatten() {
            walk(c, floating, out);
        }
        for c in n["floating_nodes"].as_array().into_iter().flatten() {
            walk(c, true, out);
        }
    }
    let mut v = Vec::new();
    walk(tree, false, &mut v);
    v
}

#[cfg_attr(not(all(unix, not(target_os = "macos"), feature = "wayland")), allow(dead_code))]
fn sway_outputs(list: &Value) -> Vec<Output> {
    let one = |o: &Value| {
        let n = |k: &str| o["rect"][k].as_f64();
        Some(Output { name: o["name"].as_str()?.to_string(), area: [n("x")?, n("y")?, n("width")?, n("height")?] })
    };
    list.as_array().into_iter().flatten().filter(|o| o["active"] != false).filter_map(one).collect()
}

/// Un escritorio en el que se puede ver el programa.
#[derive(Clone, Default)]
pub struct Place(Option<Arc<Hidden>>);

impl Place {
    /// Una pantalla aparte, si se puede (y tarda: no en el hilo que dibuja).
    pub fn hidden() -> Result<Self, String> {
        Hidden::start().map(|h| Place(Some(Arc::new(h))))
    }

    pub fn is_hidden(&self) -> bool {
        self.0.is_some()
    }

    /// Si la pantalla aparte sigue en pie.
    #[cfg(unix)]
    pub fn alive(&self) -> bool {
        self.0.as_ref().is_some_and(|h| std::os::unix::net::UnixStream::connect(&h.display).is_ok())
    }

    #[cfg(not(unix))]
    pub fn alive(&self) -> bool {
        false
    }

    /// Por dónde se habla con su Wayland (`None`: el de esta ventana).
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    pub fn socket(&self) -> Option<&Path> {
        self.0.as_ref().map(|h| h.display.as_path())
    }

    pub fn desk(&self) -> Option<Desk> {
        let (env, have) = (|k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty()), crate::fsutil::have);
        if self.is_hidden() {
            return Some(Desk::Sway);
        }
        if !cfg!(target_os = "linux") {
            return None;
        }
        if env("WAYLAND_DISPLAY") {
            return if env("HYPRLAND_INSTANCE_SIGNATURE") && have("hyprctl") {
                Some(Desk::Hypr)
            } else if env("SWAYSOCK") && have("swaymsg") {
                Some(Desk::Sway)
            } else {
                None
            };
        }
        (env("DISPLAY") && have("xdotool")).then_some(Desk::X11)
    }

    /// Un programa que habla con ese escritorio.
    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        if let Some(h) = &self.0 {
            c.env("WAYLAND_DISPLAY", &h.display).env("SWAYSOCK", &h.sock).env_remove("HYPRLAND_INSTANCE_SIGNATURE");
        }
        c
    }

    fn json(&self, program: &str, args: &[&str]) -> Value {
        out(self.command(program).args(args)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
    }

    /// Una orden para Hyprland: desde la 0.55 se escriben en Lua; antes, con palabras.
    fn hypr(&self, lua: &str, old: &[&str]) {
        let ok = |args: &[&str]| out(self.command("hyprctl").arg("dispatch").args(args)).is_ok_and(|o| o.trim_ascii().eq_ignore_ascii_case(b"ok"));
        if !ok(&[lua]) {
            ok(old);
        }
    }

    /// Lo que cambia en el entorno de un programa para que su ventana salga
    /// aquí (`None`: quitarlo).
    pub fn env(&self) -> Vec<(&'static str, Option<String>)> {
        let Some(h) = &self.0 else { return vec![] };
        let path = |p: &Path| Some(p.to_string_lossy().into_owned());
        let mut v = vec![("HYPRLAND_INSTANCE_SIGNATURE", None), ("WAYLAND_DISPLAY", path(&h.display)), ("SWAYSOCK", path(&h.sock)), ("DISPLAY", h.x.clone())];
        // Con su propio D-Bus: si no, sus diálogos de abrir y guardar (los
        // pone el escritorio) saldrían en la pantalla del usuario.
        v.extend(h.bus.clone().map(|b| ("DBUS_SESSION_BUS_ADDRESS", Some(b))));
        v
    }

    /// Lo mismo, para ponérselo delante a una orden de shell.
    pub fn shell_env(&self) -> String {
        let q = |p: &str| format!("'{}'", p.replace('\'', "'\\''"));
        self.env().into_iter().map(|(k, v)| v.map_or(format!("unset {k}; "), |v| format!("export {k}={}; ", q(&v)))).collect()
    }

    /// Las ventanas a la vista, la de encima primero.
    fn windows(&self) -> Vec<Win> {
        let mut v = match self.desk() {
            Some(Desk::Hypr) => hypr_windows(&self.json("hyprctl", &["clients", "-j"]), &self.json("hyprctl", &["monitors", "-j"])),
            Some(Desk::Sway) => sway_windows(&self.json("swaymsg", &["-r", "-t", "get_tree"])),
            _ => vec![],
        };
        v.sort_by_key(|w| w.rank);
        v
    }

    /// Lo que ve el agente: la ventana del programa o, en la pantalla aparte,
    /// la pantalla entera (es toda suya: con sus menús y sus diálogos).
    pub fn view(&self, pid: u32) -> Option<Win> {
        let w = self.window(pid)?;
        Some(if self.is_hidden() { Win { area: [0, 0, SIZE.0, SIZE.1], ..w } } else { w })
    }

    /// La ventana del programa y dónde está. En la pantalla aparte, el trozo
    /// que ocupan todas las que tiene.
    pub fn window(&self, pid: u32) -> Option<Win> {
        if self.desk() == Some(Desk::X11) {
            return self.x_window(pid);
        }
        let mut all = self.windows();
        if !self.is_hidden() {
            let mine = family(pid);
            return all.into_iter().find(|w| mine.contains(&w.pid));
        }
        let mut first = if all.is_empty() { return None } else { all.remove(0) };
        for w in all {
            let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (first.area, w.area);
            let (x, y) = (ax.min(bx), ay.min(by));
            first.area = [x, y, (ax + aw).max(bx + bw) - x, (ay + ah).max(by + bh) - y];
        }
        // Lo que se salga de la pantalla no se ve.
        let [x, y, w, h] = first.area;
        let (x0, y0) = (x.max(0), y.max(0));
        first.area = [x0, y0, (x + w).min(SIZE.0) - x0, (y + h).min(SIZE.1) - y0];
        (first.area[2] > 0 && first.area[3] > 0).then_some(first)
    }

    fn x_window(&self, pid: u32) -> Option<Win> {
        family(pid).into_iter().find_map(|p| {
            let ids = out(Command::new("xdotool").args(["search", "--onlyvisible", "--pid", &p.to_string()])).ok()?;
            let id = String::from_utf8_lossy(&ids).lines().next()?.to_string();
            let g = out(Command::new("xdotool").args(["getwindowgeometry", "--shell", &id])).ok()?;
            let g = String::from_utf8_lossy(&g).into_owned();
            let n = |k: &str| g.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')?.trim().parse::<i64>().ok());
            Some(Win { id, pid: p, area: [n("X")?, n("Y")?, n("WIDTH")?, n("HEIGHT")?], floating: true, rank: 0 })
        })
    }

    #[cfg_attr(not(all(unix, not(target_os = "macos"), feature = "wayland")), allow(dead_code))]
    pub fn outputs(&self) -> Vec<Output> {
        match self.desk() {
            Some(Desk::Hypr) => hypr_outputs(&self.json("hyprctl", &["monitors", "-j"])),
            Some(Desk::Sway) => sway_outputs(&self.json("swaymsg", &["-r", "-t", "get_outputs"])),
            _ => vec![],
        }
    }

    /// Si el teclado lo tiene el programa (en la aparte, siempre es suyo).
    pub fn has_focus(&self, pid: u32) -> bool {
        match self.desk() {
            Some(Desk::X11) => {
                let id = out(Command::new("xdotool").arg("getactivewindow")).ok().map(|o| String::from_utf8_lossy(&o).trim().to_string());
                id.is_some() && id == self.x_window(pid).map(|w| w.id)
            }
            _ => {
                let first = self.windows().into_iter().find(|w| w.rank == 0);
                first.is_some_and(|w| self.is_hidden() || family(pid).contains(&w.pid))
            }
        }
    }

    /// Le da el teclado y la pone delante.
    pub fn focus(&self, w: &Win) {
        match self.desk() {
            Some(Desk::Hypr) => {
                let to = format!("address:{}", w.id);
                self.hypr(&format!("hl.dsp.focus({{ window = \"{to}\" }})"), &["focuswindow", &to]);
                if w.floating {
                    self.hypr(&format!("hl.dsp.window.alter_zorder({{ window = \"{to}\", mode = \"top\" }})"), &["alterzorder", &format!("top,{to}")]);
                }
            }
            Some(Desk::Sway) => drop(out(self.command("swaymsg").arg(format!("[con_id={}] focus", w.id)))),
            Some(Desk::X11) => drop(out(Command::new("xdotool").args(["windowactivate", "--sync", &w.id]))),
            None => {}
        }
    }

    /// Si en ese punto hay encima una ventana de otro programa.
    pub fn covered(&self, w: &Win, pid: u32, x: f64, y: f64) -> bool {
        if self.is_hidden() || w.floating {
            return false;
        }
        let mine = family(pid);
        self.windows().iter().any(|o| o.floating && !mine.contains(&o.pid) && o.has(x, y))
    }

    /// Si, tal como está (sin pasarla delante), la tapa otra ventana, aunque
    /// sea en parte.
    pub fn under(&self, w: &Win, pid: u32) -> bool {
        if self.is_hidden() {
            return false;
        }
        let mine = family(pid);
        let [x, y, w1, h1] = w.area.map(|n| n as f64);
        let spots = [(0.5, 0.5), (0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)];
        let over =
            |o: &Win| o.floating && !mine.contains(&o.pid) && (!w.floating || o.rank < w.rank) && spots.iter().any(|(i, j)| o.has(x + w1 * i, y + h1 * j));
        self.windows().iter().any(over)
    }

    /// Dónde tiene el usuario el ratón y el teclado, para devolvérselos.
    pub fn remember(&self) -> Back {
        if self.is_hidden() {
            return Back::default();
        }
        match self.desk() {
            Some(Desk::Hypr) => {
                let c = self.json("hyprctl", &["cursorpos", "-j"]);
                let w = self.json("hyprctl", &["activewindow", "-j"]);
                Back { win: w["address"].as_str().map(str::to_string), mouse: c["x"].as_f64().zip(c["y"].as_f64()) }
            }
            // (Sway no dice dónde está el ratón)
            Some(Desk::Sway) => Back { win: self.windows().into_iter().find(|w| w.rank == 0).map(|w| w.id), mouse: None },
            Some(Desk::X11) => {
                let o = |a: &[&str]| out(Command::new("xdotool").args(a)).ok().map(|o| String::from_utf8_lossy(&o).into_owned());
                let at = o(&["getmouselocation", "--shell"]).unwrap_or_default();
                let n = |k: &str| at.lines().find_map(|l| l.strip_prefix(k)?.parse::<f64>().ok());
                Back { win: o(&["getactivewindow"]).map(|w| w.trim().to_string()), mouse: n("X=").zip(n("Y=")) }
            }
            None => Back::default(),
        }
    }

    pub fn restore(&self, b: Back) {
        match self.desk() {
            Some(Desk::Hypr) => {
                if let Some(w) = b.win {
                    let to = format!("address:{w}");
                    self.hypr(&format!("hl.dsp.focus({{ window = \"{to}\" }})"), &["focuswindow", &to]);
                }
                // (después: al cambiar de ventana el ratón puede ir detrás)
                if let Some((x, y)) = b.mouse.map(|m| (m.0.round(), m.1.round())) {
                    self.hypr(&format!("hl.dsp.cursor.move({{ x = {x}, y = {y} }})"), &["movecursor", &x.to_string(), &y.to_string()]);
                }
            }
            Some(Desk::Sway) => {
                if let Some(w) = b.win {
                    let _ = out(self.command("swaymsg").arg(format!("[con_id={w}] focus")));
                }
            }
            Some(Desk::X11) => {
                if let Some(w) = b.win {
                    let _ = out(Command::new("xdotool").args(["windowactivate", &w]));
                }
                if let Some((x, y)) = b.mouse {
                    let _ = out(Command::new("xdotool").args(["mousemove", &x.to_string(), &y.to_string()]));
                }
            }
            None => {}
        }
    }

    /// Una captura (PNG) de esa ventana. Con `pick`, si no la hay, que el
    /// usuario la señale con el ratón.
    #[cfg(target_os = "macos")]
    pub fn capture(&self, _win: Option<&Win>, pick: bool) -> Result<Vec<u8>, String> {
        if !pick {
            return Err(tr("No se ve la ventana del programa").into_owned());
        }
        // Se pulsa en la ventana.
        let f = std::env::temp_dir().join(format!("cid-captura-{}.png", std::process::id()));
        let r = out(Command::new("screencapture").args(["-i", "-W", "-o", "-x"]).arg(&f)).and_then(|_| std::fs::read(&f).map_err(|_| String::new()));
        let _ = std::fs::remove_file(&f);
        r
    }

    /// Una captura (PNG) de esa ventana. Con `pick`, si no la hay, que el
    /// usuario la señale con el ratón.
    #[cfg(not(target_os = "macos"))]
    pub fn capture(&self, win: Option<&Win>, pick: bool) -> Result<Vec<u8>, String> {
        let have = crate::fsutil::have;
        let env = |k: &str| cfg!(unix) && std::env::var_os(k).is_some_and(|v| !v.is_empty());
        let lost = || tr("No se ve la ventana del programa").into_owned();
        if (env("WAYLAND_DISPLAY") || self.is_hidden()) && have("grim") {
            let area = match win {
                Some(w) => format!("{},{} {}x{}", w.area[0], w.area[1], w.area[2], w.area[3]),
                None if pick && !self.is_hidden() && have("slurp") => String::from_utf8_lossy(&out(&mut Command::new("slurp"))?).trim().to_string(),
                None => return Err(lost()),
            };
            return if area.is_empty() { Err(lost()) } else { out(self.command("grim").args(["-g", &area, "-"])) };
        }
        if !env("WAYLAND_DISPLAY") && env("DISPLAY") && have("import") {
            return match win {
                Some(w) => out(Command::new("import").args(["-window", &w.id, "png:-"])),
                None if pick => out(Command::new("import").arg("png:-")),
                None => Err(lost()),
            };
        }
        Err(tr("Aquí no sé hacer capturas: hazla tú y pégala en la caja (Ctrl+V)").into_owned())
    }
}

/// Dónde estaban el teclado y el ratón.
#[derive(Default, Debug)]
pub struct Back {
    win: Option<String>,
    mouse: Option<(f64, f64)>,
}

/// Lo que mide la pantalla aparte.
pub const SIZE: (i64, i64) = (1280, 800);

/// Lanza sway (y un D-Bus para él solo), y los cierra cuando se acaba su entrada.
const WATCH: &str = r#"
if [ -n "$2" ]; then dbus-daemon --session --nofork --nopidfile --address="$2" </dev/null >/dev/null 2>&1 & b=$!; fi
sway --unsupported-gpu -c "$1/config" </dev/null >"$1/log" 2>&1 & p=$!
echo $p >"$1/pid"
cat >/dev/null
kill $p $b 2>/dev/null
wait 2>/dev/null
rm -rf -- "$1"
"#;

/// La pantalla aparte: un sway sin monitor, con su carpeta. Lo vigila una
/// shell que lo cierra cuando se cierra su entrada: así acaba también si Cid
/// se cierra de golpe.
struct Hidden {
    child: Option<Child>,
    display: PathBuf,
    sock: PathBuf,
    bus: Option<String>,
    /// Para los programas que solo saben de X11 (si hay Xwayland).
    x: Option<String>,
}

impl Drop for Hidden {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            drop(c.stdin.take());
            crate::sys::reap(c);
        }
    }
}

impl Hidden {
    fn start() -> Result<Self, String> {
        // Si no hay tarjeta gráfica con la que dibujar, con el procesador.
        Self::launch(None).or_else(|_| Self::launch(Some("pixman")))
    }

    fn launch(renderer: Option<&str>) -> Result<Self, String> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Ruta corta: la de un socket no puede pasar de unas cien letras.
        let base = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = base.join(format!("cid-pantalla-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        make_private(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let conf = format!(
            "xwayland {}\ndefault_border none\ndefault_floating_border none\nfocus_follows_mouse no\nseat seat0 fallback true\n\
             output HEADLESS-1 resolution {w}x{h} position 0 0 scale 1\nfloating_maximum_size {w} x {h}\n\
             for_window [title=\".*\"] floating enable\nfor_window [app_id=\".*\"] floating enable\n\
             exec printf '%s\\n' \"$WAYLAND_DISPLAY\" \"$SWAYSOCK\" \"$DISPLAY\" > \"$XDG_RUNTIME_DIR/listo.tmp\" && mv \"$XDG_RUNTIME_DIR/listo.tmp\" \"$XDG_RUNTIME_DIR/listo\"\n",
            if crate::fsutil::have("Xwayland") { "enable" } else { "disable" },
            w = SIZE.0,
            h = SIZE.1,
        );
        std::fs::write(dir.join("config"), conf).map_err(|e| e.to_string())?;
        let mut c = Command::new("sh");
        let bus = crate::fsutil::have("dbus-daemon").then(|| format!("unix:path={}", dir.join("bus").display()));
        c.args(["-c", WATCH, "cid-pantalla"]).arg(&dir).arg(bus.as_deref().unwrap_or("")).env("XDG_RUNTIME_DIR", &dir);
        c.env("WLR_BACKENDS", "headless").env("WLR_LIBINPUT_NO_DEVICES", "1");
        for k in ["WAYLAND_DISPLAY", "DISPLAY", "SWAYSOCK", "HYPRLAND_INSTANCE_SIGNATURE"] {
            c.env_remove(k);
        }
        if let Some(b) = &bus {
            c.env("DBUS_SESSION_BUS_ADDRESS", b);
        }
        if let Some(r) = renderer {
            c.env("WLR_RENDERER", r);
        }
        let child = crate::procs::own_group(&mut c).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let mut me = Hidden { child: Some(child), display: PathBuf::new(), sock: PathBuf::new(), bus, x: None };
        let start = Instant::now();
        loop {
            if let Ok(t) = std::fs::read_to_string(dir.join("listo")) {
                let mut l = t.lines();
                me.display = dir.join(l.next().unwrap_or("wayland-1"));
                me.sock = PathBuf::from(l.next().unwrap_or_default());
                me.x = l.next().filter(|x| !x.is_empty()).map(str::to_string);
                return Ok(me);
            }
            // Se ha cerrado solo, o no arranca: al soltarlo se limpia.
            let gone = std::fs::read_to_string(dir.join("pid")).is_ok_and(|p| cfg!(target_os = "linux") && !Path::new("/proc").join(p.trim()).exists());
            if gone || start.elapsed() > Duration::from_secs(6) {
                let log = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
                return Err(log.lines().rev().find(|l| l.contains("[ERROR]")).unwrap_or("sway no arranca").trim().to_string());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Si aquí se puede tener una pantalla aparte.
pub fn can_hide() -> bool {
    let have = crate::fsutil::have;
    cfg!(all(target_os = "linux", feature = "wayland")) && have("sway") && have("swaymsg") && have("grim")
}

fn make_private(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encuentra_la_ventana() {
        let c = json!([
            {"address": "0x5", "pid": 5, "at": [0, 0], "size": [10, 10], "workspace": {"id": 1}, "mapped": true, "hidden": false, "focusHistoryID": 0},
            {"address": "0x7", "pid": 7, "at": [3, 4], "size": [50, 60], "workspace": {"id": 2}, "mapped": true, "hidden": false, "focusHistoryID": 1},
            {"address": "0x8", "pid": 8, "at": [1, 2], "size": [30, 40], "workspace": {"id": 1}, "mapped": true, "hidden": false, "floating": true, "focusHistoryID": 2}
        ]);
        let m = json!([{"name": "DP-1", "x": 100, "y": 0, "width": 3840, "height": 2160, "scale": 1.5, "transform": 1, "activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]);
        let v = hypr_windows(&c, &m);
        // En otro escritorio no se ve: se capturaría lo que haya encima.
        assert_eq!(v.iter().map(|w| w.pid).collect::<Vec<_>>(), [5, 8]);
        assert!(v[1].area == [1, 2, 30, 40] && v[1].floating && v[1].has(30.9, 41.0) && !v[1].has(31.0, 5.0));
        assert_eq!(hypr_outputs(&m), [Output { name: "DP-1".into(), area: [100.0, 0.0, 1440.0, 2560.0] }]);
        let t = json!({"nodes": [{"nodes": [{"id": 4, "pid": 7, "visible": true, "rect": {"x": 10, "y": 20, "width": 100, "height": 100}, "window_rect": {"x": 2, "y": 0, "width": 96, "height": 98}}],
            "floating_nodes": [{"id": 9, "pid": 8, "visible": true, "focused": true, "rect": {"x": 0, "y": 0, "width": 5, "height": 5}, "window_rect": {"x": 0, "y": 0, "width": 5, "height": 5}}, {"id": 1, "pid": 2, "visible": false}]}]});
        let v = sway_windows(&t);
        assert_eq!(
            v.iter().map(|w| (w.id.as_str(), w.pid, w.area, w.floating, w.rank)).collect::<Vec<_>>(),
            [("4", 7, [12, 20, 96, 98], false, 1), ("9", 8, [0, 0, 5, 5], true, 0)]
        );
        let o = json!([{"name": "eDP-1", "active": true, "rect": {"x": 0, "y": 0, "width": 800, "height": 600}}, {"name": "HDMI-A-1", "active": false, "rect": {"x": 0, "y": 0, "width": 0, "height": 0}}]);
        assert_eq!(sway_outputs(&o), [Output { name: "eDP-1".into(), area: [0.0, 0.0, 800.0, 600.0] }]);
    }
}
