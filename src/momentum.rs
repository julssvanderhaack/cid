//! La inercia al desplazar con dos dedos en el touchpad, para todo Cid: al
//! levantar los dedos, lo que se estaba moviendo sigue deslizándose y frena
//! poco a poco (como en el Mac). Se hace con la entrada en bruto: tras soltar
//! se le dan a egui desplazamientos «de inercia» cada vez más pequeños, así
//! vale para cualquier vista sin tocarla. Un clic, una tecla o volver a
//! tocar el touchpad la paran.
//!
//! También dice a egui que son dos dedos los que desplazan (fuera del Mac no
//! lo sabe): así el final de una lista cede mientras se empuja, y no de golpe
//! al soltar.

use egui::{Event, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, TouchPhase, Vec2};

/// Cuánto frena (por segundo) y por debajo de qué velocidad se para.
const FRICTION: f32 = 3.2;
const STOP: f32 = 20.0;

#[derive(Default)]
pub struct Momentum {
    vel: Vec2,
    /// Cuándo llegó el último movimiento de los dedos.
    last: f64,
    coasting: bool,
    coast_t: f64,
    pointer: Option<Pos2>,
}

impl Momentum {
    /// Mira la entrada de esta vez y, si toca, le añade el desplazamiento
    /// de inercia. `skip`: donde no se hace (lo que lleva la suya: `Glide`).
    /// Devuelve si sigue deslizándose (hay que volver a dibujar).
    pub fn hook(&mut self, raw: &mut RawInput, skip: impl Fn(Pos2) -> bool) -> bool {
        let now = raw.time.unwrap_or(0.0);
        let mut fingers = Vec2::ZERO;
        let mut lifted = false;
        for ev in &mut raw.events {
            // Por puntos y sin decir de dónde: los dedos (la rueda va por líneas).
            if let Event::MouseWheel { unit: MouseWheelUnit::Point, source: source @ MouseWheelSource::Unknown, .. } = ev {
                *source = MouseWheelSource::Trackpad;
            }
            match ev {
                Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, source, modifiers } if *source != MouseWheelSource::Momentum && !modifiers.ctrl && !modifiers.command => {
                    if *phase == TouchPhase::End {
                        lifted = true;
                    } else {
                        fingers += *delta;
                    }
                }
                // Otra rueda, un clic o una tecla: se para.
                Event::MouseWheel { .. } | Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. } => self.coasting = false,
                Event::PointerMoved(p) => self.pointer = Some(*p),
                Event::PointerGone => self.pointer = None,
                _ => {}
            }
        }
        if fingers != Vec2::ZERO {
            self.coasting = false;
            let dt = (now - self.last) as f32;
            let v = fingers / dt.clamp(1.0 / 240.0, 0.05);
            self.vel = if dt > 0.1 { v } else { self.vel * 0.3 + v * 0.7 };
            self.last = now;
        }
        if lifted {
            // Solo si iba moviéndose al soltar (no si los dedos se quedaron quietos).
            let moving = now - self.last < 0.08 && self.vel.length() > 120.0;
            self.coasting = moving && !self.pointer.is_some_and(&skip);
            self.coast_t = now;
        }
        if self.coasting {
            let dt = ((now - self.coast_t) as f32).clamp(0.0, 0.05);
            self.coast_t = now;
            if dt > 0.0 {
                raw.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: self.vel * dt,
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Momentum,
                    modifiers: Default::default(),
                });
                self.vel *= (-dt * FRICTION).exp();
            }
            if self.vel.length() < STOP {
                self.coasting = false;
            }
        }
        self.coasting
    }
}

/// El desplazamiento de un documento (un PDF, la vista previa), como en Vista
/// Previa: con su propia inercia, y con los bordes que se estiran al pasarse
/// y vuelven. Quien lo usa pide que `Momentum` no actúe ahí
/// (`App::momentum_skip`).
#[derive(Default)]
pub struct Glide {
    /// La velocidad de los dedos (puntos por segundo).
    vel: Vec2,
    /// Sigue deslizándose tras soltarlos.
    pub coasting: bool,
    /// Cuándo se movieron por última vez.
    last: f64,
    /// Siguen en el touchpad (para que el borde aguante estirado).
    touching: bool,
}

