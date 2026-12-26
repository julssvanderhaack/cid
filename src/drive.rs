//! Que el agente use el programa que está haciendo, como una persona: pulsar,
//! arrastrar, la rueda, escribir y las teclas en su ventana (`click` y
//! `type_text`), y mandarle texto y teclas si es de terminal (`send_input`).
//! Así prueba de verdad un juego, un formulario o un menú.
//!
//! Solo toca el programa que él ha lanzado con `run_app`. En la pantalla
//! aparte (`screen.rs`) no molesta a nadie; en la del usuario le da el teclado
//! a la ventana del programa, comprueba que lo tiene antes de cada trozo (si
//! no, estaría escribiendo en otro sitio) y al acabar deja el ratón y el
//! teclado donde estaban. Cada vez devuelve cómo ha quedado.
//!
//! En Wayland, con un ratón y un teclado virtuales (`drive/wl.rs`); en X11,
//! con xdotool.

#[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
pub mod wl;

use crate::screen::{Desk, Output, Place, Win};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Lo más que se escribe de una vez.
const LETTERS: usize = 2000;
/// Cada cuántas letras se mira si el programa sigue teniendo el teclado.
const CHUNK: usize = 40;

// ---- las teclas ----

/// Una tecla con nombre: el código que manda (evdev), la de egui (para la
/// terminal) y cómo la llama X11.
#[derive(Debug, PartialEq)]
pub struct Key {
    names: &'static [&'static str],
    pub code: u32,
    egui: egui::Key,
    x11: &'static str,
}

#[rustfmt::skip]
static KEYS: &[Key] = &[
    Key { names: &["enter", "return", "intro"], code: 28, egui: egui::Key::Enter, x11: "Return" },
    Key { names: &["escape", "esc"], code: 1, egui: egui::Key::Escape, x11: "Escape" },
    Key { names: &["tab", "tabulador"], code: 15, egui: egui::Key::Tab, x11: "Tab" },
    Key { names: &["space", "espacio"], code: 57, egui: egui::Key::Space, x11: "space" },
    Key { names: &["backspace", "retroceso"], code: 14, egui: egui::Key::Backspace, x11: "BackSpace" },
    Key { names: &["delete", "del", "supr"], code: 111, egui: egui::Key::Delete, x11: "Delete" },
    Key { names: &["insert", "ins"], code: 110, egui: egui::Key::Insert, x11: "Insert" },
    Key { names: &["up", "arrowup", "arriba"], code: 103, egui: egui::Key::ArrowUp, x11: "Up" },
    Key { names: &["down", "arrowdown", "abajo"], code: 108, egui: egui::Key::ArrowDown, x11: "Down" },
    Key { names: &["left", "arrowleft", "izquierda"], code: 105, egui: egui::Key::ArrowLeft, x11: "Left" },
    Key { names: &["right", "arrowright", "derecha"], code: 106, egui: egui::Key::ArrowRight, x11: "Right" },
    Key { names: &["home", "inicio"], code: 102, egui: egui::Key::Home, x11: "Home" },
    Key { names: &["end", "fin"], code: 107, egui: egui::Key::End, x11: "End" },
    Key { names: &["pageup", "page_up", "pgup", "prior", "repag"], code: 104, egui: egui::Key::PageUp, x11: "Prior" },
    Key { names: &["pagedown", "page_down", "pgdn", "next", "avpag"], code: 109, egui: egui::Key::PageDown, x11: "Next" },
    Key { names: &["f1"], code: 59, egui: egui::Key::F1, x11: "F1" },
    Key { names: &["f2"], code: 60, egui: egui::Key::F2, x11: "F2" },
    Key { names: &["f3"], code: 61, egui: egui::Key::F3, x11: "F3" },
    Key { names: &["f4"], code: 62, egui: egui::Key::F4, x11: "F4" },
    Key { names: &["f5"], code: 63, egui: egui::Key::F5, x11: "F5" },
    Key { names: &["f6"], code: 64, egui: egui::Key::F6, x11: "F6" },
    Key { names: &["f7"], code: 65, egui: egui::Key::F7, x11: "F7" },
    Key { names: &["f8"], code: 66, egui: egui::Key::F8, x11: "F8" },
    Key { names: &["f9"], code: 67, egui: egui::Key::F9, x11: "F9" },
    Key { names: &["f10"], code: 68, egui: egui::Key::F10, x11: "F10" },
    Key { names: &["f11"], code: 87, egui: egui::Key::F11, x11: "F11" },
    Key { names: &["f12"], code: 88, egui: egui::Key::F12, x11: "F12" },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Key(&'static Key),
    Char(char),
}

/// Unas teclas a la vez: «ctrl+s», «enter», «right+space», «shift».
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub keys: Vec<Press>,
}

