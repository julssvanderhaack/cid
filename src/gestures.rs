//! El pellizco del touchpad en Wayland. La librería de ventanas (winit 0.30)
//! no lo cuenta, así que se pide aparte al compositor con el protocolo
//! `zwp_pointer_gestures_v1`, por la misma conexión de la ventana pero con
//! una cola de eventos propia.

use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

struct State {
    factor: f32,
    /// Lo pellizcado (en logaritmo) que aún no ha llegado a un paso.
    acc: f32,
    last: f64,
    has_pointer: bool,
}

pub struct Pinch {
    queue: EventQueue<State>,
    state: State,
    _keep: (wl_pointer::WlPointer, ZwpPointerGesturePinchV1),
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
    fn event(_: &mut Self, _: &ZwpPointerGesturesV1, _: <ZwpPointerGesturesV1 as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwpPointerGesturePinchV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpPointerGesturePinchV1, event: zwp_pointer_gesture_pinch_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { .. } => {
                state.last = 1.0;
                state.acc = 0.0;
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if scale > 0.0 && state.last > 0.0 {
                    state.factor *= (scale / state.last) as f32;
                    state.last = scale;
                }
            }
            _ => {}
        }
    }
}

impl Pinch {
    /// Se engancha a la conexión Wayland de la ventana, si la hay y el
    /// compositor tiene gestos.
    pub fn new(display: &impl raw_window_handle::HasDisplayHandle) -> Option<Self> {
        let raw = display.display_handle().ok()?.as_raw();
        let raw_window_handle::RawDisplayHandle::Wayland(h) = raw else { return None };
        // La conexión es de la ventana y dura lo que ella.
        let backend = unsafe { Backend::from_foreign_display(h.display.as_ptr() as *mut _) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ()).ok()?;
        let gestures: ZwpPointerGesturesV1 = globals.bind(&qh, 1..=1, ()).ok()?;
        let mut state = State { factor: 1.0, acc: 0.0, last: 1.0, has_pointer: false };
        queue.roundtrip(&mut state).ok()?;
        // Pedir el puntero de un seat que no lo tiene es un error de protocolo.
        if !state.has_pointer {
            return None;
        }
        let pointer = seat.get_pointer(&qh, ());
        let pinch = gestures.get_pinch_gesture(&pointer, &qh, ());
        queue.roundtrip(&mut state).ok()?;
        Some(Self { queue, state, _keep: (pointer, pinch) })
    }

    /// Cuánto se ha pellizcado desde la última vez (1: nada).
    pub fn take(&mut self) -> f32 {
        let _ = self.queue.dispatch_pending(&mut self.state);
        std::mem::replace(&mut self.state.factor, 1.0)
    }

    /// El pellizco en pasos, como los botones − y +: cada 12 % de pellizco,
    /// un paso (positivo, acercar). Lo que sobra espera al siguiente.
    pub fn steps(&mut self) -> i32 {
        let f = self.take();
        if f > 0.0 {
            self.state.acc += f.ln();
        }
        crate::preview::steps_of(&mut self.state.acc)
    }
}

