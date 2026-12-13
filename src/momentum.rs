//! La inercia al desplazar con dos dedos en el touchpad, para todo Cid: al
//! levantar los dedos, lo que se estaba moviendo sigue deslizándose y frena
//! poco a poco (como en el Mac). Se hace con la entrada en bruto: tras soltar
//! se le dan a egui desplazamientos «de inercia» cada vez más pequeños, así
//! vale para cualquier vista sin tocarla. Un clic, una tecla o volver a
//! tocar el touchpad la paran.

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
    /// de inercia. `skip`: donde no se hace (el visor de PDF lleva la suya).
    /// Devuelve si sigue deslizándose (hay que volver a dibujar).
    pub fn hook(&mut self, raw: &mut RawInput, skip: impl Fn(Pos2) -> bool) -> bool {
        let now = raw.time.unwrap_or(0.0);
        let mut fingers = Vec2::ZERO;
        let mut lifted = false;
        for ev in &raw.events {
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
}