pub fn chord(s: &str) -> Result<Chord, String> {
    let t = s.trim();
    // El propio «+»: solo, o detrás de otra tecla («ctrl++»).
    let parts: Vec<&str> = match t.strip_suffix('+') {
        Some("") => vec!["+"],
        Some(rest) if rest.ends_with('+') => rest[..rest.len() - 1].split('+').chain(["+"]).collect(),
        _ => t.split('+').collect(),
    };
    let mut c = Chord::default();
    for p in parts {
        let low = p.trim().to_lowercase();
        match low.as_str() {
            "ctrl" | "control" => c.ctrl = true,
            "alt" | "option" => c.alt = true,
            "shift" | "mayus" | "mayús" => c.shift = true,
            "super" | "meta" | "win" | "windows" | "cmd" | "command" => return Err("las teclas con Super son del escritorio, no del programa".into()),
            _ => {
                let mut one = p.trim().chars();
                let key = KEYS.iter().find(|k| k.names.contains(&low.as_str())).map(Press::Key);
                let char = one.next().filter(|c| one.next().is_none() && !c.is_control()).map(Press::Char);
                c.keys.push(key.or(char).ok_or_else(|| format!("no conozco la tecla «{s}» (por ejemplo: enter, escape, up, f5, ctrl+s, right+space)"))?);
            }
        }
    }
    if c.ctrl || c.alt || c.shift {
        // «Ctrl+S» es Ctrl y la tecla S, no también Mayús.
        for k in &mut c.keys {
            if let Press::Char(l) = k {
                *l = l.to_lowercase().next().unwrap_or(*l);
            }
        }
    }
    let fkey = |k: &Press| matches!(k, Press::Key(k) if k.names[0].starts_with('f') && k.names[0].len() < 4);
    if c.ctrl && c.alt && (c.keys.iter().any(fkey) || c.keys.iter().any(|k| matches!(k, Press::Key(k) if k.names[0] == "delete" || k.names[0] == "backspace")))
    {
        return Err(format!("«{s}» es del sistema, no del programa"));
    }
    Ok(c)
}

