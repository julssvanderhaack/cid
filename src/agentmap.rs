//! El mapa de los agentes, en el panel de Claude (su botón de la cabecera):
//! arriba, el árbol de agentes (Claude y los subagentes que lanza con la
//! herramienta Task/Agent: qué hace cada uno, cuánto lleva y si acabó bien),
//! y debajo, el mapa de los ficheros del proyecto que han leído o cambiado,
//! con el color de cada agente y lo que está tocando ahora. Al elegir un
//! agente se ven solo los suyos. Todo sale de los mensajes de la CLI
//! (`stream-json`): los de un subagente llevan `parent_tool_use_id`.

use crate::theme::{alpha, Theme};
use crate::widgets::{elide, text_w, ui_bold, ui_font};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Stroke, Ui};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Lo que ha hecho un agente con un fichero.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Touch {
    pub reads: u32,
    pub writes: u32,
}

#[derive(Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub name: String,
    pub desc: String,
    pub start: Option<Instant>,
    pub end: Option<Instant>,
    /// Acabó bien (Some(true)), con error (Some(false)) o sigue (None).
    pub ok: Option<bool>,
    pub files: BTreeMap<PathBuf, Touch>,
    /// El fichero que está leyendo o cambiando ahora.
    pub now: Option<PathBuf>,
    /// Lo último que ha hecho (la herramienta y su argumento).
    pub last: String,
}

#[derive(Default)]
pub struct AgentMap {
    pub nodes: Vec<Node>,
    /// tool_use de Task/Agent → su nodo.
    by_tool: HashMap<String, usize>,
    /// tool_use de una herramienta con fichero → (nodo, fichero).
    pending: HashMap<String, (usize, PathBuf)>,
    /// El agente elegido (None: todos).
    pub sel: Option<usize>,
    scroll: f32,
}

/// Las herramientas que cambian un fichero.
fn writes(tool: &str) -> bool {
    matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
}

impl AgentMap {
    pub fn reset(&mut self) {
        *self = AgentMap::default();
    }

    fn main(&mut self) -> usize {
        if self.nodes.is_empty() {
            self.nodes.push(Node { parent: None, name: "Claude".into(), desc: String::new(), start: Some(Instant::now()), end: None, ok: None, files: BTreeMap::new(), now: None, last: String::new() });
        }
        0
    }

