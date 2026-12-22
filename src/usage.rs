//! La ventanita del uso (clic derecho en el botón del agente, en la barra de
//! abajo): los límites de la suscripción, los tokens de cada día y los de
//! cada modelo.
//!
//! Los límites de Claude se le piden a su CLI (`get_usage`), que no gasta
//! tokens; los de Codex vienen con sus respuestas. Los tokens se cuentan de
//! las conversaciones que cada CLI guarda en este equipo.

use crate::agent::{find_cli, CODEX_ID, COPILOT_ID};
use crate::app::{Action, App};
use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::widgets::{button, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const DAY: i64 = 86400;
/// Los modelos que salen con su nombre; los demás van juntos en «Otros».
const TOP: usize = 6;

/// Un límite de la suscripción.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// De 0 a 1.
    pub used: f64,
    /// Cuándo vuelve a cero (0: no se sabe).
    pub resets_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tokens {
    /// Lo que no estaba en la caché.
    pub input: u64,
    pub output: u64,
    pub read: u64,
    pub write: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.read + self.write
    }

    fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.read += o.read;
        self.write += o.write;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelRow {
    pub name: String,
    pub all: Tokens,
    pub week: Tokens,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    /// Los últimos siete días; el último es hoy.
    pub days: [u64; 7],
    /// De más a menos.
    pub models: Vec<ModelRow>,
}

/// Una respuesta de un modelo.
#[derive(Clone, Debug)]
struct Entry {
    /// La misma respuesta puede estar en varios ficheros (al seguir una
    /// conversación desde un punto se copia lo de antes).
    id: String,
    ts: i64,
    model: String,
    t: Tokens,
}

/// Lo leído de un fichero: respuestas y, en los de Codex, los límites.
#[derive(Clone, Default)]
struct FileUse {
    entries: Vec<Entry>,
    limits: Option<(i64, Vec<Row>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Claude,
    Codex,
    Copilot,
}

fn kind(agent: &str) -> Option<Kind> {
    match agent {
        "" => Some(Kind::Claude),
        CODEX_ID => Some(Kind::Codex),
        COPILOT_ID => Some(Kind::Copilot),
        _ => None,
    }
}

/// Si de este agente se puede contar el uso.
pub fn has_usage(agent: &str) -> bool {
    kind(agent).is_some()
}

enum Msg {
    Limits(Result<Vec<Row>, String>),
    Counted(Counted),
}

/// La ventanita abierta.
pub struct Panel {
    pub at: egui::Pos2,
    pub ctx: egui::Context,
    agent: String,
    opened: Instant,
    limits: Option<Result<Vec<Row>, String>>,
    counted: Option<Counted>,
    rx: Receiver<Msg>,
}

// ---------------------------------------------------------------- leer

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

#[derive(Deserialize)]
struct ClaudeLine {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    message: Option<ClaudeMsg>,
}

/// Sin el contenido, que es casi todo y no hace falta.
#[derive(Deserialize)]
struct ClaudeMsg {
    id: Option<String>,
    model: Option<String>,
    usage: Option<ClaudeUse>,
}

#[derive(Deserialize)]
struct ClaudeUse {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
}

fn read_file(p: &Path, kind: Kind) -> FileUse {
    let Ok(f) = std::fs::File::open(p) else { return FileUse::default() };
    parse(BufReader::with_capacity(1 << 18, f), kind, &p.to_string_lossy())
}

fn parse(mut r: impl BufRead, kind: Kind, name: &str) -> FileUse {
    let mut out = FileUse::default();
    let mut model = String::new();
    let mut last_total = None;
    let mut buf = Vec::new();
    let iso = |s: Option<&str>| s.and_then(crate::agent::parse_iso);
    loop {
        buf.clear();
        if !r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
            return out;
        }
        let line = String::from_utf8_lossy(&buf);
        match kind {
            Kind::Claude => {
                if !line.contains("\"usage\"") || !line.contains("\"assistant\"") {
                    continue;
                }
                let Ok(l) = serde_json::from_str::<ClaudeLine>(&line) else { continue };
                let (Some(ts), Some(m)) = (iso(l.timestamp.as_deref()), l.message) else { continue };
                let (Some(u), Some(model)) = (m.usage, m.model) else { continue };
                if l.kind != "assistant" || model.starts_with('<') {
                    continue;
                }
                let g = |v: Option<u64>| v.unwrap_or(0);
                let t = Tokens { input: g(u.input_tokens), output: g(u.output_tokens), read: g(u.cache_read_input_tokens), write: g(u.cache_creation_input_tokens) };
                out.entries.push(Entry { id: m.id.unwrap_or_default(), ts, model, t });
            }
            Kind::Codex => {
                if !line.contains("\"turn_context\"") && !line.contains("\"token_count\"") {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let p = &v["payload"];
                if v["type"] == "turn_context" {
                    model = p["model"].as_str().unwrap_or("").to_string();
                    continue;
                }
                let Some(ts) = iso(v["timestamp"].as_str()).filter(|_| p["type"] == "token_count") else { continue };
                let rows = codex_limits(&p["rate_limits"]);
                if !rows.is_empty() {
                    out.limits = Some((ts, rows));
                }
                // El mismo recuento se repite cuando solo cambian los límites.
                let total = p["info"]["total_token_usage"].clone();
                let u = &p["info"]["last_token_usage"];
                if !u.is_object() || last_total.as_ref() == Some(&total) {
                    continue;
                }
                let (read, write) = (n(&u["cached_input_tokens"]), n(&u["cache_write_input_tokens"]));
                let t = Tokens { input: n(&u["input_tokens"]).saturating_sub(read + write), output: n(&u["output_tokens"]), read, write };
                out.entries.push(Entry { id: format!("{}{total}", v["timestamp"]), ts, model: model.clone(), t });
                last_total = Some(total);
            }
            // El recuento de cada sesión va en su cierre.
            Kind::Copilot => {
                if !line.contains("\"session.shutdown\"") {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(ts) = iso(v["timestamp"].as_str()).filter(|_| v["type"] == "session.shutdown") else { continue };
                for (model, m) in v["data"]["modelMetrics"].as_object().into_iter().flatten() {
                    let u = &m["usage"];
                    let (read, write) = (n(&u["cacheReadTokens"]), n(&u["cacheWriteTokens"]));
                    let t = Tokens { input: n(&u["inputTokens"]).saturating_sub(read + write), output: n(&u["outputTokens"]), read, write };
                    out.entries.push(Entry { id: format!("{name}{ts}{model}"), ts, model: model.clone(), t });
                }
            }
        }
    }
}

fn window_name(minutes: u64) -> String {
    match minutes {
        300 => tr("Sesión").into_owned(),
        10080 => tr("Semanal").into_owned(),
        m if m % 1440 == 0 => format!("{} {}", m / 1440, tr("días")),
        m => format!("{} h", m / 60),
    }
}

fn codex_limits(v: &Value) -> Vec<Row> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|k| {
            let w = &v[*k];
            Some(Row { name: window_name(n(&w["window_minutes"])), used: w["used_percent"].as_f64()? / 100.0, resets_at: w["resets_at"].as_i64().unwrap_or(0) })
        })
        .collect()
}

/// Lo que contesta la CLI de Claude a `get_usage`.
fn claude_limits(v: &Value) -> Vec<Row> {
    let when = |v: &Value| v["resets_at"].as_str().and_then(crate::agent::parse_iso).unwrap_or(0);
    let used = |v: &Value, precise: &str, whole: &str| v[precise].as_f64().or_else(|| v[whole].as_f64()).map(|p| p / 100.0);
    let v = &v["rate_limits"];
    let mut out = Vec::new();
    for l in v["limits"].as_array().into_iter().flatten() {
        let scope = &l["scope"];
        let who = scope["model"]["display_name"].as_str().or_else(|| scope["surface"].as_str());
        let name = match (l["kind"].as_str().unwrap_or(""), who) {
            ("session", _) => tr("Sesión").into_owned(),
            ("weekly_all", _) => tr("Semanal").into_owned(),
            (_, Some(w)) => format!("{} · {w}", if l["group"] == "weekly" { tr("Semanal") } else { tr("Sesión") }),
            _ => continue,
        };
        if let Some(used) = used(l, "percent_precise", "percent") {
            out.push(Row { name, used, resets_at: when(l) });
        }
    }
    // Las versiones que no traen la lista.
    if out.is_empty() {
        for (k, name) in [("five_hour", "Sesión"), ("seven_day", "Semanal"), ("seven_day_opus", "Semanal · Opus"), ("seven_day_sonnet", "Semanal · Sonnet")] {
            if let Some(used) = used(&v[k], "utilization_precise", "utilization") {
                out.push(Row { name: tr(name).into_owned(), used, resets_at: when(&v[k]) });
            }
        }
    }
    out
}

/// Le pide los límites a la CLI de Claude: una pregunta de control, que no
/// llega a ningún modelo.
fn ask_claude(cli: &Path) -> Result<Vec<Row>, String> {
    let fail = || tr("Claude Code no ha dicho los límites").into_owned();
    let dir = std::env::temp_dir().join("cid-ia");
    let _ = std::fs::create_dir_all(&dir);
    let mut c = crate::agent::claude::command(cli);
    c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", "user"]);
    c.current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::procs::own_group(&mut c).spawn().map_err(|e| e.to_string())?;
    let (tx, rx) = channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                if v["type"] == "control_response" {
                    let _ = tx.send(v["response"].clone());
                    return;
                }
            }
        });
    }
    // La entrada se queda abierta hasta tener la respuesta.
    let mut stdin = child.stdin.take();
    if let Some(i) = &mut stdin {
        let _ = writeln!(i, "{}", json!({"type": "control_request", "request_id": "cid-uso", "request": {"subtype": "get_usage"}}));
        let _ = i.flush();
    }
    let got = rx.recv_timeout(Duration::from_secs(25));
    drop(stdin);
    crate::procs::kill_tree(&mut child);
    let _ = child.wait();
    let r = got.map_err(|_| fail())?;
    if r["subtype"] != "success" {
        return Err(fail());
    }
    if r["response"]["rate_limits_available"] == false {
        return Ok(Vec::new());
    }
    Some(claude_limits(&r["response"])).filter(|l| !l.is_empty()).ok_or_else(fail)
}

