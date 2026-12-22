//! Enseñarle al agente lo que hace el programa: una captura de su ventana (la
//! del que se ha lanzado con «Probarlo», no la pantalla entera), sobre la
//! que se señala con un recuadro y se dice qué se quiere. La captura se ve
//! siempre antes de mandarla.
//!
//! Con Hyprland y Sway se encuentra la ventana por su proceso; en X11
//! también, con xdotool. En los demás se elige con el ratón (slurp, o
//! `screencapture` en macOS) y, si no hay con qué, se puede pegar en la caja.

use crate::app::App;
use crate::i18n::tr;
use egui::{pos2, vec2, Color32, Rect, RichText};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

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

fn out(c: &mut Command) -> Result<Vec<u8>, String> {
    let (o, late) = crate::sys::output_limited(c.stdin(std::process::Stdio::null()), Duration::from_secs(60), 64 << 20).map_err(|e| e.to_string())?;
    if late || !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        return Err(e.trim().lines().last().unwrap_or("error").to_string());
    }
    Ok(o.stdout)
}

/// El proceso y todos los que han salido de él.
#[cfg(target_os = "linux")]
fn family(pid: u32) -> Vec<u32> {
    let mut all = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(p) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let st = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        // «pid (nombre) estado padre …»: el nombre puede llevar paréntesis.
        if let Some(pp) = st.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(1)).and_then(|n| n.parse::<u32>().ok()) {
            all.push((p, pp));
        }
    }
    let mut v = vec![pid];
    let mut i = 0;
    while i < v.len() {
        v.extend(all.iter().filter(|(p, pp)| *pp == v[i] && !v.contains(p)).map(|x| x.0).collect::<Vec<_>>());
        i += 1;
    }
    v
}

/// Las ventanas a la vista de unos procesos, en la lista de Hyprland.
fn hypr_window(clients: &serde_json::Value, visible: &[i64], pids: &[u32]) -> Option<String> {
    let c = clients.as_array()?.iter().filter(|c| c["mapped"] != false && c["hidden"] != true && visible.contains(&c["workspace"]["id"].as_i64().unwrap_or(i64::MIN))).filter(|c| c["pid"].as_u64().is_some_and(|p| pids.contains(&(p as u32)))).min_by_key(|c| c["focusHistoryID"].as_i64().unwrap_or(i64::MAX))?;
    let n = |a: &str, i: usize| c[a][i].as_i64();
    Some(format!("{},{} {}x{}", n("at", 0)?, n("at", 1)?, n("size", 0)?, n("size", 1)?))
}

/// Y en el árbol de Sway.
fn sway_window(tree: &serde_json::Value, pids: &[u32]) -> Option<String> {
    let mine = tree["pid"].as_u64().is_some_and(|p| pids.contains(&(p as u32))) && tree["visible"] == true;
    if mine {
        // Lo de dentro, sin el marco ni el título.
        let (r, w) = (&tree["rect"], &tree["window_rect"]);
        let n = |v: &serde_json::Value, k: &str| v[k].as_i64().unwrap_or(0);
        if n(w, "width") > 0 {
            return Some(format!("{},{} {}x{}", n(r, "x") + n(w, "x"), n(r, "y") + n(w, "y"), n(w, "width"), n(w, "height")));
        }
    }
    ["nodes", "floating_nodes"].iter().filter_map(|k| tree[*k].as_array()).flatten().find_map(|n| sway_window(n, pids))
}

/// La captura (PNG). Sin `pick`, solo si se encuentra la ventana del programa.
#[cfg(target_os = "linux")]
fn take(pid: Option<u32>, pick: bool) -> Result<Vec<u8>, String> {
    let have = crate::fsutil::have;
    let env = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    let json = |c: &mut Command| out(c).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let pids = pid.map(family).unwrap_or_default();
    if env("WAYLAND_DISPLAY") && have("grim") {
        let mut area = None;
        if env("HYPRLAND_INSTANCE_SIGNATURE") && have("hyprctl") {
            let clients = json(Command::new("hyprctl").args(["clients", "-j"]));
            let seen: Vec<i64> = json(Command::new("hyprctl").args(["monitors", "-j"]))
                .and_then(|m| Some(m.as_array()?.iter().flat_map(|m| [m["activeWorkspace"]["id"].as_i64(), m["specialWorkspace"]["id"].as_i64().filter(|i| *i != 0)]).flatten().collect()))
                .unwrap_or_default();
            area = clients.and_then(|c| hypr_window(&c, &seen, &pids));
        } else if env("SWAYSOCK") && have("swaymsg") {
            area = json(Command::new("swaymsg").args(["-r", "-t", "get_tree"])).and_then(|t| sway_window(&t, &pids));
        }
        if area.is_none() && pick && have("slurp") {
            area = Some(String::from_utf8_lossy(&out(&mut Command::new("slurp"))?).trim().to_string());
        }
        let area = area.filter(|a| !a.is_empty()).ok_or_else(|| tr("No se ve la ventana del programa").into_owned())?;
        return out(Command::new("grim").args(["-g", &area, "-"]));
    }
    if !env("WAYLAND_DISPLAY") && env("DISPLAY") && have("import") {
        let mut id = None;
        if have("xdotool") {
            id = pids.iter().find_map(|p| {
                let o = out(Command::new("xdotool").args(["search", "--onlyvisible", "--pid", &p.to_string()])).ok()?;
                String::from_utf8_lossy(&o).lines().next().map(str::to_string)
            });
        }
        return match id {
            Some(w) => out(Command::new("import").args(["-window", &w, "png:-"])),
            None if pick => out(Command::new("import").arg("png:-")),
            None => Err(tr("No se ve la ventana del programa").into_owned()),
        };
    }
    Err(tr("Aquí no sé hacer capturas: hazla tú y pégala en la caja (Ctrl+V)").into_owned())
}