    /// Un mensaje de la CLI.
    pub fn on_event(&mut self, v: &Value) {
        match v["type"].as_str() {
            Some("assistant") => {
                let main = self.main();
                let node = v["parent_tool_use_id"].as_str().and_then(|p| self.by_tool.get(p).copied()).unwrap_or(main);
                // Un turno nuevo de Claude: vuelve a estar en marcha.
                if node == main && self.nodes[main].end.is_some() {
                    self.nodes[main].end = None;
                    self.nodes[main].ok = None;
                }
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if b["type"] != "tool_use" {
                        continue;
                    }
                    let (Some(id), Some(name)) = (b["id"].as_str(), b["name"].as_str()) else { continue };
                    let input = &b["input"];
                    if matches!(name, "Task" | "Agent") {
                        let kind = input["subagent_type"].as_str().filter(|s| !s.is_empty()).unwrap_or("general-purpose").to_string();
                        let desc = input["description"].as_str().unwrap_or("").to_string();
                        self.nodes[node].last = format!("{name}: {desc}");
                        self.nodes.push(Node { parent: Some(node), name: kind, desc, start: Some(Instant::now()), end: None, ok: None, files: BTreeMap::new(), now: None, last: String::new() });
                        self.by_tool.insert(id.to_string(), self.nodes.len() - 1);
                        continue;
                    }
                    let file = input["file_path"].as_str().or(input["notebook_path"].as_str());
                    match file {
                        Some(f) => {
                            let path = PathBuf::from(f);
                            let t = self.nodes[node].files.entry(path.clone()).or_default();
                            if writes(name) {
                                t.writes += 1;
                            } else {
                                t.reads += 1;
                            }
                            self.nodes[node].now = Some(path.clone());
                            self.nodes[node].last = format!("{name} {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                            self.pending.insert(id.to_string(), (node, path));
                        }
                        None => {
                            let arg = ["command", "pattern", "url", "query", "description"].iter().find_map(|k| input[*k].as_str()).unwrap_or("");
                            let arg: String = arg.lines().next().unwrap_or("").chars().take(60).collect();
                            self.nodes[node].last = if arg.is_empty() { name.to_string() } else { format!("{name} {arg}") };
                        }
                    }
                }
            }
            Some("user") => {
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if b["type"] != "tool_result" {
                        continue;
                    }
                    let Some(id) = b["tool_use_id"].as_str() else { continue };
                    let err = b["is_error"] == true;
                    if let Some(&k) = self.by_tool.get(id) {
                        let n = &mut self.nodes[k];
                        n.end = Some(Instant::now());
                        n.ok = Some(!err);
                        n.now = None;
                    }
                    if let Some((k, path)) = self.pending.remove(id) {
                        if self.nodes[k].now.as_ref() == Some(&path) {
                            self.nodes[k].now = None;
                        }
                    }
                }
            }
            Some("result") => {
                let main = self.main();
                let err = v["is_error"] == true;
                let n = &mut self.nodes[main];
                n.end = Some(Instant::now());
                n.ok = Some(!err);
                n.now = None;
                // Lo que quedara a medias ya no sigue.
                for n in self.nodes.iter_mut().skip(1) {
                    if n.end.is_none() {
                        n.end = Some(Instant::now());
                    }
                    n.now = None;
                }
                self.pending.clear();
            }
            _ => {}
        }
    }

    /// Lo hondo que está un nodo en el árbol.
    fn depth(&self, mut k: usize) -> usize {
        let mut d = 0;
        while let Some(p) = self.nodes[k].parent {
            d += 1;
            k = p;
            if d > 32 {
                break;
            }
        }
        d
    }

    /// Los nodos en el orden del árbol (cada uno detrás de su padre).
    fn tree_order(&self) -> Vec<usize> {
        let mut out = Vec::new();
        fn walk(m: &AgentMap, k: usize, out: &mut Vec<usize>) {
            out.push(k);
            for (i, n) in m.nodes.iter().enumerate() {
                if n.parent == Some(k) {
                    walk(m, i, out);
                }
            }
        }
        if !self.nodes.is_empty() {
            walk(self, 0, &mut out);
        }
        out
    }

    /// Los ficheros tocados (por el agente elegido o por todos): por cada uno,
    /// quién lo ha tocado y cómo, y si alguno está en él ahora.
    pub fn files(&self) -> BTreeMap<PathBuf, Vec<(usize, Touch, bool)>> {
        let mut out: BTreeMap<PathBuf, Vec<(usize, Touch, bool)>> = BTreeMap::new();
        for (k, n) in self.nodes.iter().enumerate() {
            if self.sel.is_some_and(|s| s != k) {
                continue;
            }
            for (p, t) in &n.files {
                out.entry(p.clone()).or_default().push((k, *t, n.now.as_ref() == Some(p)));
            }
        }
        out
    }
}

/// El color de cada agente: Claude con el suyo y los demás, de una paleta.
pub fn color(t: &Theme, main: Color32, k: usize) -> Color32 {
    if k == 0 {
        return main;
    }
    let pal = [t.blue, t.green, t.warn, t.red, t.accent, t.fg];
    pal[(k - 1) % pal.len()]
}

fn secs(n: &Node) -> Option<f32> {
    let s = n.start?;
    Some(n.end.unwrap_or_else(Instant::now).duration_since(s).as_secs_f32())
}

