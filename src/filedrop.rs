//! Soltar ficheros en la ventana en Wayland. La librería de ventanas (winit
//! 0.30) solo lo cuenta en X11, así que se pide aparte al compositor con
//! `wl_data_device`, por la misma conexión de la ventana pero con una cola de
//! eventos propia, igual que el pellizco (gestures.rs). Aquí hace falta
//! además un hilo: mientras se arrastra algo por encima, la ventana no
//! recibe nada del ratón ni se redibuja, y hay que contestar al compositor
//! en el momento para que deje soltar.
//!
//! Hay que engancharse antes de que exista la ventana: Hyprland solo cuenta
//! los arrastres al primer `wl_data_device` de cada programa, y si el
//! primero es el del portapapeles de egui (que los ignora), nunca llega nada.

use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

const URI_LIST: &str = "text/uri-list";

/// Lo soltado: los ficheros y dónde, en puntos de la ventana que lo recibió.
pub struct Dropped {
    pub paths: Vec<PathBuf>,
    pub pos: egui::Pos2,
}

struct State {
    conn: Connection,
    tx: Sender<Dropped>,
    /// El de egui, cuando ya exista (para pedir que se redibuje).
    ctx: Arc<OnceLock<egui::Context>>,
    /// Las ofertas anunciadas que aún no son ni un arrastre ni el portapapeles,
    /// y si traen una lista de ficheros.
    pending: Vec<(WlDataOffer, bool)>,
    /// La del arrastre que está encima de una ventana.
    drag: Option<(WlDataOffer, bool)>,
    pos: (f64, f64),
    /// El compositor ha dado por buena la copia.
    action: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(_: &mut Self, _: &WlDataDeviceManager, _: <WlDataDeviceManager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(state: &mut Self, offer: &WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                if mime_type == URI_LIST {
                    if let Some(p) = state.pending.iter_mut().find(|(o, _)| o == offer) {
                        p.1 = true;
                    }
                }
            }
            wl_data_offer::Event::Action { dnd_action } => {
                if state.drag.as_ref().is_some_and(|(o, _)| o == offer) {
                    state.action = matches!(dnd_action, WEnum::Value(a) if !a.is_empty());
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(state: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => state.pending.push((id, false)),
            wl_data_device::Event::Selection { id } => {
                // El portapapeles no es cosa de este módulo.
                if let Some(id) = id {
                    state.pending.retain(|(o, _)| *o != id);
                    id.destroy();
                }
            }
            wl_data_device::Event::Enter { serial, x, y, id, .. } => {
                if let Some((old, _)) = state.drag.take() {
                    old.destroy();
                }
                state.action = false;
                state.pos = (x, y);
                let Some(id) = id else { return };
                let files = state.pending.iter().find(|(o, _)| *o == id).is_some_and(|(_, f)| *f);
                state.pending.retain(|(o, _)| *o != id);
                if files {
                    id.accept(serial, Some(URI_LIST.to_string()));
                    if id.version() >= 3 {
                        id.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                } else {
                    id.accept(serial, None);
                }
                state.drag = Some((id, files));
                let _ = state.conn.flush();
            }
            wl_data_device::Event::Motion { x, y, .. } => state.pos = (x, y),
            wl_data_device::Event::Leave => {
                if let Some((offer, _)) = state.drag.take() {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                let Some((offer, files)) = state.drag.take() else { return };
                if files {
                    let text = receive(&state.conn, &offer);
                    if offer.version() >= 3 && state.action {
                        offer.finish();
                    }
                    let paths = parse_uri_list(&text);
                    if !paths.is_empty() {
                        let z = state.ctx.get().map(|c| c.zoom_factor().max(0.1)).unwrap_or(1.0);
                        let pos = egui::pos2(state.pos.0 as f32 / z, state.pos.1 as f32 / z);
                        let _ = state.tx.send(Dropped { paths, pos });
                        if let Some(c) = state.ctx.get() {
                            c.request_repaint();
                        }
                    }
                }
                offer.destroy();
                let _ = state.conn.flush();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

/// Pide la lista de ficheros de lo soltado y la lee entera.
fn receive(conn: &Connection, offer: &WlDataOffer) -> String {
    let Ok((mut reader, writer)) = std::io::pipe() else { return String::new() };
    offer.receive(URI_LIST.to_string(), writer.as_fd());
    drop(writer); // el otro extremo es ya solo de quien arrastra
    let _ = conn.flush();
    let mut bytes = Vec::new();
    let _ = reader.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// «file:///home/yo/un%20fichero.txt», una por línea → las rutas.
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("file://") else { continue };
        // Puede llevar el nombre del equipo delante de la ruta.
        let Some(start) = rest.find('/') else { continue };
        let raw = rest[start..].as_bytes();
        let mut bytes = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            match (raw[i], raw.get(i + 1).copied().and_then(hex), raw.get(i + 2).copied().and_then(hex)) {
                (b'%', Some(h), Some(l)) => {
                    bytes.push((h * 16 + l) as u8);
                    i += 3;
                }
                (b, ..) => {
                    bytes.push(b);
                    i += 1;
                }
            }
        }
        out.push(PathBuf::from(std::ffi::OsString::from_vec(bytes)));
    }
    out
}

/// Se engancha a la conexión Wayland del programa, si la hay. Lo que se
/// suelte llega por el canal; el contexto de egui se da después, cuando
/// exista, para pedir que se redibuje.
pub fn listen(display: &impl raw_window_handle::HasDisplayHandle) -> Option<(Receiver<Dropped>, Arc<OnceLock<egui::Context>>)> {
    let raw = display.display_handle().ok()?.as_raw();
    let raw_window_handle::RawDisplayHandle::Wayland(h) = raw else { return None };
    // La conexión es de la ventana y dura lo que ella.
    let backend = unsafe { Backend::from_foreign_display(h.display.as_ptr() as *mut _) };
    let conn = Connection::from_backend(backend);
    let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ()).ok()?;
    let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).ok()?;
    let device = manager.get_data_device(&seat, &qh, ());
    let (tx, rx) = channel();
    let slot = Arc::new(OnceLock::new());
    let mut state = State { conn: conn.clone(), tx, ctx: slot.clone(), pending: Vec::new(), drag: None, pos: (0.0, 0.0), action: false };
    queue.roundtrip(&mut state).ok()?;
    std::thread::Builder::new()
        .name("cid-soltar".into())
        .spawn(move || {
            let keep = (seat, manager, device);
            while queue.blocking_dispatch(&mut state).is_ok() {}
            // La conexión se ha cerrado (el programa se va): soltar los
            // objetos ahora sería usar una conexión que ya no existe.
            std::mem::forget((keep, queue, state));
            loop {
                std::thread::park();
            }
        })
        .ok()?;
    Some((rx, slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list() {
        let got = parse_uri_list("# comentario\r\nfile:///home/yo/un%20fichero.txt\r\nfile://equipo/tmp/a.rs\r\nhttps://ejemplo.org/x\r\n");
        assert_eq!(got, vec![PathBuf::from("/home/yo/un fichero.txt"), PathBuf::from("/tmp/a.rs")]);
        assert_eq!(parse_uri_list("file:///tmp/ca%C3%B1a.txt"), vec![PathBuf::from("/tmp/caña.txt")]);
    }
}