#[cfg(target_os = "macos")]
fn take(_pid: Option<u32>, pick: bool) -> Result<Vec<u8>, String> {
    if !pick {
        return Err(tr("No se ve la ventana del programa").into_owned());
    }
    // Se pulsa en la ventana.
    let f = std::env::temp_dir().join(format!("cid-captura-{}.png", std::process::id()));
    let r = out(Command::new("screencapture").args(["-i", "-W", "-o", "-x"]).arg(&f)).and_then(|_| std::fs::read(&f).map_err(|_| String::new()));
    let _ = std::fs::remove_file(&f);
    r
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn take(_pid: Option<u32>, _pick: bool) -> Result<Vec<u8>, String> {
    Err(tr("Aquí no sé hacer capturas: hazla tú y pégala en la caja (Ctrl+V)").into_owned())
}

/// Con los recuadros pintados y del tamaño que ve la IA.
fn finish(png: &[u8], rects: &[Rect]) -> Result<Vec<u8>, String> {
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
    let mut img = image::DynamicImage::ImageRgba8(img);
    if w.max(h) > SIDE {
        img = img.resize(SIDE, SIDE, image::imageops::FilterType::Triangle);
    }
    let mut v = std::io::Cursor::new(Vec::new());
    img.write_to(&mut v, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(v.into_inner())
}

/// Para la herramienta del agente: solo la ventana del programa lanzado, sin
/// elegir nada, a un fichero.
pub fn for_agent(pid: u32, to: std::path::PathBuf, ctx: &egui::Context) -> Receiver<Result<std::path::PathBuf, String>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = take(Some(pid), false).and_then(|p| finish(&p, &[])).and_then(|p| crate::fsutil::write_atomic(&to, &p).map_err(|e| e.to_string())).map(|_| to);
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    rx
}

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
        let pid = self.runner.pid;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(take(pid, true));
            ctx.request_repaint();
        });
        self.shot_rx = Some(rx);
        self.say(tr("Haciendo la captura… (si no encuentra la ventana, señálala con el ratón)").into_owned(), false);
    }

    fn shot_open(&mut self, png: Vec<u8>, ctx: &egui::Context) -> Result<(), String> {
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
        if let Some(rx) = &self.shot_rx {
            ctx.request_repaint_after(Duration::from_millis(150));
            if let Ok(r) = rx.try_recv() {
                self.shot_rx = None;
                if let Err(e) = r.and_then(|p| self.shot_open(p, ctx)) {
                    self.say(if e.is_empty() { tr("No se ha hecho la captura").into_owned() } else { e }, true);
                }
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
            Ok(png) => {
                let mut text = if sh.text.trim().is_empty() { tr("Así se ve el programa. Mira si algo está mal.").into_owned() } else { sh.text.trim().to_string() };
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
    use serde_json::json;

    #[test]
    fn encuentra_la_ventana() {
        let c = json!([
            {"pid": 5, "at": [0, 0], "size": [10, 10], "workspace": {"id": 1}, "mapped": true, "hidden": false},
            {"pid": 7, "at": [3, 4], "size": [50, 60], "workspace": {"id": 2}, "mapped": true, "hidden": false},
            {"pid": 8, "at": [1, 2], "size": [30, 40], "workspace": {"id": 1}, "mapped": true, "hidden": false}
        ]);
        assert_eq!(hypr_window(&c, &[1], &[7, 8]).as_deref(), Some("1,2 30x40"));
        // En otro escritorio no se ve: se capturaría lo que haya encima.
        assert_eq!(hypr_window(&c, &[1], &[7]), None);
        let t = json!({"nodes": [{"nodes": [{"pid": 7, "visible": true, "rect": {"x": 10, "y": 20, "width": 100, "height": 100}, "window_rect": {"x": 2, "y": 0, "width": 96, "height": 98}}]}], "floating_nodes": []});
        assert_eq!(sway_window(&t, &[7]).as_deref(), Some("12,20 96x98"));
        assert_eq!(sway_window(&t, &[9]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn la_familia_de_un_proceso() {
        let mut c = Command::new("sh").args(["-c", "sleep 5 & wait"]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let f = family(c.id());
        assert_eq!(f.len(), 2, "{f:?}");
        for p in f.iter().skip(1) {
            let _ = Command::new("kill").arg(p.to_string()).status();
        }
        let _ = c.wait();
    }

    #[test]
    fn pinta_y_encoge() {
        let mut v = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(3000, 1000).write_to(&mut v, image::ImageFormat::Png).unwrap();
        let p = finish(&v.into_inner(), &[Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0))]).unwrap();
        let i = image::load_from_memory(&p).unwrap().to_rgba8();
        assert_eq!((i.width(), i.get_pixel(1, 200)[0] > 200, i.get_pixel(1400, 200)[0]), (SIDE, true, 0));
    }
}
