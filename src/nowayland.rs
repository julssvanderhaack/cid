//! Fuera de Linux y los BSD no hay Wayland: soltar ficheros va por winit
//! (lo hace egui) y el pellizco por el gesto de zoom de egui.

#![allow(dead_code)]

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};

pub struct Dropped {
    pub paths: Vec<std::path::PathBuf>,
    pub pos: egui::Pos2,
}

pub fn listen(_: &impl raw_window_handle::HasDisplayHandle) -> Option<(Receiver<Dropped>, Arc<OnceLock<egui::Context>>)> {
    None
}

pub struct Pinch;

/// Lo que ha pasado con el pellizco desde la última vez (aquí, nada).
pub struct PinchNow {
    pub factor: f32,
    pub began: bool,
    pub ended: bool,
    pub active: bool,
}

impl Pinch {
    pub fn new(_: &impl raw_window_handle::HasDisplayHandle) -> Option<Self> {
        None
    }

    pub fn steps(&mut self) -> i32 {
        0
    }

    pub fn take(&mut self) -> f32 {
        1.0
    }

    pub fn take_now(&mut self) -> PinchNow {
        PinchNow { factor: 1.0, began: false, ended: false, active: false }
    }
}