impl Glide {
    /// Mira qué hacen los dedos (con el ratón encima del documento).
    pub fn fingers(&mut self, ui: &egui::Ui) {
        let (now, dt) = clock(ui);
        let (fingers, lifted) = ui.input(|i| {
            let (mut d, mut lifted) = (Vec2::ZERO, false);
            for e in &i.events {
                if let Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, modifiers, source } = e {
                    if modifiers.ctrl || modifiers.command || *source == MouseWheelSource::Momentum {
                        continue;
                    }
                    if *phase == TouchPhase::End {
                        lifted = true;
                    } else {
                        d += *delta;
                    }
                }
            }
            (d, lifted)
        });
        if fingers != Vec2::ZERO {
            self.coasting = false;
            self.touching = true;
            let v = fingers / dt.max(1.0 / 240.0);
            self.vel = if now - self.last > 0.1 { v } else { self.vel * 0.3 + v * 0.7 };
            self.last = now;
        }
        if lifted {
            self.touching = false;
            // Solo si iba moviéndose al soltar (no si los dedos se quedaron quietos).
            self.coasting = now - self.last < 0.08 && self.vel.length() > 120.0;
        }
    }

    /// Lo que se desliza esta vez por la inercia (un clic la para).
    pub fn coast(&mut self, ui: &egui::Ui) -> Vec2 {
        if !self.coasting {
            return Vec2::ZERO;
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            self.coasting = false;
            return Vec2::ZERO;
        }
        let (_, dt) = clock(ui);
        let d = self.vel * dt;
        self.vel *= (-dt * FRICTION).exp();
        if self.vel.length() < STOP {
            self.coasting = false;
        }
        ui.ctx().request_repaint();
        d
    }

    /// Se ha ido a otro sitio (una tecla, un enlace…): ya no se desliza.
    pub fn stop(&mut self) {
        self.coasting = false;
        self.touching = false;
    }

    /// Dónde queda lo que estaba en `before` y se quiere llevar a `y`, con el
    /// final en `max`. Pasado el principio o el final, con los dedos (o la
    /// inercia) se estira con resistencia; al soltar, vuelve con un muelle.
    pub fn edge(&mut self, ui: &egui::Ui, before: f32, y: f32, max: f32, view_h: f32) -> f32 {
        let (now, dt) = clock(ui);
        let band = (view_h * 0.2).max(60.0);
        let over = |y: f32| if y < 0.0 { y } else if y > max { y - max } else { 0.0 };
        let edge = |o: f32| if o < 0.0 { o } else { max + o };
        let (new, old) = (over(y), over(before));
        // Los dedos quietos no avisan: se espera a que se levanten (y, por si
        // eso no llegara, un segundo).
        let touching = self.touching && now - self.last < 1.0;
        if new != 0.0 && (touching || self.coasting) {
            let prev = if old * new > 0.0 { old } else { 0.0 };
            let extra = new - prev;
            let o = if extra * new > 0.0 { prev + extra * 0.5 * (1.0 - prev.abs() / band).clamp(0.0, 1.0).powi(2) } else { new };
            if self.coasting {
                // La inercia choca con el borde: frena en seco y vuelve.
                self.vel.y *= (-dt * 30.0).exp();
                if self.vel.y.abs() < 40.0 {
                    self.coasting = false;
                }
            }
            ui.ctx().request_repaint();
            edge(o.clamp(-band, band))
        } else if new != 0.0 && old != 0.0 {
            let o = if new.abs() < old.abs() { new } else { old } * (-dt * 14.0).exp();
            ui.ctx().request_repaint();
            if o.abs() >= 0.5 {
                edge(o)
            } else if new < 0.0 {
                0.0
            } else {
                max
            }
        } else {
            y.clamp(0.0, max)
        }
    }
}

/// La hora, y lo que ha pasado desde la vez anterior.
fn clock(ui: &egui::Ui) -> (f64, f32) {
    ui.input(|i| (i.time, i.stable_dt.min(0.05)))
}

/// Una lista que sigue en el final cuando le llega más por debajo. egui ya lo
/// hace (`stick_to_bottom`), pero la suelta si crece justo mientras se la
/// estira o rebota, y se quedaba a medio camino.
#[derive(Default)]
pub struct AtEnd {
    on: bool,
    max: f32,
}

impl AtEnd {
    /// Tras dibujarla: dónde está y cuál es su final. Si estaba en el final y
    /// se le ha alejado, a dónde llevarla la próxima vez.
    pub fn follow(&mut self, offset: f32, max: f32) -> Option<f32> {
        let max = max.max(0.0);
        // Si es uno quien ha subido, queda por encima de donde acababa.
        let left = self.on && offset >= self.max - 0.5 && offset < max - 0.5;
        self.on = left || offset >= max - 0.5;
        self.max = max;
        left.then_some(max)
    }
}