// ---------------------------------------------------------------- contar

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() && depth > 0 {
            walk(&e.path(), depth - 1, out);
        } else if ft.is_file() && e.path().extension().is_some_and(|x| x == "jsonl") {
            out.push(e.path());
        }
    }
}

fn files(kind: Kind) -> Vec<PathBuf> {
    let home = |var: &str, name: &str| std::env::var_os(var).filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| crate::sys::home().map(|h| h.join(name)));
    let dirs = match kind {
        Kind::Claude => crate::agent::claude::config_dir().map(|d| vec![d.join("projects")]),
        Kind::Codex => home("CODEX_HOME", ".codex").map(|d| vec![d.join("sessions"), d.join("archived_sessions")]),
        Kind::Copilot => home("COPILOT_HOME", ".copilot").map(|d| vec![d.join("session-state")]),
    };
    let mut out = Vec::new();
    for d in dirs.into_iter().flatten() {
        walk(&d, 6, &mut out);
    }
    out
}

type Seen = HashMap<PathBuf, (u64, Option<SystemTime>, Arc<FileUse>)>;

/// Lo de todos los ficheros, en varios hilos. Lo leído se guarda: las otras
/// veces solo se leen los que han cambiado.
fn read_all(kind: Kind) -> Vec<Arc<FileUse>> {
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let files = files(kind);
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some(p) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Ok(m) = std::fs::metadata(p) else { continue };
                    let key = (m.len(), m.modified().ok());
                    let old = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|s| s.get(p)).filter(|x| (x.0, x.1) == key).map(|x| x.2.clone());
                    let f = old.unwrap_or_else(|| {
                        let f = Arc::new(read_file(p, kind));
                        SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(p.clone(), (key.0, key.1, f.clone()));
                        f
                    });
                    out.lock().unwrap_or_else(|e| e.into_inner()).push(f);
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Suma por días (los de aquí: `tz`, segundos sobre UTC) y por modelos.
fn count(files: &[Arc<FileUse>], now: i64, tz: i64) -> Counted {
    // Una respuesta se escribe varias veces mientras llega: vale la que más
    // tokens cuenta.
    let mut best: HashMap<&str, &Entry> = HashMap::new();
    let mut loose = Vec::new();
    for e in files.iter().flat_map(|f| &f.entries) {
        if e.id.is_empty() {
            loose.push(e);
            continue;
        }
        let b = best.entry(&e.id).or_insert(e);
        if e.t.total() > b.t.total() {
            *b = e;
        }
    }
    let today = (now + tz).div_euclid(DAY);
    let mut days = [0; 7];
    let mut models: HashMap<String, ModelRow> = HashMap::new();
    for e in best.into_values().chain(loose) {
        let ago = today - (e.ts + tz).div_euclid(DAY);
        let name = model_name(&e.model);
        let m = models.entry(name.clone()).or_insert_with(|| ModelRow { name, ..Default::default() });
        m.all.add(&e.t);
        if (0..7).contains(&ago) {
            days[6 - ago as usize] += e.t.total();
            m.week.add(&e.t);
        }
    }
    let mut models: Vec<ModelRow> = models.into_values().filter(|m| m.all.total() > 0).collect();
    models.sort_by(|a, b| b.all.total().cmp(&a.all.total()).then_with(|| a.name.cmp(&b.name)));
    if models.len() > TOP + 1 {
        let mut rest = ModelRow { name: tr("Otros").into_owned(), ..Default::default() };
        for m in models.drain(TOP..) {
            rest.all.add(&m.all);
            rest.week.add(&m.week);
        }
        models.push(rest);
    }
    Counted { days, models }
}