/// Dónde está una letra en el teclado de Estados Unidos: el código de su
/// tecla (evdev) y si hace falta Mayús.
pub fn us(c: char) -> Option<(u32, bool)> {
    const ROWS: [(u32, &str, &str); 4] =
        [(2, "1234567890-=", "!@#$%^&*()_+"), (16, "qwertyuiop[]", "QWERTYUIOP{}"), (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"), (43, "\\zxcvbnm,./", "|ZXCVBNM<>?")];
    match c {
        ' ' => return Some((57, false)),
        '\n' => return Some((28, false)),
        '\t' => return Some((15, false)),
        _ => {}
    }
    ROWS.iter().find_map(|(from, low, up)| {
        let at = |row: &str| row.chars().position(|r| r == c).map(|i| from + i as u32);
        at(low).map(|k| (k, false)).or_else(|| at(up).map(|k| (k, true)))
    })
}

/// Lo que mandan esas teclas a un programa de terminal.
fn chord_bytes(c: &Chord, app_cursor: bool) -> Result<Vec<u8>, String> {
    let [key] = c.keys.as_slice() else { return Err("en la terminal, las teclas van de una en una".into()) };
    let none = || "esa tecla no existe en una terminal".to_string();
    match key {
        Press::Key(k) => {
            let m = egui::Modifiers { ctrl: c.ctrl, alt: c.alt, shift: c.shift, ..Default::default() };
            if k.names[0] == "space" && !c.ctrl {
                return Ok(if c.alt { vec![0x1b, b' '] } else { vec![b' '] });
            }
            crate::terminal::key_bytes(k.egui, m, app_cursor).ok_or_else(none)
        }
        Press::Char(l) => {
            let mut v = if c.alt { vec![0x1b] } else { vec![] };
            if c.ctrl {
                v.push(match l {
                    'a'..='z' => *l as u8 & 0x1f,
                    '[' => 0x1b,
                    '\\' => 0x1c,
                    ']' => 0x1d,
                    '-' | '_' | '/' => 0x1f,
                    _ => return Err(none()),
                });
            } else {
                let up: String = if c.shift { l.to_uppercase().collect() } else { l.to_string() };
                v.extend(up.as_bytes());
            }
            Ok(v)
        }
    }
}

/// Lo que hay que ir mandándole a un programa de terminal, a trozos: el texto
/// y cada tecla por separado (Escape y otra seguidas parecerían Alt).
pub fn term_input(args: &Value, app_cursor: bool) -> Result<Vec<Vec<u8>>, String> {
    let (text, keys) = said(args)?;
    let mut v = vec![];
    if !text.is_empty() {
        v.push(text.replace("\r\n", "\n").replace('\n', "\r").into_bytes());
    }
    for k in &keys {
        v.push(chord_bytes(k, app_cursor)?);
    }
    Ok(v)
}

/// El texto y las teclas que pide.
fn said(args: &Value) -> Result<(String, Vec<Chord>), String> {
    let text = args["text"].as_str().unwrap_or("").to_string();
    let keys = match &args["keys"] {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(chord).collect::<Result<Vec<_>, _>>()?,
        Value::String(s) if !s.is_empty() => vec![chord(s)?],
        _ => vec![],
    };
    if text.is_empty() && keys.is_empty() {
        return Err("falta «text» o «keys»".into());
    }
    if text.chars().count() > LETTERS || keys.len() > 200 {
        return Err(format!("es demasiado de una vez (como mucho {LETTERS} letras y 200 teclas)"));
    }
    if let Some(c) = text.chars().find(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r')) {
        return Err(format!("en «text» no pueden ir teclas (hay un carácter U+{:04X}): ponlas en «keys»", c as u32));
    }
    Ok((text, keys))
}

// ---- lo que se hace ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    pub fn code(self) -> u32 {
        match self {
            Button::Left => 272,
            Button::Right => 273,
            Button::Middle => 274,
        }
    }

    fn x11(self) -> &'static str {
        match self {
            Button::Left => "1",
            Button::Middle => "2",
            Button::Right => "3",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// En los puntos de la última imagen.
    Click {
        at: (f64, f64),
        button: Button,
        times: u32,
    },
    Drag {
        from: (f64, f64),
        to: (f64, f64),
        button: Button,
    },
    /// Dientes de la rueda (más de 0: hacia abajo).
    Wheel {
        at: (f64, f64),
        by: i32,
    },
    Hover {
        at: (f64, f64),
    },
    Type {
        text: String,
        keys: Vec<Chord>,
        hold: Duration,
    },
}

impl Act {
    pub fn click(a: &Value) -> Result<Self, String> {
        let n = |k: &str| a[k].as_f64().filter(|n| n.is_finite());
        let at = n("x").zip(n("y")).ok_or("faltan «x» e «y»: el sitio, en la última imagen de su ventana")?;
        let times = a["times"].as_u64().unwrap_or(1).clamp(1, 50) as u32;
        let button = match a["button"].as_str().unwrap_or("left") {
            "left" => Button::Left,
            "right" => Button::Right,
            "middle" => Button::Middle,
            "wheel_up" => return Ok(Act::Wheel { at, by: -(times as i32) }),
            "wheel_down" => return Ok(Act::Wheel { at, by: times as i32 }),
            "none" => return Ok(Act::Hover { at }),
            b => return Err(format!("no conozco el botón «{b}» (left, right, middle, wheel_up, wheel_down o none)")),
        };
        Ok(match n("to_x").zip(n("to_y")) {
            Some(to) => Act::Drag { from: at, to, button },
            None => Act::Click { at, button, times: times.min(3) },
        })
    }

    pub fn typing(a: &Value) -> Result<Self, String> {
        let (text, keys) = said(a)?;
        Ok(Act::Type { text, keys, hold: Duration::from_millis(a["hold_ms"].as_u64().unwrap_or(0).min(10_000)) })
    }
}

/// La última imagen que se le ha dado: lo que mide y qué trozo de pantalla era.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub size: [u32; 2],
    pub area: [i64; 4],
}

