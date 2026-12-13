//! El explorador de procesos: lo que ha lanzado Cid (terminales, tareas,
//! servidores de lenguaje, el depurador, Claude…), en árbol, con lo que gasta
//! de procesador y de memoria, y un botón para pararlo. Lee `/proc` (Linux).

use crate::app::App;
use crate::i18n::tr;
use crate::widgets::{button, elide, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use std::collections::HashMap;
use std::time::Instant;

/// Un proceso: lo leído de `/proc`.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmd: String,
    /// Tiempo de procesador gastado, en tics.
    pub ticks: u64,
    /// Memoria residente, en bytes.
    pub rss: u64,
    /// Lo que ha gastado de procesador desde la última vez, en %.
    pub cpu: f32,
    pub depth: usize,
}

#[derive(Default)]
pub struct ProcView {
    pub list: Vec<Proc>,
    last: Option<Instant>,
    prev: HashMap<u32, u64>,
    /// A quién ya se le ha pedido que acabe (la segunda vez se le mata).
    asked: HashMap<u32, Instant>,
    pub scroll: f32,
}

/// Lee `/proc/<pid>/stat`: (ppid, nombre, tics, rss en páginas).
#[cfg(target_os = "linux")]
fn stat(pid: u32) -> Option<(u32, String, u64, u64)> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // El nombre va entre paréntesis y puede llevar espacios.
    let (a, b) = (s.find('(')?, s.rfind(')')?);
    let name = s[a + 1..b].to_string();
    let f: Vec<&str> = s[b + 2..].split_whitespace().collect();
    // f[0] es el estado: los campos de `man proc` menos 3.
    let ppid = f.get(1)?.parse().ok()?;
    let ticks = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    let rss = f.get(21)?.parse().ok()?;
    Some((ppid, name, ticks, rss))
}

/// Todos los procesos que cuelgan de `root` (él incluido), en orden de árbol.
#[cfg(target_os = "linux")]
pub fn tree(root: u32) -> Vec<Proc> {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    let mut all: HashMap<u32, Proc> = HashMap::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return Vec::new() };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Some((ppid, name, ticks, rss)) = stat(pid) else { continue };
        let cmd = std::fs::read(format!("/proc/{pid}/cmdline"))
            .map(|b| String::from_utf8_lossy(&b).split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        all.insert(pid, Proc { pid, ppid, name, cmd, ticks, rss: rss * page, cpu: 0.0, depth: 0 });
    }
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in all.values() {
        kids.entry(p.ppid).or_default().push(p.pid);
    }
    let mut out = Vec::new();
    let mut stack = vec![(root, 0usize)];
    while let Some((pid, depth)) = stack.pop() {
        let Some(mut p) = all.remove(&pid) else { continue };
        p.depth = depth;
        out.push(p);
        if let Some(ks) = kids.get(&pid) {
            let mut ks = ks.clone();
            ks.sort_unstable_by(|a, b| b.cmp(a));
            stack.extend(ks.into_iter().map(|k| (k, depth + 1)));
        }
    }
    out
}

#[cfg(not(target_os = "linux"))]
pub fn tree(_root: u32) -> Vec<Proc> {
    Vec::new()
}

impl ProcView {
    /// Vuelve a leer, como mucho una vez por segundo.
    pub fn refresh(&mut self, force: bool) {
        let now = Instant::now();
        let dt = self.last.map(|l| now.duration_since(l).as_secs_f32());
        if !force && dt.is_some_and(|d| d < 1.0) {
            return;
        }
        #[cfg(unix)]
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f32;
        #[cfg(not(unix))]
        let hz = 100.0;
        let mut list = tree(std::process::id());
        for p in &mut list {
            if let (Some(dt), Some(before)) = (dt, self.prev.get(&p.pid)) {
                p.cpu = (p.ticks.saturating_sub(*before) as f32 / hz / dt.max(0.05)) * 100.0;
            }
        }
        self.prev = list.iter().map(|p| (p.pid, p.ticks)).collect();
        self.asked.retain(|pid, _| self.prev.contains_key(pid));
        self.list = list;
        self.last = Some(now);
    }

    /// Pide al proceso que acabe; si ya se le pidió, lo mata.
    pub fn stop(&mut self, pid: u32) {
        #[cfg(unix)]
        {
            let sig = if self.asked.contains_key(&pid) { libc::SIGKILL } else { libc::SIGTERM };
            unsafe {
                libc::kill(pid as i32, sig);
            }
            self.asked.insert(pid, Instant::now());
        }
        #[cfg(not(unix))]
        let _ = pid;
        self.last = None;
    }
}