// ---------------------------------------------------------------- textos

/// `claude-opus-5-5-20260101` → «Opus 5.5»; `gpt-6-luna` → «GPT 6 Luna».
fn model_name(id: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut number = false;
    for p in id.trim_start_matches("claude-").split('-').filter(|p| !p.is_empty()) {
        let digits = p.starts_with(|c: char| c.is_ascii_digit());
        if digits && p.len() == 8 {
            continue;
        }
        match out.last_mut() {
            Some(l) if digits && number => *l = format!("{l}.{p}"),
            _ if p == "gpt" => out.push("GPT".into()),
            _ => out.push(p[..1].to_uppercase() + &p[1..]),
        }
        number = digits;
    }
    if out.is_empty() {
        return tr("Desconocido").into_owned();
    }
    out.join(" ")
}

fn short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..999_500 => format!("{:.0} k", n as f64 / 1e3),
        999_500..99_950_000 => format!("{:.1} M", n as f64 / 1e6),
        _ => format!("{:.0} M", n as f64 / 1e6),
    }
}

/// «4 h 52 min», «6 d 13 h».
fn span(secs: i64) -> String {
    let m = (secs.max(0) + 59) / 60;
    match (m / 1440, m / 60 % 24, m % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

/// El día de la semana de un día contado desde 1970 (que empezó en jueves).
fn weekday(day: i64) -> &'static str {
    ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"][(day + 3).rem_euclid(7) as usize]
}

fn detail(t: &Tokens) -> String {
    format!("{}: {}\n{}: {}\n{}: {}\n{}: {}", tr("Entrada"), short(t.input), tr("Salida"), short(t.output), tr("Leído de la caché"), short(t.read), tr("Escrito en la caché"), short(t.write))
}

// ---------------------------------------------------------------- pintar

impl App {
    pub fn open_usage(&mut self, at: egui::Pos2, ctx: &egui::Context) {
        let agent = self.agent.cur.clone();
        let Some(kind) = kind(&agent) else { return self.pick_agent() };
        // Otra vez el clic derecho: se cierra.
        if self.agent.usage.take().is_some() {
            return;
        }
        let (tx, rx) = channel();
        let tz = self.agent.tz();
        {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let files = read_all(kind);
                if kind == Kind::Codex {
                    let last = files.iter().filter_map(|f| f.limits.as_ref()).max_by_key(|l| l.0);
                    let _ = tx.send(Msg::Limits(last.map(|l| l.1.clone()).ok_or_else(|| tr("Llegan con la primera respuesta").into_owned())));
                }
                let _ = tx.send(Msg::Counted(count(&files, crate::agent::now_secs(), tz)));
                ctx.request_repaint();
            });
        }
        if kind == Kind::Claude {
            let cli = find_cli(self.settings.agent_cli.trim());
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let r = cli.ok_or_else(|| tr("No se encuentra Claude Code").into_owned()).and_then(|c| ask_claude(&c));
                let _ = tx.send(Msg::Limits(r));
                ctx.request_repaint();
            });
        }
        self.agent.usage = Some(Panel { at, ctx: ctx.clone(), agent, opened: Instant::now(), limits: None, counted: None, rx });
    }

    /// La ventanita del uso.
    pub fn agent_usage_ui(&mut self, ctx: &egui::Context) {
        let Some(mut u) = self.agent.usage.take() else { return };
        if u.agent != self.agent.cur {
            return;
        }
        while let Ok(m) = u.rx.try_recv() {
            match m {
                Msg::Limits(l) => u.limits = Some(l),
                Msg::Counted(c) => u.counted = Some(c),
            }
        }
        // Si la CLI no los dice, los que llegaron con la última respuesta.
        if u.agent.is_empty() && matches!(u.limits, Some(Err(_))) {
            let known: Vec<Row> = [("five_hour", "Sesión"), ("seven_day", "Semanal")]
                .iter()
                .filter_map(|(k, name)| {
                    let l = self.agent.limits.get(*k)?;
                    Some(Row { name: tr(name).into_owned(), used: l.utilization.or((l.status == "rejected").then_some(1.0))?, resets_at: l.resets_at })
                })
                .collect();
            if !known.is_empty() {
                u.limits = Some(Ok(known));
            }
        }
        let lk = Look { t: self.theme.clone(), size: self.settings.ui_font_size, radius: 6.0 };
        let (color, name) = (self.agent.color(), self.agent.name());
        let now = crate::agent::now_secs();
        let today = (now + self.agent.tz()).div_euclid(DAY);
        let t = &lk.t;
        let mut go = None;
        let resp = egui::Area::new(Id::unique("cid-usage")).order(egui::Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(u.at).show(ctx, |ui| {
            egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(10.0).inner_margin(14.0).show(ui, |ui| {
                ui.set_width(lk.size * 25.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height((u.at.y - 50.0).max(120.0)).show(ui, |ui| body(ui, &u, &lk, color, &name, now, today));
                ui.add_space(12.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lk.size * 2.0), Sense::hover());
                let w = (r.width() - 8.0) * 0.5;
                for (i, (label, a)) in [("Cambiar el modelo…", Action::PickAgentModel), ("Cambiar de agente…", Action::PickAgent)].into_iter().enumerate() {
                    let b = Rect::from_min_size(pos2(r.left() + i as f32 * (w + 8.0), r.top()), vec2(w, r.height()));
                    if button(ui, b, Id::unique(("cid-usage-b", i)), &tr(label), &lk, true, false).clicked() {
                        go = Some(a);
                    }
                }
            });
        });
        if let Some(a) = go {
            self.actions.push(a);
            return;
        }
        let (pressed, esc, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
        // El botón de la barra ya la cierra él; el clic que la abre no cuenta.
        let on_button = pos.is_some_and(|p| p.distance(u.at) < 30.0) && ctx.input(|i| i.pointer.secondary_down());
        let out = pressed && !on_button && u.opened.elapsed() > Duration::from_millis(100) && pos.is_some_and(|p| !resp.response.rect.contains(p));
        if !esc && !out {
            self.agent.usage = Some(u);
        }
    }
}

fn head(ui: &mut Ui, text: &str, lk: &Look) {
    let s = lk.size;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), s * 1.9), Sense::hover());
    ui.painter().text(pos2(r.left(), r.top() + s * 0.7), Align2::LEFT_CENTER, tr(text).to_uppercase(), ui_bold(s * 0.85), lk.t.muted);
}