impl Seen {
    /// Ese punto de la imagen, en la pantalla (la ventana puede haberse movido).
    fn point(&self, now: &Win, at: (f64, f64)) -> Result<(f64, f64), String> {
        if self.area[2..] != now.area[2..] {
            return Err("la ventana ha cambiado de tamaño desde la última imagen: vuelve a mirarla con screenshot".into());
        }
        let [w, h] = self.size.map(f64::from);
        if !(0.0..w).contains(&at.0) || !(0.0..h).contains(&at.1) {
            return Err(format!("({}, {}) cae fuera de la última imagen, que es de {w}×{h}", at.0, at.1));
        }
        let [x, y, aw, ah] = now.area.map(|n| n as f64);
        Ok((x + (at.0 + 0.5) / w * aw, y + (at.1 + 0.5) / h * ah))
    }
}

/// Dónde se ve el programa y con qué se maneja.
#[derive(Clone, Default)]
pub struct Stage {
    pub place: Place,
    seen: Arc<Mutex<Option<Seen>>>,
    #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
    hands: Arc<Mutex<Option<wl::Hands>>>,
}

/// Si aquí se puede manejar la ventana de un programa (en esta pantalla o en una aparte).
pub fn can() -> bool {
    crate::screen::can_hide() || matches!((Place::default().desk(), cfg!(feature = "wayland")), (Some(Desk::X11), _) | (Some(_), true))
}

const LOST: &str = "No se ve la ventana del programa: puede estar arrancando todavía, estar en otro escritorio o no tener ventana (entonces usa send_input)";

/// Al soltarlo, el ratón y el teclado vuelven a donde los tenía el usuario.
struct GiveBack<'a>(&'a Place, Option<crate::screen::Back>);

impl Drop for GiveBack<'_> {
    fn drop(&mut self) {
        if let Some(b) = self.1.take() {
            self.0.restore(b);
        }
    }
}

impl Stage {
    pub fn hidden() -> Result<Self, String> {
        Ok(Self { place: Place::hidden()?, ..Default::default() })
    }

    /// Una imagen de cómo está el programa, para el agente, a ese fichero.
    pub fn look(&self, pid: u32, to: PathBuf) -> Result<PathBuf, String> {
        let win = self.place.view(pid);
        if win.is_none() && self.place.desk().is_some() {
            return Err(LOST.into());
        }
        let (png, size) = crate::shot::finish(&self.place.capture(win.as_ref(), false)?, &[])?;
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = win.map(|w| Seen { size, area: w.area });
        crate::fsutil::write_atomic(&to, &png).map_err(|e| e.to_string())?;
        Ok(to)
    }

    /// Lo hace (tarda: no en el hilo que dibuja). Con `look`, deja ahí la
    /// imagen de cómo queda al cabo de `wait`.
    pub fn act(&self, pid: u32, act: &Act, wait: Duration, look: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
        let win = self.place.view(pid).ok_or(LOST)?;
        let mut hands = self.grab()?;
        let _back = GiveBack(&self.place, (!self.place.is_hidden()).then(|| self.place.remember()));
        self.front(&win, pid)?;
        let r = self.perform(&mut hands, &win, pid, act);
        if r.is_err() {
            // Por si es que se ha cortado la conexión: la próxima, otra.
            hands.unplug();
        }
        r?;
        std::thread::sleep(wait);
        look.map(|to| self.look(pid, to)).transpose()
    }