/// Dibuja el mapa en `rect`. Devuelve un fichero que se ha pulsado (abrirlo).
pub fn map_ui(m: &mut AgentMap, ui: &mut Ui, rect: Rect, t: &Theme, s: f32, radius: f32, main_color: Color32, root: &Path) -> Option<PathBuf> {
    let p = ui.painter_at(rect);
    let mut open = None;
    if m.nodes.is_empty() {
        p.text(rect.center(), Align2::CENTER_CENTER, crate::i18n::tr("Cuando Claude trabaje, aquí se verán sus agentes y los ficheros que tocan."), ui_font(s * 0.92), t.muted);
        return None;
    }
    let row = (s * 2.0).round();
    let pad = 10.0;
    // La rueda desplaza todo.
    if ui.rect_contains_pointer(rect) {
        m.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
    }
    let mut y = rect.top() + pad - m.scroll;
    let x0 = rect.left() + pad;
    let w = rect.width() - pad * 2.0;
    let running = m.nodes.iter().any(|n| n.end.is_none());
    let pulse = (ui.input(|i| i.time) * 3.0).sin() as f32 * 0.5 + 0.5;
    if running {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
    }

    // ---- los agentes ----
    p.text(pos2(x0, y + row * 0.5), Align2::LEFT_CENTER, crate::i18n::tr("Agentes"), ui_bold(s * 0.95), t.fg);
    y += row;
    for k in m.tree_order() {
        let n = &m.nodes[k];
        let depth = m.depth(k);
        let r = Rect::from_min_size(pos2(x0, y), vec2(w, row));
        let resp = ui.interact(r.intersect(rect), Id::unique(("agentmap-node", k)), Sense::click());
        let on = m.sel == Some(k);
        if on {
            p.rect_filled(r, radius.min(6.0), alpha(t.accent, 0.18));
        } else if resp.hovered() {
            p.rect_filled(r, radius.min(6.0), t.raised);
        }
        let ix = x0 + 8.0 + depth as f32 * 16.0;
        if depth > 0 {
            // La rama del árbol.
            p.line_segment([pos2(ix - 10.0, y), pos2(ix - 10.0, y + row * 0.5)], Stroke::new(1.0, t.border));
            p.line_segment([pos2(ix - 10.0, y + row * 0.5), pos2(ix - 3.0, y + row * 0.5)], Stroke::new(1.0, t.border));
        }
        let c = color(t, main_color, k);
        let cy = y + row * 0.5;
        match n.ok {
            None => {
                p.circle_filled(pos2(ix + 4.0, cy), 4.5, alpha(c, 0.35 + 0.65 * pulse));
            }
            Some(true) => {
                p.circle_filled(pos2(ix + 4.0, cy), 4.5, c);
            }
            Some(false) => {
                p.circle_stroke(pos2(ix + 4.0, cy), 4.5, Stroke::new(1.6, t.red));
            }
        }
        let name_x = ix + 14.0;
        p.text(pos2(name_x, cy), Align2::LEFT_CENTER, &n.name, ui_bold(s * 0.9), t.fg);
        let nw = text_w(&p, &n.name, ui_bold(s * 0.9));
        // A la derecha: el tiempo y cuántos ficheros.
        let mut right = String::new();
        if let Some(sec) = secs(n) {
            right = crate::tasks::duration(sec);
        }
        if !n.files.is_empty() {
            right = format!("{right} · {} {}", n.files.len(), crate::i18n::tr(if n.files.len() == 1 { "fichero" } else { "ficheros" }));
        }
        if n.ok == Some(false) {
            right = format!("{right} · {}", crate::i18n::tr("falló"));
        }
        let rw = text_w(&p, &right, ui_font(s * 0.82));
        p.text(pos2(r.right() - 6.0, cy), Align2::RIGHT_CENTER, &right, ui_font(s * 0.82), t.muted);
        // En medio, lo que le encargaron o lo último que ha hecho.
        let what = if n.end.is_none() && !n.last.is_empty() { &n.last } else if !n.desc.is_empty() { &n.desc } else { &n.last };
        let room = r.right() - 14.0 - rw - (name_x + nw + 10.0);
        if room > 30.0 && !what.is_empty() {
            let what = elide(&p, what, ui_font(s * 0.85), room);
            p.text(pos2(name_x + nw + 10.0, cy), Align2::LEFT_CENTER, what, ui_font(s * 0.85), t.muted);
        }
        if resp.clicked() {
            m.sel = if on { None } else { Some(k) };
        }
        resp.on_hover_text(crate::i18n::tr("Clic: ver solo sus ficheros (otro clic, los de todos)"));
        y += row;
    }

    // ---- los ficheros ----
    y += 8.0;
    p.hline(rect.left() + pad..=rect.right() - pad, y, Stroke::new(1.0, t.border));
    y += 6.0;
    let title = match m.sel {
        Some(k) => format!("{} · {}", crate::i18n::tr("Ficheros"), m.nodes[k].name),
        None => crate::i18n::tr("Ficheros").into_owned(),
    };
    p.text(pos2(x0, y + row * 0.5), Align2::LEFT_CENTER, &title, ui_bold(s * 0.95), t.fg);
    // La leyenda: leído y cambiado.
    {
        let (lf, cy) = (ui_font(s * 0.8), y + row * 0.5);
        let (r1, r2) = (crate::i18n::tr("leído"), crate::i18n::tr("cambiado"));
        let mut lx = rect.right() - pad;
        p.text(pos2(lx, cy), Align2::RIGHT_CENTER, &r2, lf.clone(), t.muted);
        lx -= text_w(&p, &r2, lf.clone()) + 9.0;
        p.circle_filled(pos2(lx, cy), 3.6, t.muted);
        lx -= 14.0;
        p.text(pos2(lx, cy), Align2::RIGHT_CENTER, &r1, lf.clone(), t.muted);
        lx -= text_w(&p, &r1, lf) + 9.0;
        p.circle_stroke(pos2(lx, cy), 3.3, Stroke::new(1.3, t.muted));
    }
    y += row;
    let files = m.files();
    if files.is_empty() {
        p.text(pos2(x0, y + row * 0.5), Align2::LEFT_CENTER, crate::i18n::tr("Aún no ha tocado ningún fichero."), ui_font(s * 0.88), t.muted);
        y += row;
    }
    // Agrupados por carpeta (relativa al proyecto).
    let mut last_dir: Option<PathBuf> = None;
    for (path, who) in &files {
        let rel = path.strip_prefix(root).unwrap_or(path);
        let dir = rel.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        if last_dir.as_ref() != Some(&dir) {
            let d = if dir.as_os_str().is_empty() { "./".to_string() } else { format!("{}/", dir.display()) };
            p.text(pos2(x0 + 4.0, y + row * 0.5), Align2::LEFT_CENTER, elide(&p, &d, ui_font(s * 0.85), w - 8.0), ui_font(s * 0.85), t.muted);
            y += row * 0.85;
            last_dir = Some(dir);
        }
        let r = Rect::from_min_size(pos2(x0, y), vec2(w, row));
        let resp = ui.interact(r.intersect(rect), Id::unique(("agentmap-file", path)), Sense::click());
        let now = who.iter().any(|(_, _, n)| *n);
        if now {
            p.rect_filled(r, radius.min(6.0), alpha(t.accent, 0.10 + 0.12 * pulse));
        } else if resp.hovered() {
            p.rect_filled(r, radius.min(6.0), t.raised);
        }
        let cy = y + row * 0.5;
        // Un punto por agente: lleno si lo ha cambiado, hueco si solo lo leyó.
        let mut dx = x0 + 22.0;
        for (k, touch, _) in who {
            let c = color(t, main_color, *k);
            if touch.writes > 0 {
                p.circle_filled(pos2(dx, cy), 4.0, c);
            } else {
                p.circle_stroke(pos2(dx, cy), 3.6, Stroke::new(1.4, c));
            }
            dx += 11.0;
        }
        let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wrote = who.iter().any(|(_, t, _)| t.writes > 0);
        let (reads, writes_n): (u32, u32) = who.iter().fold((0, 0), |a, (_, t, _)| (a.0 + t.reads, a.1 + t.writes));
        let counts = match (reads, writes_n) {
            (r, 0) => format!("{r}×{}", crate::i18n::tr("leído")),
            (0, w2) => format!("{w2}×{}", crate::i18n::tr("cambiado")),
            (r, w2) => format!("{r}×{} · {w2}×{}", crate::i18n::tr("leído"), crate::i18n::tr("cambiado")),
        };
        let cw = text_w(&p, &counts, ui_font(s * 0.8));
        p.text(pos2(r.right() - 6.0, cy), Align2::RIGHT_CENTER, &counts, ui_font(s * 0.8), t.muted);
        let name = elide(&p, &name, if wrote { ui_bold(s * 0.9) } else { ui_font(s * 0.9) }, r.right() - 16.0 - cw - dx);
        p.text(pos2(dx + 4.0, cy), Align2::LEFT_CENTER, name, if wrote { ui_bold(s * 0.9) } else { ui_font(s * 0.9) }, t.fg);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            open = Some(path.clone());
        }
        resp.on_hover_text(rel.display().to_string());
        y += row;
    }
    // Lo que se puede desplazar.
    let total = y + m.scroll - rect.top() + pad;
    m.scroll = m.scroll.clamp(0.0, (total - rect.height()).max(0.0));
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arbol_y_ficheros() {
        let mut m = AgentMap::default();
        m.on_event(&json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":"r1","name":"Read","input":{"file_path":"/p/src/a.rs"}},
            {"type":"tool_use","id":"t1","name":"Task","input":{"subagent_type":"Explore","description":"Buscar usos"}}]}}));
        assert_eq!(m.nodes.len(), 2);
        assert_eq!(m.nodes[0].now.as_deref(), Some(Path::new("/p/src/a.rs")));
        // Lo que hace el subagente lleva su parent_tool_use_id.
        m.on_event(&json!({"type":"assistant","parent_tool_use_id":"t1","message":{"content":[
            {"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"/p/src/b.rs"}}]}}));
        assert_eq!(m.nodes[1].files[Path::new("/p/src/b.rs")], Touch { reads: 0, writes: 1 });
        m.on_event(&json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"r1"},{"type":"tool_result","tool_use_id":"e1"},{"type":"tool_result","tool_use_id":"t1"}]}}));
        assert_eq!(m.nodes[1].ok, Some(true));
        assert!(m.nodes[0].now.is_none());
        assert_eq!(m.files().len(), 2);
        m.sel = Some(1);
        assert_eq!(m.files().len(), 1);
        assert_eq!(m.tree_order(), vec![0, 1]);
        assert_eq!(m.depth(1), 1);
    }
}