fn line(ui: &mut Ui, lk: &Look) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lk.size * 1.7), Sense::hover());
    ui.painter().hline(r.x_range(), r.top() + lk.size * 0.6, egui::Stroke::new(1.0, lk.t.border));
}

fn note(ui: &mut Ui, text: &str, lk: &Look) {
    ui.label(egui::RichText::new(text).font(ui_font(lk.size * 0.9)).color(lk.t.muted));
}

fn meter(p: &egui::Painter, r: Rect, part: f64, color: Color32, lk: &Look) {
    let round = r.height() * 0.5;
    p.rect_filled(r, round, mix(lk.t.surface, lk.t.fg, 0.14));
    let part = part.clamp(0.0, 1.0) as f32;
    if part > 0.0 {
        p.rect_filled(Rect::from_min_size(r.min, vec2((r.width() * part).max(r.height()), r.height())), round, color);
    }
}

fn body(ui: &mut Ui, u: &Panel, lk: &Look, color: Color32, name: &str, now: i64, today: i64) {
    let (t, s) = (&lk.t, lk.size);
    let w = ui.available_width();
    // Copilot no dice los suyos.
    if u.agent != COPILOT_ID {
        head(ui, "Límites", lk);
        match &u.limits {
            None => note(ui, &tr("Preguntando…"), lk),
            Some(Err(e)) => note(ui, e, lk),
            Some(Ok(l)) if l.is_empty() => note(ui, &tr("Esta cuenta no tiene límites de suscripción"), lk),
            Some(Ok(rows)) => {
                for (i, l) in rows.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(s * 0.7);
                    }
                    // Lo guardado de Codex puede ser de antes de renovarse.
                    let over = l.resets_at > 0 && l.resets_at <= now;
                    let used = if over { 0.0 } else { l.used };
                    let (r, _) = ui.allocate_exact_size(vec2(w, s * 3.3), Sense::hover());
                    let p = ui.painter();
                    p.text(pos2(r.left(), r.top() + s * 0.65), Align2::LEFT_CENTER, &l.name, ui_font(s), t.fg);
                    p.text(pos2(r.right(), r.top() + s * 0.65), Align2::RIGHT_CENTER, format!("{:.0} %", used * 100.0), ui_font(s), t.fg);
                    let c = if used >= 0.9 { t.red } else if used >= 0.75 { t.warn } else { color };
                    meter(p, Rect::from_min_size(pos2(r.left(), r.top() + s * 1.55), vec2(w, s * 0.42)), used, c, lk);
                    let when = if over {
                        tr("Ya se ha reiniciado").into_owned()
                    } else if l.resets_at > 0 {
                        format!("{} {}", tr("Se reinicia en"), span(l.resets_at - now))
                    } else {
                        String::new()
                    };
                    p.text(pos2(r.left(), r.top() + s * 2.75), Align2::LEFT_CENTER, when, ui_font(s * 0.88), t.muted);
                }
                if u.agent == CODEX_ID {
                    ui.add_space(s * 0.4);
                    note(ui, &tr("Según la última respuesta de Codex en este equipo"), lk);
                }
            }
        }
        line(ui, lk);
    }
    head(ui, "Tokens por día", lk);
    let Some(c) = &u.counted else {
        note(ui, &tr("Contando…"), lk);
        return;
    };
    if c.models.is_empty() {
        note(ui, &format!("{} {name}", tr("No hay conversaciones guardadas de")), lk);
        return;
    }
    let peak = c.days.iter().copied().max().unwrap_or(0).max(1) as f64;
    for (i, d) in c.days.iter().enumerate() {
        let now = i == 6;
        let (r, _) = ui.allocate_exact_size(vec2(w, s * 1.7), Sense::hover());
        let (font, fg) = if now { (ui_bold(s * 0.95), t.fg) } else { (ui_font(s * 0.95), t.muted) };
        let p = ui.painter();
        let day = if now { "Hoy" } else { weekday(today - 6 + i as i64) };
        p.text(r.left_center(), Align2::LEFT_CENTER, tr(day), font.clone(), fg);
        p.text(r.right_center(), Align2::RIGHT_CENTER, short(*d), font, fg);
        let bar = Rect::from_min_max(pos2(r.left() + s * 3.6, r.center().y - s * 0.21), pos2(r.right() - s * 4.6, r.center().y + s * 0.21));
        meter(p, bar, *d as f64 / peak, if now { color } else { mix(t.surface, t.fg, 0.55) }, lk);
    }
    line(ui, lk);
    head(ui, "Tokens por modelo", lk);
    let top = c.models.iter().map(|m| m.all.total()).max().unwrap_or(0).max(1) as f32;
    for m in &c.models {
        let (r, resp) = ui.allocate_exact_size(vec2(w, s * 2.2), Sense::hover());
        let r = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - s * 0.35));
        let p = ui.painter();
        p.rect_filled(r, lk.radius, mix(t.surface, t.fg, 0.05));
        let part = Rect::from_min_size(r.min, vec2(r.width() * m.all.total() as f32 / top, r.height()));
        p.with_clip_rect(part.intersect(p.clip_rect())).rect_filled(r, lk.radius, alpha(color, 0.28));
        p.text(pos2(r.left() + s * 0.7, r.center().y), Align2::LEFT_CENTER, &m.name, ui_font(s), t.fg);
        p.text(pos2(r.right() - s * 0.7, r.center().y), Align2::RIGHT_CENTER, short(m.all.total()), ui_bold(s * 0.95), t.muted);
        resp.on_hover_text(format!("{}\n{}: {}", detail(&m.all), tr("Últimos 7 días"), short(m.week.total())));
    }
    ui.add_space(s * 0.3);
    note(ui, &tr("Con la caché, de las conversaciones guardadas en este equipo"), lk);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(kind: Kind, text: &str) -> Arc<FileUse> {
        Arc::new(parse(text.as_bytes(), kind, "f"))
    }

    #[test]
    fn cuenta_lo_de_claude() {
        let l = |id: &str, ts: &str, model: &str, out: u64| format!(r#"{{"type":"assistant","timestamp":"{ts}","message":{{"id":"{id}","model":"{model}","content":[{{"type":"text","text":"x"}}],"usage":{{"input_tokens":1,"output_tokens":{out},"cache_read_input_tokens":100,"cache_creation_input_tokens":null}}}}}}"#) + "\n";
        // La misma respuesta, a medias y entera, y copiada en otro fichero.
        let a = l("m1", "2026-12-22T10:00:00.000Z", "claude-opus-5-5", 5) + "no es json\n" + &l("m1", "2026-12-22T10:00:01.000Z", "claude-opus-5-5", 50);
        let b = l("m1", "2026-12-22T10:00:00.000Z", "claude-opus-5-5", 5) + &l("m2", "2026-12-20T23:30:00.000Z", "claude-haiku-4-5-20251001", 9) + &l("m3", "2026-11-01T10:00:00.000Z", "claude-opus-5-5", 899) + &l("m4", "2026-12-22T10:00:00.000Z", "<synthetic>", 7);
        let now = crate::agent::parse_iso("2026-12-22T21:00:00Z").unwrap();
        let c = count(&[read(Kind::Claude, &a), read(Kind::Claude, &b)], now, 3600);
        // Las 23:30 UTC del domingo ya son lunes aquí.
        assert_eq!(c.days, [0, 0, 0, 0, 0, 110, 151]);
        assert_eq!(c.models.iter().map(|m| (m.name.as_str(), m.all.total(), m.week.total())).collect::<Vec<_>>(), [("Opus 5.5", 1151, 151), ("Haiku 4.5", 110, 110)]);
    }

    #[test]
    fn cuenta_lo_de_codex_y_copilot() {
        let count1 = r#"{"timestamp":"2026-12-22T16:10:09.469Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":130},"last_token_usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":30}},"rate_limits":{"primary":{"used_percent":2.0,"window_minutes":300,"resets_at":7},"secondary":{"used_percent":89.0,"window_minutes":10080,"resets_at":8}}}}"#;
        let f = read(Kind::Codex, &format!("{}\n{count1}\n{count1}\n", r#"{"timestamp":"2026-12-22T16:09:06.033Z","type":"turn_context","payload":{"model":"gpt-6.3-astra"}}"#));
        assert_eq!(f.entries.len(), 1);
        assert_eq!((f.entries[0].model.as_str(), f.entries[0].t), ("gpt-6.3-astra", Tokens { input: 20, output: 30, read: 80, write: 0 }));
        let rows = &f.limits.as_ref().unwrap().1;
        assert_eq!((rows.len(), rows[1].used, rows[1].resets_at), (2, 0.89, 8));
        let f = read(Kind::Copilot, r#"{"type":"session.shutdown","timestamp":"2026-12-21T21:00:43Z","data":{"modelMetrics":{"gpt-6-luna":{"usage":{"inputTokens":100,"outputTokens":7,"cacheReadTokens":60,"cacheWriteTokens":10}}}}}"#);
        assert_eq!(f.entries[0].t, Tokens { input: 30, output: 7, read: 60, write: 10 });
    }

    #[test]
    fn limites_de_claude() {
        let v = json!({"rate_limits": {"five_hour": {"utilization": 1}, "limits": [
            {"kind": "session", "group": "session", "percent": 1, "percent_precise": 0.6, "resets_at": "1970-01-02T00:00:01+00:00", "scope": null},
            {"kind": "weekly_all", "group": "weekly", "percent": 10, "resets_at": null, "scope": null},
            {"kind": "weekly_scoped", "group": "weekly", "percent": 0, "scope": {"model": {"display_name": "Fable"}, "surface": null}},
            {"kind": "otra", "percent": 3}]}});
        let l = claude_limits(&v);
        assert_eq!(l.len(), 3);
        assert!((l[0].used - 0.006).abs() < 1e-9 && l[0].resets_at == 86401 && l[1].used == 0.1);
        assert!(l[2].name.ends_with("Fable"));
        // Sin la lista, las ventanas.
        assert_eq!(claude_limits(&json!({"rate_limits": {"five_hour": {"utilization": 50}, "seven_day": null}})).len(), 1);
    }

    #[test]
    fn textos() {
        assert_eq!(model_name("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(model_name("gpt-6.3-astra"), "GPT 6.3 Astra");
        assert_eq!([short(0), short(12_300), short(999_900), short(53_215_130), short(3_105_169_797)], ["0", "12 k", "1.0 M", "53.2 M", "3105 M"]);
        assert_eq!([span(4 * 3600 + 52 * 60), span(6 * DAY + 13 * 3600), span(30)], ["4 h 52 min", "6 d 13 h", "1 min"]);
        assert_eq!((weekday(0), weekday(4)), ("Jue", "Lun"));
    }

    /// Con lo que haya de verdad en este equipo: `cargo test uso_real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn uso_real() {
        for k in [Kind::Claude, Kind::Codex, Kind::Copilot] {
            for _ in 0..2 {
                let t = Instant::now();
                let f = read_all(k);
                let c = count(&f, crate::agent::now_secs(), crate::sys::tz_offset());
                println!("{:?} {} ficheros {:?} {:?}", t.elapsed(), f.len(), c.days, c.models.iter().map(|m| (&m.name, m.all.total())).collect::<Vec<_>>());
            }
        }
        println!("{:?}", find_cli("").map(|c| ask_claude(&c)));
    }
}