    /// La ventana, delante y con el teclado.
    fn front(&self, win: &Win, pid: u32) -> Result<(), String> {
        let start = Instant::now();
        while !self.place.has_focus(pid) {
            if start.elapsed() > Duration::from_millis(1500) {
                return Err("no se le ha podido dar el teclado a la ventana del programa".into());
            }
            self.place.focus(win);
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }

    fn perform(&self, hands: &mut Grip, win: &Win, pid: u32, act: &Act) -> Result<(), String> {
        let seen = *self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let point = |at: (f64, f64)| {
            let (x, y) = seen.ok_or("mira antes la ventana con screenshot: el sitio se dice en los puntos de su imagen")?.point(win, at)?;
            if self.place.covered(win, pid, x, y) {
                return Err("otra ventana del usuario tapa ese sitio (con run_app y «hidden» no pasa)".to_string());
            }
            Ok((x, y))
        };
        let nap = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
        match act {
            Act::Hover { at } => hands.aim(point(*at)?),
            Act::Click { at, button, times } => {
                let p = point(*at)?;
                // Llega de lado, como una mano: hay quien solo mira si se mueve.
                hands.aim((p.0 - 2.0, p.1 - 1.0))?;
                hands.aim(p)?;
                nap(40);
                for _ in 0..*times {
                    hands.button(*button, true)?;
                    hands.button(*button, false)?;
                }
                Ok(())
            }
            Act::Drag { from, to, button } => {
                let (a, b) = (point(*from)?, point(*to)?);
                hands.aim(a)?;
                nap(40);
                hands.button(*button, true)?;
                let mut r = Ok(());
                for i in 1..=20 {
                    let k = i as f64 / 20.0;
                    r = r.and_then(|_| hands.aim((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)));
                }
                nap(60);
                hands.button(*button, false)?;
                r
            }
            Act::Wheel { at, by } => {
                hands.aim(point(*at)?)?;
                (0..by.abs()).try_for_each(|_| hands.wheel(by.signum()))
            }
            Act::Type { text, keys, hold } => {
                let letters: Vec<char> = text.replace("\r\n", "\n").chars().collect();
                let mine = |done: usize| {
                    let left = || {
                        format!("el programa ya no tiene el teclado (se ha cerrado, o el usuario está en otra ventana): se ha parado después de {done} letras")
                    };
                    self.place.has_focus(pid).then_some(()).ok_or_else(left)
                };
                let mut done = 0;
                for part in chunks(&letters) {
                    mine(done)?;
                    hands.text(&part)?;
                    done += part.chars().count();
                }
                for k in keys {
                    mine(done)?;
                    hands.chord(k, *hold)?;
                }
                Ok(())
            }
        }
    }
}

/// En trozos de `CHUNK` letras y con pocas distintas de fuera del teclado.
fn chunks(letters: &[char]) -> Vec<String> {
    let mut v = vec![String::new()];
    let mut odd: Vec<char> = vec![];
    for c in letters {
        if us(*c).is_none() && !odd.contains(c) {
            odd.push(*c);
        }
        if odd.len() > 12 || v.last().is_some_and(|l| l.chars().count() >= CHUNK) {
            v.push(String::new());
            odd = if us(*c).is_none() { vec![*c] } else { vec![] };
        }
        v.last_mut().expect("hay al menos uno").push(*c);
    }
    v.retain(|t| !t.is_empty());
    v
}

/// Las manos: las virtuales de Wayland o xdotool.
enum Grip<'a> {
    #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
    Wayland(std::sync::MutexGuard<'a, Option<wl::Hands>>, Vec<Output>),
    X11(std::marker::PhantomData<&'a Output>),
}

fn xdo(args: &[&str]) -> Result<(), String> {
    crate::screen::out(Command::new("xdotool").args(args)).map(drop)
}

impl Stage {
    fn grab(&self) -> Result<Grip<'_>, String> {
        match self.place.desk() {
            Some(Desk::X11) => Ok(Grip::X11(std::marker::PhantomData)),
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Some(_) => {
                let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
                if h.is_none() {
                    *h = Some(wl::Hands::new(self.place.socket())?);
                }
                Ok(Grip::Wayland(h, self.place.outputs()))
            }
            _ => Err("en este escritorio no sé pulsar ni escribir en la ventana de un programa: pídele al usuario que lo pruebe".into()),
        }
    }
}

impl Grip<'_> {
    fn unplug(&mut self) {
        #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
        if let Grip::Wayland(h, _) = self {
            **h = None;
        }
    }

