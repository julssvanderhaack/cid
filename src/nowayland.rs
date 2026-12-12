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
}
