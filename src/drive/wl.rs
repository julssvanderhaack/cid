//! El ratón y el teclado virtuales, hablando con el compositor de Wayland
//! (Hyprland, Sway y los de su familia). Van por una conexión propia: la de
//! la ventana de Cid no se entera.
//!
//! El teclado tiene su propio mapa, el de Estados Unidos: cada tecla manda el
//! código que mandaría la de verdad (los juegos miran eso y no la letra), y
//! las letras que ese teclado no tiene (ñ, á, €…) van en las teclas de F13 a
//! F24, que casi nadie usa.

use super::{us, Button, Chord, Press};
use crate::screen::Output;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::{wl_pointer, wl_registry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as KeyManager;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Keyboard;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as MouseManager;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Mouse;

/// La primera de las teclas que se quedan con las letras de fuera del mapa
/// (F13 en evdev), y cuántas hay.
const SPARE: u32 = 183;
pub const SPARES: usize = 12;

/// Los monitores, con su nombre.
#[derive(Default)]
struct State(Vec<(WlOutput, String)>);

macro_rules! deaf {
    ($($t:ty),*) => {
        $(impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        })*
    };
}
deaf!(WlSeat, KeyManager, Keyboard, MouseManager, Mouse);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlOutput, ()> for State {
    fn event(s: &mut Self, o: &WlOutput, e: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = e {
            s.0.push((o.clone(), name));
        }
    }
}

/// Se quedan enchufados mientras dura el programa: a los recién puestos se les
/// puede perder la primera tecla.
pub struct Hands {
    queue: EventQueue<State>,
    state: State,
    seat: WlSeat,
    mice: MouseManager,
    mouse: Option<(String, Mouse)>,
    keyboard: Keyboard,
    /// Las letras que hay ahora en las teclas de más.
    spare: Vec<char>,
    start: Instant,
}

impl Drop for Hands {
    fn drop(&mut self) {
        self.keyboard.destroy();
        if let Some((_, m)) = self.mouse.take() {
            m.destroy();
        }
        let _ = self.queue.flush();
    }
}

/// El mapa del teclado, con esas letras en las teclas de más.
pub fn keymap(spare: &[char]) -> String {
    let extra: String = spare.iter().enumerate().map(|(i, c)| format!("key <FK{}> {{ [ U{:04X} ] }};\n", 13 + i, *c as u32)).collect();
    format!(
        "xkb_keymap {{\nxkb_keycodes {{ include \"evdev+aliases(qwerty)\" }};\nxkb_types {{ include \"complete\" }};\n\
         xkb_compat {{ include \"complete\" }};\nxkb_symbols {{ include \"pc+us+inet(evdev)\"\n{extra}}};\n}};\n"
    )
}