    fn aim(&mut self, (x, y): (f64, f64)) -> Result<(), String> {
        match self {
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Grip::Wayland(h, outputs) => {
                let o = outputs.iter().find(|o| o.has(x, y)).ok_or("ese sitio de la ventana se sale de la pantalla")?;
                h.as_mut().ok_or("sin ratón")?.aim(o, x, y)
            }
            Grip::X11(_) => xdo(&["mousemove", &(x.round() as i64).to_string(), &(y.round() as i64).to_string()]),
        }
    }

    fn button(&mut self, b: Button, down: bool) -> Result<(), String> {
        match self {
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Grip::Wayland(h, _) => h.as_mut().ok_or("sin ratón")?.button(b, down),
            Grip::X11(_) => xdo(&[if down { "mousedown" } else { "mouseup" }, b.x11()]),
        }
    }

    fn wheel(&mut self, by: i32) -> Result<(), String> {
        match self {
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Grip::Wayland(h, _) => h.as_mut().ok_or("sin ratón")?.wheel(by),
            Grip::X11(_) => xdo(&["click", if by > 0 { "5" } else { "4" }]),
        }
    }

    fn text(&mut self, t: &str) -> Result<(), String> {
        match self {
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Grip::Wayland(h, _) => h.as_mut().ok_or("sin teclado")?.text(t),
            Grip::X11(_) => xdo(&["type", "--delay", "12", "--", t]),
        }
    }

