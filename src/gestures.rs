//! El pellizco del touchpad en Wayland. La librería de ventanas (winit 0.30)
//! no lo cuenta, así que se pide aparte al compositor con el protocolo
//! `zwp_pointer_gestures_v1`, por la misma conexión de la ventana pero con
//! una cola de eventos propia.

use raw_window_handle::HasDisplayHandle;
use std::sync::{Arc, Mutex};
use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

/// Lo que el hilo del pellizco deja para la ventana.
#[derive(Default)]
struct Shared {
    /// El pellizco acumulado desde la última vez que se miró (1: nada).
    factor: f32,
    /// Ha empezado o acabado un pellizco desde entonces.
    began: bool,
    ended: bool,
    /// Se está pellizcando ahora mismo.
    active: bool,
}

struct State {
    shared: Arc<Mutex<Shared>>,
    ctx: egui::Context,
    last: f64,
    has_pointer: bool,
}

pub struct Pinch {
    shared: Arc<Mutex<Shared>>,
    /// Lo pellizcado (en logaritmo) que aún no ha llegado a un paso.
    acc: f32,
}

/// Lo que ha pasado con el pellizco desde la última vez.
pub struct PinchNow {
    pub factor: f32,
    pub began: bool,
    pub ended: bool,
    pub active: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(state: &mut Self, _: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: wayland_client::WEnum::Value(c) } = event {
            state.has_pointer = c.contains(wl_seat::Capability::Pointer);
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(_: &mut Self, _: &wl_pointer::WlPointer, _: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwpPointerGesturesV1, ()> for State {
    fn event(_: &mut Self, _: &ZwpPointerGesturesV1, _: <ZwpPointerGesturesV1 as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
    }
}
impl Dispatch<ZwpPointerGesturePinchV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpPointerGesturePinchV1, event: zwp_pointer_gesture_pinch_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Ok(mut sh) = state.shared.lock() else { return };
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { .. } => {
                state.last = 1.0;
                sh.began = true;
                sh.active = true;
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if scale > 0.0 && state.last > 0.0 {
                    sh.factor *= (scale / state.last) as f32;
                    state.last = scale;
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                sh.ended = true;
                sh.active = false;
            }
            _ => {}
        }
        drop(sh);
        // Que la ventana lo vea ya, sin esperar a que se mueva otra cosa.
        state.ctx.request_repaint();
    }
}

impl Pinch {
    /// Se engancha a la conexión Wayland de la ventana, si la hay y el
    /// compositor tiene gestos. Los gestos se leen en un hilo aparte, con su
    /// propia cola, para que lleguen en cuanto pasan.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let raw = cc.display_handle().ok()?.as_raw();
        let raw_window_handle::RawDisplayHandle::Wayland(h) = raw else { return None };
        // La conexión es de la ventana y dura lo que ella.
        let backend = unsafe { Backend::from_foreign_display(h.display.as_ptr() as *mut _) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ()).ok()?;
        let gestures: ZwpPointerGesturesV1 = globals.bind(&qh, 1..=1, ()).ok()?;
        let shared = Arc::new(Mutex::new(Shared { factor: 1.0, ..Default::default() }));
        let mut state = State { shared: shared.clone(), ctx: cc.egui_ctx.clone(), last: 1.0, has_pointer: false };
        queue.roundtrip(&mut state).ok()?;
        // Pedir el puntero de un seat que no lo tiene es un error de protocolo.
        if !state.has_pointer {
            return None;
        }
        let pointer = seat.get_pointer(&qh, ());
        let pinch = gestures.get_pinch_gesture(&pointer, &qh, ());
        queue.roundtrip(&mut state).ok()?;
        std::thread::Builder::new()
            .name("cid-pellizco".into())
            .spawn(move || {
                let keep = (pointer, pinch, seat, gestures);
                // Hasta que se cierre la conexión (al cerrarse Cid).
                while queue.blocking_dispatch(&mut state).is_ok() {}
                // La conexión ya no existe: soltar los objetos ahora llamaría a
                // `wl_proxy_destroy` sobre memoria liberada (y Cid caería al
                // cerrarlo con Super+W). Se quedan sin soltar hasta que acabe.
                std::mem::forget((keep, queue, state));
                loop {
                    std::thread::park();
                }
            })
            .ok()?;
        Some(Self { shared, acc: 0.0 })
    }

    /// El pellizco tal cual, continuo (para el visor de PDF).
    pub fn take_now(&mut self) -> PinchNow {
        let Ok(mut sh) = self.shared.lock() else { return PinchNow { factor: 1.0, began: false, ended: false, active: false } };
        let now = PinchNow { factor: std::mem::replace(&mut sh.factor, 1.0), began: sh.began, ended: sh.ended, active: sh.active };
        sh.began = false;
        sh.ended = false;
        now
    }

    /// Cuánto se ha pellizcado desde la última vez (1: nada).
    pub fn take(&mut self) -> f32 {
        self.take_now().factor
    }

    /// El pellizco en pasos, como los botones − y +: cada 12 % de pellizco,
    /// un paso (positivo, acercar). Lo que sobra espera al siguiente.
    pub fn steps(&mut self) -> i32 {
        let f = self.take();
        if f > 0.0 {
            self.acc += f.ln();
        }
        crate::preview::steps_of(&mut self.acc)
    }
}