impl Hands {
    pub fn new(socket: Option<&Path>) -> Result<Self, String> {
        let conn = match socket {
            Some(p) => Connection::from_socket(UnixStream::connect(p).map_err(|e| e.to_string())?),
            None => Connection::connect_to_env(),
        };
        let conn = conn.map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let no = |_| "este escritorio no deja a otros programas mover el ratón ni escribir".to_string();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).map_err(no)?;
        let mice: MouseManager = globals.bind(&qh, 2..=2, ()).map_err(no)?;
        let keys: KeyManager = globals.bind(&qh, 1..=1, ()).map_err(no)?;
        let outputs: Vec<(u32, u32)> = globals.contents().with_list(|l| l.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect());
        for (name, version) in outputs {
            globals.registry().bind::<WlOutput, _, _>(name, version.min(4), &qh, ());
        }
        let keyboard = keys.create_virtual_keyboard(&seat, &qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        let mut me = Self { queue, state, seat, mice, mouse: None, keyboard, spare: vec![], start: Instant::now() };
        me.set_keymap(vec![])?;
        me.nap(120)?;
        Ok(me)
    }

    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    /// Manda lo que haya y espera (así va llegando en orden y a paso de persona).
    fn nap(&mut self, ms: u64) -> Result<(), String> {
        self.queue.roundtrip(&mut self.state).map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(ms));
        Ok(())
    }

    fn set_keymap(&mut self, spare: Vec<char>) -> Result<(), String> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map_or_else(std::env::temp_dir, Into::into);
        let path = base.join(format!("cid-teclas-{}-{n}", std::process::id()));
        // El compositor lo lee por el fichero abierto: el nombre ya no hace falta.
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path);
        let _ = std::fs::remove_file(&path);
        let text = keymap(&spare) + "\0";
        let mut file = file.map_err(|e| e.to_string())?;
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        self.keyboard.keymap(1, file.as_fd(), text.len() as u32);
        self.keyboard.modifiers(0, 0, 0, 0);
        self.spare = spare;
        self.nap(40)
    }

    /// Que estén a mano todas las letras de `text` (con `SPARES` de fuera como mucho).
    fn reach(&mut self, text: impl Iterator<Item = char>) -> Result<(), String> {
        let mut need: Vec<char> = text.filter(|c| us(*c).is_none()).collect();
        need.sort_unstable();
        need.dedup();
        if need.iter().all(|c| self.spare.contains(c)) {
            return Ok(());
        }
        need.truncate(SPARES);
        self.set_keymap(need)?;
        // Los programas de X11 tardan un momento en enterarse.
        self.nap(80)
    }

    fn code(&self, c: char) -> Result<(u32, bool), String> {
        let spare = || self.spare.iter().position(|s| *s == c).map(|i| (SPARE + i as u32, false));
        us(c).or_else(spare).ok_or_else(|| format!("no sé escribir «{c}»"))
    }

    fn mouse(&self) -> Result<Mouse, String> {
        self.mouse.as_ref().map(|m| m.1.clone()).ok_or_else(|| "el ratón aún no está en ningún sitio".into())
    }

    /// Lleva el ratón a ese punto del escritorio (cada monitor tiene el suyo).
    pub fn aim(&mut self, output: &Output, x: f64, y: f64) -> Result<(), String> {
        if self.mouse.as_ref().is_none_or(|m| m.0 != output.name) {
            if let Some((_, old)) = self.mouse.take() {
                old.destroy();
            }
            let out = self.state.0.iter().find(|o| o.1 == output.name).map(|o| o.0.clone()).ok_or("ese monitor se acaba de enchufar: vuelve a intentarlo")?;
            let m = self.mice.create_virtual_pointer_with_output(Some(&self.seat), Some(&out), &self.queue.handle(), ());
            self.mouse = Some((output.name.clone(), m));
            self.nap(60)?;
        }
        let m = self.mouse()?;
        let [ox, oy, w, h] = output.area;
        // En centésimas de punto: caben las fracciones de los monitores con escala.
        let part = |v: f64, size: f64| (v.clamp(0.0, size - 1.0) * 100.0).round() as u32;
        m.motion_absolute(self.time(), part(x - ox, w), part(y - oy, h), (w * 100.0) as u32, (h * 100.0) as u32);
        m.frame();
        self.nap(12)
    }

    pub fn button(&mut self, b: Button, down: bool) -> Result<(), String> {
        let m = self.mouse()?;
        let state = if down { wl_pointer::ButtonState::Pressed } else { wl_pointer::ButtonState::Released };
        m.button(self.time(), b.code(), state);
        m.frame();
        self.nap(35)
    }

    /// La rueda, un diente (`by` 1: hacia abajo).
    pub fn wheel(&mut self, by: i32) -> Result<(), String> {
        let m = self.mouse()?;
        m.axis_source(wl_pointer::AxisSource::Wheel);
        m.axis_discrete(self.time(), wl_pointer::Axis::VerticalScroll, 15.0 * by as f64, by);
        m.frame();
        self.nap(35)
    }

    fn key(&mut self, code: u32, down: bool) -> Result<(), String> {
        self.keyboard.key(self.time(), code, down as u32);
        self.nap(8)
    }

    /// Pulsa esas teclas a la vez, las aguanta y las suelta.
    pub fn chord(&mut self, c: &Chord, hold: Duration) -> Result<(), String> {
        self.reach(c.keys.iter().filter_map(|k| if let Press::Char(c) = k { Some(*c) } else { None }))?;
        let mut codes = vec![];
        let mut shift = c.shift;
        for k in &c.keys {
            codes.push(match k {
                Press::Key(k) => k.code,
                Press::Char(c) => {
                    let (code, up) = self.code(*c)?;
                    shift |= up;
                    code
                }
            });
        }
        // (el bit con que lo cuenta XKB y su tecla)
        let mods: Vec<(u32, u32)> = [(c.ctrl, 4, 29), (c.alt, 8, 56), (shift, 1, 42)].iter().filter(|m| m.0).map(|m| (m.1, m.2)).collect();
        for m in &mods {
            self.key(m.1, true)?;
        }
        self.keyboard.modifiers(mods.iter().map(|m| m.0).sum(), 0, 0, 0);
        for code in &codes {
            self.key(*code, true)?;
        }
        // Pase lo que pase, que no se quede ninguna pulsada.
        let slept = self.nap(hold.as_millis().max(25) as u64);
        for code in codes.iter().rev() {
            let _ = self.key(*code, false);
        }
        for m in mods.iter().rev() {
            let _ = self.key(m.1, false);
        }
        self.keyboard.modifiers(0, 0, 0, 0);
        slept.and_then(|_| self.nap(20))
    }

    /// Escribe un trozo de texto (con `SPARES` letras de fuera como mucho).
    pub fn text(&mut self, t: &str) -> Result<(), String> {
        self.reach(t.chars())?;
        for c in t.chars() {
            let (code, shift) = self.code(c)?;
            if shift {
                self.key(42, true)?;
                self.keyboard.modifiers(1, 0, 0, 0);
            }
            self.key(code, true)?;
            let _ = self.key(code, false);
            if shift {
                let _ = self.key(42, false);
                self.keyboard.modifiers(0, 0, 0, 0);
            }
        }
        self.nap(10)
    }
}