/// Pone una lista en `y`, y la deja quieta: sin esto, la velocidad que trae
/// egui de un rebote a medias se la volvía a llevar.
pub fn place(ui: &mut egui::Ui, area: egui::ScrollArea, y: f32) -> egui::ScrollArea {
    ui.spacing_mut().scroll.kinetic.decay_time = 0.0;
    area.vertical_scroll_offset(y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(dy: f32, phase: TouchPhase, source: MouseWheelSource) -> Event {
        Event::MouseWheel { unit: MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), phase, source, modifiers: Default::default() }
    }

    fn step(m: &mut Momentum, t: &mut f64, events: Vec<Event>) -> (bool, f32) {
        *t += 1.0 / 60.0;
        let mut raw = RawInput { time: Some(*t), events, ..Default::default() };
        let on = m.hook(&mut raw, |p| p.x > 500.0);
        let pushed = raw.events.iter().filter_map(|e| match e {
            Event::MouseWheel { source: MouseWheelSource::Momentum, delta, .. } => Some(delta.y),
            _ => None,
        });
        (on, pushed.sum())
    }

    #[test]
    fn sigue_y_frena() {
        let mut m = Momentum::default();
        let mut t = 0.0;
        step(&mut m, &mut t, vec![Event::PointerMoved(egui::pos2(100.0, 100.0))]);
        for _ in 0..10 {
            step(&mut m, &mut t, vec![wheel(-20.0, TouchPhase::Move, MouseWheelSource::Trackpad)]);
        }
        let (on, _) = step(&mut m, &mut t, vec![wheel(0.0, TouchPhase::End, MouseWheelSource::Trackpad)]);
        assert!(on);
        // Cada vez menos, en la misma dirección, hasta pararse.
        let mut prev = f32::MAX;
        let mut total = 0.0;
        for _ in 0..300 {
            let (on, d) = step(&mut m, &mut t, vec![]);
            if !on {
                break;
            }
            assert!(d < 0.0 && d.abs() <= prev + 1e-3);
            prev = d.abs();
            total += d;
        }
        assert!(!m.coasting && total < -150.0, "{total}");
        // Un clic la para.
        for _ in 0..10 {
            step(&mut m, &mut t, vec![wheel(-20.0, TouchPhase::Move, MouseWheelSource::Trackpad)]);
        }
        step(&mut m, &mut t, vec![wheel(0.0, TouchPhase::End, MouseWheelSource::Trackpad)]);
        let press = Event::PointerButton { pos: egui::pos2(100.0, 100.0), button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        assert_eq!(step(&mut m, &mut t, vec![press]), (false, 0.0));
        // Con los dedos quietos antes de soltar, nada.
        for _ in 0..10 {
            step(&mut m, &mut t, vec![wheel(-20.0, TouchPhase::Move, MouseWheelSource::Trackpad)]);
        }
        for _ in 0..10 {
            step(&mut m, &mut t, vec![]);
        }
        assert!(!step(&mut m, &mut t, vec![wheel(0.0, TouchPhase::End, MouseWheelSource::Trackpad)]).0);
        // Sobre el PDF (que lleva la suya), tampoco.
        step(&mut m, &mut t, vec![Event::PointerMoved(egui::pos2(700.0, 100.0))]);
        for _ in 0..10 {
            step(&mut m, &mut t, vec![wheel(-20.0, TouchPhase::Move, MouseWheelSource::Trackpad)]);
        }
        assert!(!step(&mut m, &mut t, vec![wheel(0.0, TouchPhase::End, MouseWheelSource::Trackpad)]).0);
    }

    /// Una lista que se queda en el final (como la conversación del agente),
    /// con los eventos tal como llegan en Wayland: sin decir de dónde salen.
    struct List {
        ctx: egui::Context,
        m: Momentum,
        t: f64,
        height: f32,
        end: AtEnd,
        to: Option<f32>,
        /// Cuánto se ha pasado del final (negativo: le falta para llegar).
        past: f32,
    }

    impl List {
        fn new() -> Self {
            let mut l = Self { ctx: egui::Context::default(), m: Momentum::default(), t: 0.0, height: 3000.0, end: AtEnd::default(), to: None, past: 0.0 };
            for _ in 0..5 {
                l.frame(vec![Event::PointerMoved(egui::pos2(100.0, 100.0))]);
            }
            l
        }

        fn frame(&mut self, events: Vec<Event>) -> f32 {
            self.t += 1.0 / 60.0;
            let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 600.0));
            let mut raw = RawInput { screen_rect: Some(rect), time: Some(self.t), events, ..Default::default() };
            self.m.hook(&mut raw, |_| false);
            let (h, mut past) = (self.height, 0.0);
            let (end, to) = (&mut self.end, &mut self.to);
            let mut out = self.ctx.run_ui(raw, |ui| {
                let mut area = egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]);
                if let Some(y) = to.take() {
                    area = place(ui, area, y);
                }
                let shown = area.show(ui, |ui| {
                    ui.allocate_space(egui::vec2(100.0, h));
                });
                let (at, max) = (shown.state.unclamped_offset().y, shown.content_size.y - shown.inner_rect.height());
                past = at - max;
                *to = end.follow(at, max);
            });
            out.textures_delta.clear();
            self.past = past;
            past
        }

        fn fingers(&mut self, dy: f32, phase: TouchPhase) -> f32 {
            self.frame(vec![wheel(dy, phase, MouseWheelSource::Unknown)])
        }
    }

    #[test]
    fn el_final_cede_con_los_dedos_puestos() {
        let mut l = List::new();
        assert_eq!(l.past, 0.0);
        // Empujar contra el final: se estira ya, sin soltar, y cada vez más.
        l.fingers(0.0, TouchPhase::Start);
        let mut prev = 0.0;
        for _ in 0..12 {
            let p = l.fingers(-20.0, TouchPhase::Move);
            assert!(p > prev, "{prev} → {p}");
            prev = p;
        }
        assert!(prev > 20.0, "{prev}");
        // Con los dedos quietos se queda estirado.
        for _ in 0..30 {
            l.frame(vec![]);
        }
        assert!((l.past - prev).abs() < 0.5, "{prev} → {}", l.past);
        // Al soltar vuelve, sin irse más allá, y se queda en el final.
        l.fingers(0.0, TouchPhase::End);
        for _ in 0..60 {
            let p = l.frame(vec![]);
            assert!(p <= prev + 0.5 && p > -0.5, "{prev} → {p}");
            prev = p;
        }
        assert_eq!(l.past, 0.0);
    }

    #[test]
    fn la_inercia_acaba_en_el_final() {
        let mut l = List::new();
        // Un poco arriba, y un empujón hacia el final.
        l.fingers(0.0, TouchPhase::Start);
        for _ in 0..10 {
            l.fingers(40.0, TouchPhase::Move);
        }
        for _ in 0..8 {
            l.fingers(-40.0, TouchPhase::Move);
        }
        assert!(l.past < -50.0, "{}", l.past);
        l.fingers(0.0, TouchPhase::End);
        // Un solo rebote: sale, vuelve y ya no se mueve.
        let v: Vec<f32> = (0..240).map(|_| l.frame(vec![])).collect();
        let top = v.iter().copied().fold(f32::MIN, f32::max);
        let at = v.iter().position(|p| *p == top).unwrap();
        assert!(top > 1.0 && top < 200.0, "{top}");
        assert!(v[at..].windows(2).all(|w| w[1] <= w[0] + 0.01), "{v:?}");
        assert_eq!(l.past, 0.0);
    }

    #[test]
    fn sigue_en_el_final_si_crece_al_rebotar() {
        let mut l = List::new();
        l.fingers(0.0, TouchPhase::Start);
        for _ in 0..12 {
            l.fingers(-30.0, TouchPhase::Move);
        }
        l.fingers(0.0, TouchPhase::End);
        // Llega más texto durante el rebote y la inercia.
        for i in 0..90 {
            if i % 6 == 0 {
                l.height += 60.0;
            }
            l.frame(vec![]);
        }
        for _ in 0..120 {
            l.frame(vec![]);
        }
        assert_eq!(l.past, 0.0);
        // Pero si uno sube a leer, se queda donde está.
        l.fingers(0.0, TouchPhase::Start);
        for _ in 0..10 {
            l.fingers(30.0, TouchPhase::Move);
        }
        for _ in 0..10 {
            l.frame(vec![]);
        }
        l.fingers(0.0, TouchPhase::End);
        let up = l.past;
        l.height += 60.0;
        for _ in 0..30 {
            l.frame(vec![]);
        }
        assert!(up < -200.0 && (l.past - (up - 60.0)).abs() < 0.5, "{up} → {}", l.past);
    }
}