    fn chord(&mut self, c: &Chord, hold: Duration) -> Result<(), String> {
        match self {
            #[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
            Grip::Wayland(h, _) => h.as_mut().ok_or("sin teclado")?.chord(c, hold),
            Grip::X11(_) => {
                let mods = [(c.ctrl, "ctrl"), (c.alt, "alt"), (c.shift, "shift")].into_iter().filter(|m| m.0).map(|m| m.1.to_string());
                let name = |k: &Press| match k {
                    Press::Key(k) => k.x11.to_string(),
                    Press::Char(c) => format!("U{:04X}", *c as u32),
                };
                let keys: Vec<String> = mods.chain(c.keys.iter().map(name)).collect();
                let r = keys.iter().try_for_each(|k| xdo(&["keydown", k]));
                std::thread::sleep(hold.max(Duration::from_millis(25)));
                // Todas, aunque alguna falle: que no se quede ninguna pulsada.
                keys.iter().rev().map(|k| xdo(&["keyup", k])).fold(r, |r, x| r.and(x))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(n: &str) -> Press {
        Press::Key(KEYS.iter().find(|k| k.names.contains(&n)).unwrap())
    }

    #[test]
    fn las_teclas_por_su_nombre() {
        assert_eq!(chord("enter"), Ok(Chord { keys: vec![key("return")], ..Default::default() }));
        assert_eq!(chord("Ctrl+S"), Ok(Chord { ctrl: true, keys: vec![Press::Char('s')], ..Default::default() }));
        assert_eq!(chord("ctrl++"), Ok(Chord { ctrl: true, keys: vec![Press::Char('+')], ..Default::default() }));
        assert_eq!(chord("+").unwrap().keys, [Press::Char('+')]);
        assert_eq!(chord("A").unwrap().keys, [Press::Char('A')]);
        assert_eq!(chord("right + space").unwrap().keys, [key("right"), key("space")]);
        assert_eq!(chord("shift"), Ok(Chord { shift: true, ..Default::default() }));
        for bad in ["super+q", "ctrl+alt+f2", "ctrl+alt+delete", "patata", "", "ctrl+"] {
            assert!(chord(bad).is_err(), "{bad}");
        }
        // Todas las letras del teclado, cada una en su tecla.
        assert_eq!((us('a'), us('A'), us('/'), us('~'), us('ñ')), (Some((30, false)), Some((30, true)), Some((53, false)), Some((41, true)), None));
        assert!((' '..='~').all(|c| us(c).is_some()));
    }

    #[test]
    fn a_una_terminal_le_llegan_bytes() {
        let b = |a: Value| term_input(&a, false).unwrap();
        assert_eq!(b(json!({"text": "sí\nno", "keys": ["enter"]})), [b"s\xc3\xad\rno".to_vec(), b"\r".to_vec()]);
        assert_eq!(
            b(json!({"keys": ["down", "ctrl+c", "alt+x", "shift+a", "space", "escape", "f5"]})),
            [&b"\x1b[B"[..], b"\x03", b"\x1bx", b"A", b" ", b"\x1b", b"\x1b[15~"]
        );
        assert_eq!(term_input(&json!({"keys": ["up"]}), true).unwrap(), [b"\x1bOA"]);
        assert!(term_input(&json!({}), false).is_err() && term_input(&json!({"keys": ["a+b"]}), false).is_err());
        // Un escape escondido en el texto podría hacer cualquier cosa en la terminal.
        assert!(term_input(&json!({"text": "\u{1b}]52;c;aGk=\u{7}"}), false).is_err());
    }

    #[test]
    fn del_punto_de_la_imagen_al_de_la_pantalla() {
        let win = Win::sample;
        let s = Seen { size: [800, 600], area: [10, 20, 400, 300] };
        assert_eq!(s.point(&win([10, 20, 400, 300]), (0.0, 0.0)), Ok((10.25, 20.25)));
        // La han movido: va con ella.
        assert_eq!(s.point(&win([110, 220, 400, 300]), (799.0, 599.0)), Ok((509.75, 519.75)));
        assert!(s.point(&win([10, 20, 401, 300]), (0.0, 0.0)).unwrap_err().contains("tamaño"));
        assert!(s.point(&win([10, 20, 400, 300]), (800.0, 0.0)).is_err() && s.point(&win([10, 20, 400, 300]), (-1.0, 0.0)).is_err());
        assert_eq!(Act::click(&json!({"x": 3, "y": 4, "times": 2})), Ok(Act::Click { at: (3.0, 4.0), button: Button::Left, times: 2 }));
        assert_eq!(Act::click(&json!({"x": 3, "y": 4, "button": "wheel_up", "times": 5})), Ok(Act::Wheel { at: (3.0, 4.0), by: -5 }));
        assert_eq!(Act::click(&json!({"x": 1, "y": 1, "to_x": 5, "to_y": 6})), Ok(Act::Drag { from: (1.0, 1.0), to: (5.0, 6.0), button: Button::Left }));
        assert!(Act::click(&json!({"x": 1})).is_err() && Act::click(&json!({"x": 1, "y": 1, "button": "otro"})).is_err());
    }

    #[test]
    fn el_texto_va_a_trozos() {
        let v: Vec<char> = "abcdefghijklmnñopqrstuvwxyz ".repeat(10).chars().collect();
        let c = chunks(&v);
        assert!(c.iter().all(|t| t.chars().count() <= CHUNK) && c.concat().chars().eq(v.iter().copied()));
        // Nunca más letras de fuera de las que caben en las teclas de más.
        let greek: Vec<char> = ('α'..='ω').chain('а'..='я').collect();
        let c = chunks(&greek);
        assert!(c.iter().all(|t| t.chars().count() <= 12) && c.concat().chars().eq(greek.iter().copied()));
        assert!(chunks(&[]).is_empty());
    }
}
