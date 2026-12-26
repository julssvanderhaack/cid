//! Enseñarle al agente lo que hace el programa: una captura de su ventana (la
//! del que se ha lanzado con «Probarlo», no la pantalla entera), sobre la
//! que se señala con un recuadro y se dice qué se quiere. La captura se ve
//! siempre antes de mandarla.
//!
//! La ventana la encuentra `screen.rs`; donde no se puede, se elige con el
//! ratón y, si no hay con qué, se puede pegar en la caja.

use crate::app::App;
use crate::i18n::tr;
use crate::job::{self, Job};
use egui::{pos2, vec2, Color32, Rect, RichText};
use std::path::Path;

/// Lo más ancha (o alta) que se le manda: más no la ve mejor y gasta.
const SIDE: u32 = 1568;

pub struct Shot {
    png: Vec<u8>,
    tex: egui::TextureHandle,
    size: [usize; 2],
    /// Los recuadros, de 0 a 1 en la captura.
    rects: Vec<Rect>,
    drag: Option<egui::Pos2>,
    text: String,
    focus: bool,
}

fn shrink(img: image::RgbaImage) -> image::RgbaImage {
    if img.width().max(img.height()) > SIDE {
        image::DynamicImage::ImageRgba8(img).resize(SIDE, SIDE, image::imageops::FilterType::Triangle).to_rgba8()
    } else {
        img
    }
}

/// La captura, del tamaño que ve la IA.
pub fn open(png: &[u8]) -> Result<image::RgbaImage, String> {
    Ok(shrink(image::load_from_memory(png).map_err(|e| e.to_string())?.to_rgba8()))
}