pub fn human_bytes(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

impl App {
    pub fn open_procs(&mut self) {
        let mut pv = ProcView::default();
        pv.refresh(true);
        self.dialog = Some(crate::dialogs::Dialog::Procs(Box::new(pv)));
    }

    /// El diálogo; devuelve si hay que cerrarlo.
    pub fn procs_ui(&mut self, ui: &mut Ui, full: Rect, pv: &mut ProcView, lk: &Look, id: Id, bh: f32) -> bool {
        let t = lk.t.clone();
        let s = lk.size;
        let rect = crate::dialogs::dialog_frame(ui, full, vec2(860.0, 560.0), lk, id, "Procesos de Cid");
        pv.refresh(false);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(1000));
        let p = ui.painter().clone();
        let row_h = (s * 1.9).round();
        let left = rect.left() + 20.0;
        let right = rect.right() - 20.0;
        let top = rect.top() + 84.0;
        let bottom = rect.bottom() - 24.0 - bh - 10.0;
        // Las columnas: proceso, CPU, memoria, PID, botón.
        let (x_cpu, x_mem, x_pid, x_btn) = (right - 330.0, right - 240.0, right - 150.0, right - 76.0);
        let head = ui_font(s * 0.85);
        p.text(pos2(left, top - 8.0), Align2::LEFT_BOTTOM, tr("Proceso"), head.clone(), t.muted);
        p.text(pos2(x_cpu + 60.0, top - 8.0), Align2::RIGHT_BOTTOM, "CPU", head.clone(), t.muted);
        p.text(pos2(x_mem + 70.0, top - 8.0), Align2::RIGHT_BOTTOM, tr("Memoria"), head.clone(), t.muted);
        p.text(pos2(x_pid + 60.0, top - 8.0), Align2::RIGHT_BOTTOM, "PID", head, t.muted);
        p.hline(left..=right, top - 2.0, egui::Stroke::new(1.0, t.border));
        let list = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        if ui.rect_contains_pointer(list) {
            pv.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        pv.scroll = pv.scroll.clamp(0.0, (pv.list.len() as f32 * row_h - list.height()).max(0.0));
        let lp = p.with_clip_rect(list);
        let me = std::process::id();
        let mut stop = None;
        if pv.list.is_empty() {
            p.text(list.center(), Align2::CENTER_CENTER, tr("Solo se puede ver en Linux"), ui_font(s), t.muted);
        }
        for (i, pr) in pv.list.iter().enumerate() {
            let r = Rect::from_min_size(pos2(left, top + i as f32 * row_h - pv.scroll), vec2(right - left, row_h));
            if !r.intersects(list) {
                continue;
            }
            if i % 2 == 1 {
                lp.rect_filled(r, 0.0, crate::theme::alpha(t.raised, 0.5));
            }
            let x = left + 8.0 + pr.depth as f32 * 16.0;
            let name = if pr.pid == me { format!("{} (Cid)", pr.name) } else { pr.name.clone() };
            let nf = if pr.pid == me { ui_bold(s) } else { ui_font(s) };
            let nw = crate::widgets::text_w(&lp, &name, nf.clone());
            lp.text(pos2(x, r.center().y), Align2::LEFT_CENTER, &name, nf, t.fg);
            // La orden entera, en gris, lo que quepa.
            let room = x_cpu - 12.0 - (x + nw + 10.0);
            if room > 30.0 && !pr.cmd.is_empty() {
                let cmd = elide(&lp, &pr.cmd, ui_font(s * 0.85), room);
                lp.text(pos2(x + nw + 10.0, r.center().y), Align2::LEFT_CENTER, cmd, ui_font(s * 0.85), t.muted);
            }
            let hot = pr.cpu >= 50.0;
            lp.text(pos2(x_cpu + 60.0, r.center().y), Align2::RIGHT_CENTER, format!("{:.1} %", pr.cpu), ui_font(s), if hot { t.warn } else { t.fg });
            lp.text(pos2(x_mem + 70.0, r.center().y), Align2::RIGHT_CENTER, human_bytes(pr.rss), ui_font(s), t.fg);
            lp.text(pos2(x_pid + 60.0, r.center().y), Align2::RIGHT_CENTER, pr.pid.to_string(), ui_font(s * 0.9), t.muted);
            if pr.pid != me {
                let br = Rect::from_min_size(pos2(x_btn, r.top() + 3.0), vec2(72.0, row_h - 6.0));
                let label = if pv.asked.contains_key(&pr.pid) { "Matar" } else { "Parar" };
                let resp = button(ui, br.intersect(list), id.with(("proc-stop", pr.pid)), label, lk, true, false);
                if resp.clicked() {
                    stop = Some(pr.pid);
                }
                resp.on_hover_text(tr(if label == "Matar" { "Matarlo ya (SIGKILL)" } else { "Pedirle que acabe (SIGTERM)" }));
            }
        }
        if let Some(pid) = stop {
            pv.stop(pid);
        }
        // El total, abajo.
        let total_cpu: f32 = pv.list.iter().map(|p| p.cpu).sum();
        let total_mem: u64 = pv.list.iter().map(|p| p.rss).sum();
        let by = rect.bottom() - 18.0 - bh;
        let summary = format!("{} {} · CPU {:.1} % · {}", pv.list.len(), tr("procesos"), total_cpu, human_bytes(total_mem));
        p.text(pos2(left, by + bh * 0.5), Align2::LEFT_CENTER, summary, ui_font(s * 0.9), t.muted);
        let close_r = Rect::from_min_size(pos2(right - 110.0, by), vec2(110.0, bh));
        let refresh_r = Rect::from_min_size(pos2(close_r.left() - 128.0, by), vec2(120.0, bh));
        if button(ui, refresh_r, id.with("proc-refresh"), "Actualizar", lk, true, false).clicked() {
            pv.refresh(true);
        }
        let _ = Sense::hover();
        button(ui, close_r, id.with("proc-close"), "Cerrar", lk, true, true).clicked()
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn ve_a_sus_hijos() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let list = tree(std::process::id());
        assert_eq!(list[0].pid, std::process::id());
        let kid = list.iter().find(|p| p.pid == child.id()).expect("el hijo");
        assert_eq!(kid.name, "sleep");
        assert_eq!(kid.depth, 1);
        assert!(kid.cmd.contains("sleep 30"));
        let mut pv = ProcView::default();
        pv.refresh(true);
        pv.stop(child.id());
        let st = child.wait().unwrap();
        assert!(!st.success());
    }
}