/// Un trozo de la captura: desde ese punto, así de grande.
pub fn crop(png: &[u8], [x, y, w, h]: [usize; 4]) -> Result<Vec<u8>, String> {
    let img = open(png)?;
    let mut v = std::io::Cursor::new(Vec::new());
    image::imageops::crop_imm(&img, x as u32, y as u32, w as u32, h as u32).to_image().write_to(&mut v, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(v.into_inner())
}

/// Con los recuadros pintados y del tamaño que ve la IA.
/// Y lo que mide.
pub fn finish(png: &[u8], rects: &[Rect]) -> Result<(Vec<u8>, [u32; 2]), String> {
    let mut img = image::load_from_memory(png).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    let thick = (w.max(h) / 300).clamp(2, 10);
    for r in rects {
        let (x0, x1) = ((r.left() * w as f32) as u32, ((r.right() * w as f32) as u32).min(w.saturating_sub(1)));
        let (y0, y1) = ((r.top() * h as f32) as u32, ((r.bottom() * h as f32) as u32).min(h.saturating_sub(1)));
        for y in y0..=y1 {
            for x in x0..=x1 {
                if x < x0 + thick || x + thick > x1 || y < y0 + thick || y + thick > y1 {
                    img.put_pixel(x, y, image::Rgba([255, 40, 40, 255]));
                }
            }
        }
    }
    let img = shrink(img);
    let mut v = std::io::Cursor::new(Vec::new());
    img.write_to(&mut v, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((v.into_inner(), [img.width(), img.height()]))
}

/// Lee la captura que ha dejado la ventana y la borra.
pub fn read(path: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(path).ok();
    let _ = std::fs::remove_file(path);
    b
}

impl App {
    /// Captura la ventana del programa que se está probando.
    pub fn shot_take(&mut self, ctx: &egui::Context) {
        if self.shot_rx.is_some() {
            return;
        }
        let (pid, place) = (self.runner.pid, self.runner.stage.place.clone());
        self.shot_rx = Some(Job::start("captura", ctx, move |_| {
            let win = pid.and_then(|p| place.window(p));
            place.capture(win.as_ref(), true)
        }));
        self.say(tr("Haciendo la captura… (si no encuentra la ventana, señálala con el ratón)").into_owned(), false);
    }

    /// La enseña para señalar algo en ella.
    pub fn shot_open(&mut self, png: Vec<u8>, ctx: &egui::Context) -> Result<(), String> {
        let img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
        let max = ctx.input(|i| i.max_texture_side).min(4096) as u32;
        let small = if img.width().max(img.height()) > max { img.thumbnail(max, max) } else { img }.to_rgba8();
        let size = [small.width() as usize, small.height() as usize];
        let tex = ctx.load_texture("captura", egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw()), Default::default());
        self.say("", false);
        self.shot = Some(Shot { png, tex, size, rects: vec![], drag: None, text: String::new(), focus: true });
        Ok(())
    }

    pub fn shot_ui(&mut self, ctx: &egui::Context) {
        if let Some(r) = job::take_result(&mut self.shot_rx) {
            if let Ok(png) = &r {
                self.snaps_add(png.clone());
            }
            if let Err(e) = r.and_then(|p| self.shot_open(p, ctx)) {
                self.say(if e.is_empty() { tr("No se ha hecho la captura").into_owned() } else { e }, true);
            }
        }
        let Some(mut sh) = self.shot.take() else { return };
        let lk = self.look();
        let (t, s) = (lk.t.clone(), lk.size);
        let full = ctx.content_rect();
        let max = vec2(full.width() * 0.82, full.height() * 0.68);
        let k = (max.x / sh.size[0] as f32).min(max.y / sh.size[1] as f32).min(1.5);
        let size = vec2(sh.size[0] as f32 * k, sh.size[1] as f32 * k);
        let (mut send, mut close) = (false, false);
        let frame = egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(10.0).inner_margin(14.0);
        let modal = egui::Modal::new(egui::Id::unique("shot")).frame(frame).show(ctx, |ui| {
            ui.set_width(size.x.max(420.0));
            ui.label(RichText::new(tr("Marca con el ratón lo que quieras señalar y di qué cambiarías")).font(crate::widgets::ui_font(s)).color(t.fg));
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                let (r, resp) = ui.allocate_exact_size(size, egui::Sense::drag());
                ui.painter().image(sh.tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                let to = |p: egui::Pos2| pos2(((p.x - r.left()) / r.width()).clamp(0.0, 1.0), ((p.y - r.top()) / r.height()).clamp(0.0, 1.0));
                let back = |b: Rect| Rect::from_min_max(r.min + b.min.to_vec2() * r.size(), r.min + b.max.to_vec2() * r.size());
                if resp.drag_started() {
                    sh.drag = ui.input(|i| i.pointer.press_origin()).map(to);
                }
                let now = resp.interact_pointer_pos().map(to);
                if let (Some(a), Some(b)) = (sh.drag, now) {
                    let b = Rect::from_two_pos(a, b);
                    ui.painter().rect_stroke(back(b), 0.0, egui::Stroke::new(2.0, t.red), egui::StrokeKind::Inside);
                    if resp.drag_stopped() {
                        if back(b).width() > 5.0 && back(b).height() > 5.0 {
                            sh.rects.push(b);
                        }
                        sh.drag = None;
                    }
                }
                for b in &sh.rects {
                    ui.painter().rect_stroke(back(*b), 0.0, egui::Stroke::new(2.0, t.red), egui::StrokeKind::Inside);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
            });
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (s * 2.2).round()), egui::Sense::hover());
            let f = crate::widgets::field(ui, r, egui::Id::unique("shot-text"), &mut sh.text, "Por ejemplo: esto, más grande", &lk, false);
            if std::mem::take(&mut sh.focus) {
                f.request_focus();
            }
            send = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                use crate::aiedit::cbtn;
                send |= cbtn(ui, "Mandársela al agente", &t, s, true, true);
                if !sh.rects.is_empty() && cbtn(ui, "Quitar el último recuadro", &t, s, false, true) {
                    sh.rects.pop();
                }
                close = cbtn(ui, "Cancelar", &t, s, false, true);
            });
        });
        if send {
            self.shot_send(&sh, ctx);
        } else if !close && !(modal.should_close() && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
            self.shot = Some(sh);
        }
    }

    fn shot_send(&mut self, sh: &Shot, ctx: &egui::Context) {
        match finish(&sh.png, &sh.rects) {
            Ok((png, _)) => {
                let mut text =
                    if sh.text.trim().is_empty() { tr("Así se ve el programa. Mira si algo está mal.").into_owned() } else { sh.text.trim().to_string() };
                if !sh.rects.is_empty() {
                    text.push_str(&format!("\n({})", tr("lo señalo con un recuadro rojo en la captura")));
                }
                if !self.agent.open {
                    self.toggle_agent();
                }
                self.send_apart(text, None, Some(("captura.png".into(), "image/png".into(), png)), false, ctx);
            }
            Err(e) => self.say(e, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinta_y_encoge() {
        let mut v = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(3000, 1000).write_to(&mut v, image::ImageFormat::Png).unwrap();
        let (p, size) = finish(&v.into_inner(), &[Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0))]).unwrap();
        let i = image::load_from_memory(&p).unwrap().to_rgba8();
        assert_eq!(size, [i.width(), i.height()]);
        assert_eq!((i.width(), i.get_pixel(1, 200)[0] > 200, i.get_pixel(1400, 200)[0]), (SIDE, true, 0));
    }
}
