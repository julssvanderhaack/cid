//! El panel de agentes. De momento uno, Claude, con la CLI de Claude Code
//! hablando en JSON por la entrada y la salida (`claude -p --input-format
//! stream-json --output-format stream-json`), como hace la extensión de VS
//! Code: el proceso sigue vivo entre un mensaje y el siguiente, y antes de
//! usar una herramienta que lo necesite pide permiso (o hace una pregunta)
//! en la propia conversación. Una barra lateral a la derecha con la
//! conversación y el historial de las de esta carpeta (las mismas que ve la
//! extensión), y una ventanita con el uso (límites de la sesión de 5 h y de
//! la semana, y tokens por modelo). Los otros agentes, los de
//! `agentes.json` (ver `agents.rs`), comparten la barra: se elige uno
//! pulsando su nombre, y cada uno guarda su conversación mientras se usa
//! otro.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::theme::{alpha, mix};
use crate::widgets::{button, checkbox, outline_button, text_w, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Ui};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// El color de Claude.
pub const CLAUDE: Color32 = Color32::from_rgb(0xd9, 0x77, 0x57);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    User,
    Assistant,
    Tool,
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub role: Role,
    pub text: String,
    /// Aún llegando, trozo a trozo.
    pub streaming: bool,
}

/// Una conversación guardada por Claude Code para esta carpeta.
#[derive(Clone, Debug)]
pub struct Conv {
    pub id: String,
    pub title: String,
    pub when: SystemTime,
}

/// Un límite de uso, tal como lo cuenta la CLI.
#[derive(Clone, Debug, Default)]
pub struct Limit {
    pub status: String,
    pub resets_at: i64,
    pub utilization: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct ModelUse {
    pub input: u64,
    pub output: u64,
    pub cache: u64,
    pub messages: u64,
}

#[derive(Clone, Debug, Default)]
pub struct UsageStats {
    /// Últimas 5 horas y últimos 7 días, por modelo.
    pub five_hours: HashMap<String, ModelUse>,
    pub week: HashMap<String, ModelUse>,
}

enum Ev {
    Json(Value),
    Done(Option<i32>, String),
    /// Lo que contesta un agente de `agentes.json` a la pregunta.
    Reply(String, Result<crate::agents::Reply, String>),
}

/// La conversación de un agente mientras se usa otro.
#[derive(Default)]
struct Stash {
    msgs: Vec<Msg>,
    session: Option<String>,
    cost: f64,
    input: String,
    attached: Vec<PathBuf>,
    pasted: Vec<(String, String, Vec<u8>)>,
    turns: Vec<(String, String)>,
    history: Vec<Conv>,
}

/// Una pregunta de Claude (la herramienta AskUserQuestion) con sus opciones.
#[derive(Clone, Debug)]
pub struct Question {
    pub text: String,
    pub options: Vec<(String, String)>,
    pub answer: Option<String>,
}

/// Lo que Claude pide antes de seguir: permiso para usar una herramienta o
/// la respuesta a unas preguntas.
#[derive(Clone, Debug)]
pub struct Ask {
    id: String,
    pub tool: String,
    /// «Write  src/main.rs», «Bash  cargo build»…
    pub title: String,
    /// La orden entera, lo que se escribe o lo que cambia.
    pub detail: String,
    input: Value,
    /// Lo que propone la CLI para no volver a preguntar («Permitir siempre»).
    suggestions: Value,
    pub questions: Vec<Question>,
}

enum AskAct {
    Allow,
    Always,
    Deny,
    Answer(usize, String),
}

/// La CLI en marcha: sigue viva entre mensajes mientras no cambien el
/// modelo, los permisos o el programa.
struct Proc {
    child: Arc<Mutex<Option<Child>>>,
    stdin: ChildStdin,
    key: (String, String, String),
}

#[derive(Default)]
pub struct AgentState {
    pub open: bool,
    pub history_view: bool,
    pub msgs: Vec<Msg>,
    pub session: Option<String>,
    pub input: String,
    pub running: bool,
    rx: Option<Receiver<Ev>>,
    proc: Option<Proc>,
    pub ask: Option<Ask>,
    turn_done: bool,
    got_delta: bool,
    pub history: Vec<Conv>,
    history_rx: Option<Receiver<Vec<Conv>>>,
    pub limits: HashMap<String, Limit>,
    pub usage_at: Option<egui::Pos2>,
    pub usage: Option<UsageStats>,
    usage_rx: Option<Receiver<UsageStats>>,
    pub models: Vec<(String, String, String)>,
    pub cost: f64,
    pub model_seen: String,
    focus_input: bool,
    tz: Option<i64>,
    /// Ficheros soltados en el panel: van con el próximo mensaje.
    pub attached: Vec<PathBuf>,
    /// Imágenes pegadas del portapapeles: (nombre, tipo, bytes); van con el próximo mensaje.
    pub pasted: Vec<(String, String, Vec<u8>)>,
    pasted_n: usize,
    /// Lo que mide de alto el texto que se está escribiendo (la caja crece
    /// con él hasta un tope y, a partir de ahí, se desplaza por dentro).
    input_h: f32,
    /// Las respuestas ya leídas como Markdown: (mensaje, largo del texto, bloques).
    md: Vec<(usize, usize, Vec<crate::preview::Block>)>,
    pictures: HashMap<String, Option<crate::media::Picture>>,
    /// Lo elegido con el ratón en la conversación.
    pub sel: crate::viewsel::TextSel,
    /// Se ha pulsado en la conversación: Ctrl+C y Ctrl+A son suyos hasta
    /// que se pulse en otro sitio o se teclee otra cosa.
    pub keys: bool,
    /// A dónde llevar la conversación (se arrastra eligiendo fuera de la vista).
    scroll_to: Option<f32>,
    /// Los agentes de `agentes.json` (leídos al abrir el panel o elegir
    /// agente) y, si algo no se entiende, el porqué.
    pub defs: Vec<crate::agents::AgentDef>,
    pub defs_err: Option<String>,
    defs_read: bool,
    /// De quién es la conversación de ahora: «» Claude; si no, el id de un
    /// agente de `agentes.json`.
    pub cur: String,
    /// Las conversaciones de los demás agentes.
    stash: HashMap<String, Stash>,
    /// La pregunta en marcha a un agente de `agentes.json` (para pararla) y
    /// desde cuándo.
    req: Option<crate::agents::Slot>,
    started: Option<Instant>,
    /// Lo hablado con él (pregunta, respuesta): va con la siguiente pregunta.
    turns: Vec<(String, String)>,
}

/// Un texto de la conversación, como una etiqueta, que se puede elegir con
/// el ratón: se apunta en `pieces` y se pinta lo elegido de él.
fn sel_label(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32, pieces: &mut Vec<crate::viewsel::Piece>, sel: Option<(crate::viewsel::TPos, crate::viewsel::TPos)>, sel_col: Color32) {
    let galley = ui.painter().layout(text.to_string(), font, color, ui.available_width());
    let (rect, resp) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        crate::viewsel::paint_piece(ui.painter(), sel, pieces.len(), rect.min, &galley, sel_col);
        ui.painter().galley(rect.min, galley.clone(), color);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let sep = if pieces.is_empty() { "" } else { "\n\n" };
    pieces.push(crate::viewsel::Piece { at: rect.min, galley, sep, lead: String::new() });
}

/// La carpeta donde Claude Code guarda las conversaciones de `root`.
fn project_dir(root: &Path) -> Option<PathBuf> {
    let home = crate::sys::home()?;
    let enc: String = root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(home.join(".claude").join("projects").join(enc))
}

/// La versión de una carpeta de extensión («anthropic.claude-code-2.1.339-win32-x64»).
fn extension_version(name: &str) -> Vec<u32> {
    name.trim_start_matches("anthropic.claude-code-").split(['.', '-']).map_while(|x| x.parse::<u32>().ok()).collect()
}

/// El programa de Claude Code: el de Ajustes; si no, `claude` del `PATH`,
/// el instalado en la carpeta del usuario o el que trae la extensión de
/// VS Code (la más nueva), que es el mismo que usa ella.
pub fn find_cli(setting: &str) -> Option<PathBuf> {
    let s = setting.trim();
    if !s.is_empty() {
        let s = crate::dialogs::expand_home(s);
        return Some(crate::sys::which(&s).unwrap_or_else(|| PathBuf::from(s)));
    }
    if let Some(p) = crate::sys::which("claude") {
        return Some(p);
    }
    let home = crate::sys::home()?;
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    let mut places = vec![home.join(".local").join("bin").join(exe), home.join(".claude").join("local").join(exe)];
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            places.push(PathBuf::from(a).join("npm").join("claude.cmd"));
        }
    }
    if let Some(p) = places.into_iter().find(|p| p.is_file()) {
        return Some(p);
    }
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for dir in [".vscode", ".vscode-insiders", ".vscode-oss", ".vscode-server", ".cursor", ".windsurf"] {
        let Ok(rd) = std::fs::read_dir(home.join(dir).join("extensions")) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("anthropic.claude-code-") {
                continue;
            }
            let bin = e.path().join("resources").join("native-binary").join(exe);
            let ver = extension_version(&name);
            if bin.is_file() && best.as_ref().is_none_or(|b| ver > b.0) {
                best = Some((ver, bin));
            }
        }
    }
    best.map(|b| b.1)
}

/// El texto de un mensaje de usuario guardado (sin los resultados de herramientas).
fn user_text(v: &Value) -> Option<String> {
    let c = v.pointer("/message/content")?;
    if let Some(s) = c.as_str() {
        return Some(s.to_string());
    }
    let parts: Vec<String> = c.as_array()?.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str().map(str::to_string)).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// Quita el contexto que añadimos al principio del mensaje.
fn strip_context(s: &str) -> &str {
    if s.starts_with("[Cid] ") {
        s.split_once("\n\n").map(|(_, r)| r).unwrap_or(s)
    } else {
        s
    }
}

fn list_history(root: &Path) -> Vec<Conv> {
    let Some(dir) = project_dir(root) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        let Ok(f) = std::fs::File::open(&p) else { continue };
        let mut title = None;
        for line in BufReader::new(f).lines().map_while(Result::ok).take(400) {
            if !line.contains("\"type\":\"user\"") && !line.contains("\"type\":\"summary\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["type"] == "summary" {
                if let Some(s) = v["summary"].as_str() {
                    title = Some(s.to_string());
                    break;
                }
            }
            if v["type"] == "user" && v["isMeta"] != true {
                if let Some(t) = user_text(&v) {
                    let t = strip_context(&t).trim();
                    if !t.is_empty() && !t.starts_with('<') {
                        title = Some(t.lines().next().unwrap_or("").chars().take(90).collect());
                        break;
                    }
                }
            }
        }
        let Some(title) = title else { continue };
        out.push(Conv { id: p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), title, when });
    }
    out.sort_by(|a, b| b.when.cmp(&a.when));
    out
}

fn load_conversation(root: &Path, id: &str) -> Vec<Msg> {
    let Some(dir) = project_dir(root) else { return vec![] };
    let Ok(f) = std::fs::File::open(dir.join(format!("{id}.jsonl"))) else { return vec![] };
    let mut msgs: Vec<Msg> = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v["type"].as_str() {
            Some("user") if v["isMeta"] != true => {
                if let Some(t) = user_text(&v) {
                    let t = strip_context(&t).trim().to_string();
                    if !t.is_empty() && !t.starts_with('<') {
                        msgs.push(Msg { role: Role::User, text: t, streaming: false });
                    }
                }
            }
            Some("assistant") => {
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") => {
                            let t = b["text"].as_str().unwrap_or("").trim().to_string();
                            if !t.is_empty() {
                                msgs.push(Msg { role: Role::Assistant, text: t, streaming: false });
                            }
                        }
                        Some("tool_use") => msgs.push(Msg { role: Role::Tool, text: tool_summary(b), streaming: false }),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    msgs
}

/// «Edit src/main.rs», «Bash cargo build»…
fn tool_summary(b: &Value) -> String {
    let name = b["name"].as_str().unwrap_or("?");
    let inp = &b["input"];
    let arg = ["file_path", "path", "command", "pattern", "url", "query", "description", "notebook_path"]
        .iter()
        .find_map(|k| inp[*k].as_str())
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(120)
        .collect::<String>();
    if arg.is_empty() {
        name.to_string()
    } else {
        format!("{name}  {arg}")
    }
}

/// Días desde 1970 de una fecha civil.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// «2026-12-08T10:00:00.000Z» → segundos.
fn parse_iso(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let days = days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?);
    Some(days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn scan_usage() -> UsageStats {
    let mut st = UsageStats::default();
    let Some(home) = crate::sys::home() else { return st };
    let base = home.join(".claude").join("projects");
    let now = now_secs();
    let week_ago = SystemTime::now() - Duration::from_secs(7 * 86400);
    let mut seen = std::collections::HashSet::new();
    let Ok(dirs) = std::fs::read_dir(&base) else { return st };
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_none_or(|x| x != "jsonl") || f.metadata().and_then(|m| m.modified()).is_ok_and(|m| m < week_ago) {
                continue;
            }
            let Ok(file) = std::fs::File::open(&p) else { continue };
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                if !line.contains("\"usage\"") || !line.contains("\"type\":\"assistant\"") {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(ts) = v["timestamp"].as_str().and_then(parse_iso) else { continue };
                if now - ts > 7 * 86400 {
                    continue;
                }
                let id = v.pointer("/message/id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if !id.is_empty() && !seen.insert(id) {
                    continue;
                }
                let model = v.pointer("/message/model").and_then(|x| x.as_str()).unwrap_or("?").to_string();
                if model.starts_with('<') {
                    continue;
                }
                let u = &v["message"]["usage"];
                let g = |k: &str| u[k].as_u64().unwrap_or(0);
                let add = |m: &mut ModelUse| {
                    m.input += g("input_tokens");
                    m.output += g("output_tokens");
                    m.cache += g("cache_creation_input_tokens") + g("cache_read_input_tokens");
                    m.messages += 1;
                };
                add(st.week.entry(model.clone()).or_default());
                if now - ts <= 5 * 3600 {
                    add(st.five_hours.entry(model).or_default());
                }
            }
        }
    }
    st
}

fn load_models() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if let Some(home) = crate::sys::home() {
        let dir = home.join(".claude").join("cache").join("model-catalog");
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.ends_with("-cc.json") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                for m in v.pointer("/catalog/config/models").and_then(|m| m.as_array()).into_iter().flatten() {
                    if m["section"] != "main" {
                        continue;
                    }
                    let id = m["id"].as_str().unwrap_or("").to_string();
                    let n = m["name"].as_str().unwrap_or(&id).to_string();
                    let d = m["description"].as_str().unwrap_or("").to_string();
                    if !id.is_empty() && !out.iter().any(|(i, _, _)| *i == id) {
                        out.push((id, n, d));
                    }
                }
            }
        }
    }
    if out.is_empty() {
        for (id, n) in [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")] {
            out.push((id.into(), n.into(), String::new()));
        }
    }
    out
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1e6)
    } else if n >= 1000 {
        format!("{:.0} k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

impl AgentState {
    /// El agente de `agentes.json` de la conversación de ahora (None: Claude).
    pub fn other(&self) -> Option<&crate::agents::AgentDef> {
        if self.cur.is_empty() {
            return None;
        }
        self.defs.iter().find(|d| d.id == self.cur)
    }

    /// El nombre, el color y el icono del agente de ahora.
    pub fn name(&self) -> String {
        self.other().map(|d| d.nombre.clone()).unwrap_or_else(|| "Claude".to_string())
    }

    pub fn color(&self) -> Color32 {
        self.other().map(|d| d.color).unwrap_or(CLAUDE)
    }

    pub fn icon(&self) -> crate::widgets::Icon {
        if self.other().is_some() {
            crate::widgets::Icon::DocSearch
        } else {
            crate::widgets::Icon::Claude
        }
    }

    /// Lee (otra vez) `agentes.json`.
    pub fn read_defs(&mut self) {
        let (defs, err) = crate::agents::load();
        self.defs = defs;
        self.defs_err = err;
        self.defs_read = true;
    }

    fn tz(&mut self) -> i64 {
        *self.tz.get_or_insert_with(crate::sys::tz_offset)
    }

    /// Una línea de JSON a la CLI.
    fn write_line(&mut self, v: &Value) -> bool {
        let Some(p) = &mut self.proc else { return false };
        let mut line = v.to_string();
        line.push('\n');
        p.stdin.write_all(line.as_bytes()).and_then(|_| p.stdin.flush()).is_ok()
    }

    /// Contesta a lo que pedía la CLI.
    fn respond(&mut self, id: &str, response: Value) {
        self.write_line(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}}));
    }

    fn answer(&mut self, act: AskAct) {
        let Some(mut ask) = self.ask.take() else { return };
        match act {
            AskAct::Allow | AskAct::Always => {
                let mut r = json!({"behavior": "allow", "updatedInput": ask.input});
                if matches!(act, AskAct::Always) && ask.suggestions.as_array().is_some_and(|a| !a.is_empty()) {
                    r["updatedPermissions"] = ask.suggestions.clone();
                }
                self.respond(&ask.id, r);
            }
            AskAct::Deny => {
                self.respond(&ask.id, json!({"behavior": "deny", "message": "El usuario no lo ha permitido."}));
                self.msgs.push(Msg { role: Role::Info, text: format!("{} {}", tr("No permitido:"), ask.title), streaming: false });
            }
            AskAct::Answer(i, label) => {
                if let Some(q) = ask.questions.get_mut(i) {
                    q.answer = Some(label);
                }
                // Con todas contestadas, se mandan.
                if ask.questions.iter().all(|q| q.answer.is_some()) {
                    let mut input = ask.input.clone();
                    let answers: serde_json::Map<String, Value> = ask.questions.iter().map(|q| (q.text.clone(), Value::String(q.answer.clone().unwrap_or_default()))).collect();
                    for q in &ask.questions {
                        self.msgs.push(Msg { role: Role::Info, text: format!("{} → {}", q.text, q.answer.clone().unwrap_or_default()), streaming: false });
                    }
                    input["answers"] = Value::Object(answers);
                    self.respond(&ask.id, json!({"behavior": "allow", "updatedInput": input}));
                } else {
                    self.ask = Some(ask);
                }
            }
        }
    }

    /// Para la CLI (y lo que haya lanzado) y olvida lo que estuviera pidiendo.
    fn kill(&mut self) {
        if let Some(p) = self.proc.take() {
            if let Some(ch) = p.child.lock().unwrap().as_mut() {
                crate::sys::kill_tree(ch);
            }
        }
        if let Some(slot) = self.req.take() {
            if let Some(ch) = slot.lock().unwrap().as_mut() {
                crate::sys::kill_tree(ch);
            }
        }
        self.started = None;
        self.rx = None;
        self.ask = None;
        self.running = false;
        for m in &mut self.msgs {
            m.streaming = false;
        }
    }

    /// «a las 18:30», o «el día 12 a las 9:00» si no es hoy.
    fn when(&mut self, ts: i64) -> String {
        let tz = self.tz();
        let local = ts + tz;
        let today = (now_secs() + tz).div_euclid(86400);
        let day = local.div_euclid(86400);
        let hm = format!("{}:{:02}", local.rem_euclid(86400) / 3600, local.rem_euclid(3600) / 60);
        if day == today {
            format!("{} {hm}", tr("a las"))
        } else {
            // El día del mes.
            let z = day + 719468;
            let era = z.div_euclid(146097);
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            format!("{} {d} {} {hm}", tr("el día"), tr("a las"))
        }
    }

    fn push_text(&mut self, text: &str) {
        match self.msgs.last_mut() {
            Some(m) if m.role == Role::Assistant && m.streaming => m.text.push_str(text),
            _ => self.msgs.push(Msg { role: Role::Assistant, text: text.to_string(), streaming: true }),
        }
    }

    fn handle(&mut self, v: &Value) {
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => {
                if let Some(s) = v["session_id"].as_str() {
                    self.session = Some(s.to_string());
                }
                if let Some(m) = v["model"].as_str() {
                    self.model_seen = m.to_string();
                }
            }
            Some("stream_event") => {
                let e = &v["event"];
                if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                    if let Some(t) = e["delta"]["text"].as_str() {
                        self.got_delta = true;
                        self.push_text(t);
                    }
                }
            }
            Some("assistant") => {
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") if !self.got_delta => {
                            let t = b["text"].as_str().unwrap_or("");
                            self.push_text(t);
                        }
                        Some("tool_use") => self.msgs.push(Msg { role: Role::Tool, text: tool_summary(b), streaming: false }),
                        _ => {}
                    }
                }
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                self.got_delta = false;
            }
            Some("user") => {
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if b["type"] == "tool_result" && b["is_error"] == true {
                        let t = match &b["content"] {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        let first: String = t.lines().next().unwrap_or("").chars().take(200).collect();
                        self.msgs.push(Msg { role: Role::Error, text: first, streaming: false });
                    }
                }
            }
            Some("rate_limit_event") => {
                let i = &v["rate_limit_info"];
                let kind = i["rateLimitType"].as_str().unwrap_or("five_hour").to_string();
                let util = i["utilization"].as_f64().or_else(|| i["usedPercentage"].as_f64().map(|p| p / 100.0));
                self.limits.insert(
                    kind,
                    Limit { status: i["status"].as_str().unwrap_or("").to_string(), resets_at: i["resetsAt"].as_i64().unwrap_or(0), utilization: util },
                );
                // Las ventanas, cada una con lo usado (sesión de 5 h, semana…).
                for (k, w) in i["unifiedWindows"].as_object().into_iter().flatten() {
                    self.limits.insert(
                        k.clone(),
                        Limit { status: w["status"].as_str().unwrap_or("").to_string(), resets_at: w["resetsAt"].as_i64().unwrap_or(0), utilization: w["utilization"].as_f64() },
                    );
                }
            }
            // La CLI pide algo antes de seguir: permiso para una herramienta
            // o, con AskUserQuestion, que se elija entre unas opciones.
            Some("control_request") => {
                let id = v["request_id"].as_str().unwrap_or("").to_string();
                let r = &v["request"];
                if r["subtype"] == "can_use_tool" {
                    for m in &mut self.msgs {
                        m.streaming = false;
                    }
                    self.ask = Some(Ask::new(id, r));
                } else {
                    self.write_line(&json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": "Cid no sabe contestar a esto"}}));
                }
            }
            Some("control_cancel_request") => {
                if self.ask.as_ref().is_some_and(|a| v["request_id"] == a.id.as_str()) {
                    self.ask = None;
                }
            }
            Some("result") => {
                if let Some(c) = v["total_cost_usd"].as_f64() {
                    self.cost += c;
                }
                if let Some(s) = v["session_id"].as_str() {
                    self.session = Some(s.to_string());
                }
                if v["is_error"] == true {
                    let t = v["result"].as_str().map(str::to_string).unwrap_or_else(|| v["subtype"].as_str().unwrap_or("error").to_string());
                    self.msgs.push(Msg { role: Role::Error, text: t, streaming: false });
                }
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                // El turno ha acabado; la CLI se queda esperando el siguiente.
                self.turn_done = true;
                self.ask = None;
            }
            _ => {}
        }
    }
}

impl Ask {
    fn new(id: String, r: &Value) -> Self {
        let tool = r["tool_name"].as_str().unwrap_or("?").to_string();
        let input = r["input"].clone();
        let questions = if tool == "AskUserQuestion" {
            input["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|q| Question {
                    text: q["question"].as_str().unwrap_or("").to_string(),
                    options: q["options"].as_array().into_iter().flatten().map(|o| (o["label"].as_str().unwrap_or("").to_string(), o["description"].as_str().unwrap_or("").to_string())).collect(),
                    answer: None,
                })
                .collect()
        } else {
            vec![]
        };
        let title = tool_summary(&json!({"name": r["display_name"].as_str().unwrap_or(&tool), "input": input}));
        Ask { id, title, detail: ask_detail(&tool, &input), tool, input, suggestions: r["permission_suggestions"].clone(), questions }
    }
}

/// Lo que se va a hacer, para decidir: la orden entera, lo que se escribe
/// o lo que cambia (lo viejo con «-» y lo nuevo con «+»).
fn ask_detail(tool: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or("");
    let cut = |text: String| {
        let lines: Vec<&str> = text.lines().collect();
        let mut out: String = lines.iter().take(14).map(|l| l.chars().take(200).collect::<String>()).collect::<Vec<_>>().join("\n");
        if lines.len() > 14 {
            out.push_str(&format!("\n… (+{})", lines.len() - 14));
        }
        out
    };
    match tool {
        "Bash" | "PowerShell" => cut(s("command").to_string()),
        "Write" => cut(s("content").to_string()),
        "Edit" => {
            let old: Vec<String> = s("old_string").lines().map(|l| format!("- {l}")).collect();
            let new: Vec<String> = s("new_string").lines().map(|l| format!("+ {l}")).collect();
            cut(old.into_iter().chain(new).collect::<Vec<_>>().join("\n"))
        }
        "ExitPlanMode" => cut(s("plan").to_string()),
        "WebFetch" | "WebSearch" | "Read" | "Glob" | "Grep" | "AskUserQuestion" => String::new(),
        _ => match input.as_object() {
            Some(o) if !o.is_empty() => cut(serde_json::to_string_pretty(input).unwrap_or_default()),
            _ => String::new(),
        },
    }
}

impl App {
    pub fn agent_tick(&mut self) {
        // El agente elegido (en Ajustes, que comparten las ventanas): si ya
        // no está en agentes.json, Claude.
        if !self.agent.defs_read && (self.agent.open || !self.settings.agent_active.is_empty()) {
            self.agent.read_defs();
        }
        let want = if self.agent.defs.iter().any(|d| d.id == self.settings.agent_active) { self.settings.agent_active.clone() } else { String::new() };
        if want != self.agent.cur {
            self.switch_agent(&want);
        }
        let a = &mut self.agent;
        if let Some(rx) = &a.history_rx {
            if let Ok(h) = rx.try_recv() {
                a.history = h;
                a.history_rx = None;
            }
        }
        if let Some(rx) = &a.usage_rx {
            if let Ok(u) = rx.try_recv() {
                a.usage = Some(u);
                a.usage_rx = None;
            }
        }
        let Some(rx) = a.rx.take() else { return };
        let mut done = None;
        let mut reply = None;
        let mut keep = true;
        loop {
            match rx.try_recv() {
                Ok(Ev::Json(v)) => a.handle(&v),
                Ok(Ev::Done(code, err)) => {
                    done = Some((code, err));
                    keep = false;
                    break;
                }
                Ok(Ev::Reply(q, r)) => {
                    reply = Some((q, r));
                    keep = false;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    keep = false;
                    break;
                }
            }
        }
        let turn_done = std::mem::take(&mut a.turn_done);
        if keep {
            a.rx = Some(rx);
            if turn_done {
                a.running = false;
            }
        } else {
            // La CLI se ha ido (o no llegó a arrancar).
            a.running = false;
            a.proc = None;
            a.ask = None;
            for m in &mut a.msgs {
                m.streaming = false;
            }
            if let Some((code, err)) = done {
                if code != Some(0) && !err.trim().is_empty() && !a.msgs.iter().rev().take(1).any(|m| m.role == Role::Error) {
                    a.msgs.push(Msg { role: Role::Error, text: err.trim().lines().last().unwrap_or("").to_string(), streaming: false });
                }
            }
            a.req = None;
            a.started = None;
        }
        if let Some((q, r)) = reply {
            self.got_reply(q, r);
        }
        if turn_done || !keep {
            // Lo que Claude haya cambiado se vuelve a leer (files_tick), y la lista de conversaciones.
            self.refresh_history();
        }
    }

    pub fn refresh_history(&mut self) {
        let root = self.root.clone();
        let other = self.agent.other().map(|d| d.id.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(match other {
                Some(id) => crate::agents::list(&id, &root),
                None => list_history(&root),
            });
        });
        self.agent.history_rx = Some(rx);
    }

    /// Pasa la barra a otro agente («» Claude): lo que estuviera haciendo se
    /// para, y su conversación se guarda para cuando se vuelva a él.
    fn switch_agent(&mut self, to: &str) {
        self.stop_agent();
        let a = &mut self.agent;
        let old = Stash {
            msgs: std::mem::take(&mut a.msgs),
            session: a.session.take(),
            cost: std::mem::take(&mut a.cost),
            input: std::mem::take(&mut a.input),
            attached: std::mem::take(&mut a.attached),
            pasted: std::mem::take(&mut a.pasted),
            turns: std::mem::take(&mut a.turns),
            history: std::mem::take(&mut a.history),
        };
        a.stash.insert(std::mem::replace(&mut a.cur, to.to_string()), old);
        let new = a.stash.remove(to).unwrap_or_default();
        a.msgs = new.msgs;
        a.session = new.session;
        a.cost = new.cost;
        a.input = new.input;
        a.attached = new.attached;
        a.pasted = new.pasted;
        a.turns = new.turns;
        a.history = new.history;
        a.history_rx = None;
        a.md.clear();
        a.sel.clear();
        a.keys = false;
        a.focus_input = a.open;
        if a.open && (a.history_view || a.history.is_empty()) {
            self.refresh_history();
        }
    }

    /// Elegir agente: Claude o uno de `agentes.json` (que se vuelve a leer).
    pub fn pick_agent(&mut self) {
        self.agent.read_defs();
        let mark = |on: bool| if on { "• " } else { "" };
        let mut items: Vec<(String, Action)> = vec![(format!("{}Claude\t{}", mark(self.agent.cur.is_empty()), tr("Claude Code, en la carpeta del proyecto")), Action::SetAgent(String::new()))];
        for d in &self.agent.defs {
            let desc = if d.descripcion.is_empty() { d.url.clone() } else { d.descripcion.clone() };
            items.push((format!("{}{}\t{desc}", mark(self.agent.cur == d.id), d.nombre), Action::SetAgent(d.id.clone())));
        }
        if let Some(e) = &self.agent.defs_err {
            self.say(e.clone(), true);
        }
        items.push((format!("{}\t{}", tr("Editar agentes.json…"), tr("Los agentes y sus códigos (no va en el repositorio)")), Action::OpenAgentsFile));
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr("Agente de IA"), items));
    }

    pub fn set_agent(&mut self, id: String) {
        if self.settings.agent_active != id {
            self.settings.agent_active = id;
            self.settings.save();
        }
        self.agent.open = true;
        self.agent.focus_input = true;
    }

    /// Abre `agentes.json` en el editor (con un ejemplo si aún no existe).
    pub fn open_agents_file(&mut self) {
        let Some(p) = crate::agents::path() else { return };
        if !p.exists() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(&p, crate::agents::TEMPLATE) {
                self.say(format!("{}: {e}", p.display()), true);
                return;
            }
        }
        // Lo que se cambie en él vale al volver a elegir agente (se vuelve a leer).
        self.open_path(&p);
    }

    /// Guarda la conversación con el agente de `agentes.json`.
    fn save_other(&self) {
        let (Some(d), Some(id)) = (self.agent.other(), self.agent.session.as_ref()) else { return };
        let a = &self.agent;
        let saved = crate::agents::Saved { msgs: a.msgs.clone(), turns: a.turns.clone(), cost: a.cost };
        crate::agents::save(&d.id, id, &self.root, &saved);
    }

    /// Una cantidad en euros, con coma si la interfaz va en español.
    fn euros(&self, x: f64) -> String {
        let s = format!("{x:.4} €");
        if self.settings.lang == "en" {
            s
        } else {
            s.replace('.', ",")
        }
    }

    /// Ha llegado la respuesta de un agente de `agentes.json`.
    fn got_reply(&mut self, question: String, r: Result<crate::agents::Reply, String>) {
        match r {
            Ok(rep) => {
                let cost = rep.conv_eur.unwrap_or(self.agent.cost + rep.turn_eur.unwrap_or(0.0));
                let mut note = tr("Respuesta generada por IA").into_owned();
                if let Some(t) = rep.turn_eur {
                    note.push_str(&format!(" · {} {}", tr("esta consulta"), self.euros(t)));
                }
                if rep.conv_eur.is_some() || rep.turn_eur.is_some() {
                    note.push_str(&format!(" · {} {}", tr("conversación"), self.euros(cost)));
                }
                let a = &mut self.agent;
                a.msgs.push(Msg { role: Role::Assistant, text: if rep.text.is_empty() { tr("(sin respuesta)").into_owned() } else { rep.text }, streaming: false });
                a.msgs.push(Msg { role: Role::Info, text: note, streaming: false });
                a.turns.push((question, rep.answer));
                a.cost = cost;
            }
            Err(e) => self.agent.msgs.push(Msg { role: Role::Error, text: tr(&e).into_owned(), streaming: false }),
        }
        self.save_other();
    }

    /// Pregunta al agente de `agentes.json`: en su propio hilo, que tarda.
    fn send_to_other(&mut self, ctx: &egui::Context, def: crate::agents::AgentDef, text: String) {
        // Con «contexto», lo elegido en el editor va con la pregunta.
        let mut question = text.clone();
        let mut shown = text;
        if self.settings.agent_context {
            if let Some(sel) = self.doc().filter(|d| !d.is_media()).and_then(|d| d.selected_text()).filter(|s| !s.trim().is_empty()) {
                let sel: String = sel.chars().take(4000).collect();
                question = format!("{question}\n\nTexto seleccionado en el editor:\n\"\"\"\n{}\n\"\"\"", sel.trim());
                shown = format!("{shown}\n[{}]", tr("con la selección"));
            }
        }
        let a = &mut self.agent;
        a.msgs.push(Msg { role: Role::User, text: shown, streaming: false });
        if a.session.is_none() {
            a.session = Some(crate::agents::new_id());
        }
        let slot: crate::agents::Slot = Arc::new(Mutex::new(None));
        let (turns, cost, s2) = (a.turns.clone(), a.cost, slot.clone());
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let r = crate::agents::ask(&def, &question, &turns, cost, &s2);
            let _ = tx.send(Ev::Reply(question, r));
            c2.request_repaint();
        });
        a.req = Some(slot);
        a.rx = Some(rx);
        a.running = true;
        a.started = Some(Instant::now());
        self.save_other();
    }

    pub fn toggle_agent(&mut self) {
        self.agent.open = !self.agent.open;
        if self.agent.open {
            self.agent.read_defs();
            self.agent.focus_input = true;
            if self.agent.history.is_empty() {
                self.refresh_history();
            }
        }
    }

    pub fn open_usage(&mut self, at: egui::Pos2) {
        self.agent.usage_at = Some(at);
        if self.agent.models.is_empty() {
            self.agent.models = load_models();
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(scan_usage());
        });
        self.agent.usage_rx = Some(rx);
    }

    pub fn pick_agent_model(&mut self) {
        if self.agent.models.is_empty() {
            self.agent.models = load_models();
        }
        let cur = self.settings.agent_model.clone();
        let mut items: Vec<(String, Action)> = vec![(
            format!("{}{}\t{}", if cur.is_empty() { "• " } else { "" }, tr("El de Claude Code por defecto"), ""),
            Action::SetAgentModel(String::new()),
        )];
        for (id, name, desc) in &self.agent.models {
            let mark = if *id == cur { "• " } else { "" };
            items.push((format!("{mark}{name}\t{desc}"), Action::SetAgentModel(id.clone())));
        }
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr("Modelo de Claude"), items));
    }

    pub fn new_conversation(&mut self) {
        self.stop_agent();
        let a = &mut self.agent;
        a.msgs.clear();
        a.sel.clear();
        a.session = None;
        a.cost = 0.0;
        a.turns.clear();
        a.history_view = false;
        a.focus_input = true;
    }

    pub fn open_conversation(&mut self, id: String) {
        self.stop_agent();
        let (msgs, turns, cost) = match self.agent.other() {
            Some(d) => {
                let s = crate::agents::load_conv(&d.id, &id).unwrap_or_default();
                (s.msgs, s.turns, s.cost)
            }
            None => (load_conversation(&self.root, &id), vec![], 0.0),
        };
        let a = &mut self.agent;
        a.msgs = msgs;
        a.turns = turns;
        a.sel.clear();
        a.session = Some(id);
        a.cost = cost;
        a.history_view = false;
        a.focus_input = true;
    }

    /// Para lo que esté haciendo (y la CLI: la siguiente vez se retoma la
    /// conversación donde estaba).
    pub fn stop_agent(&mut self) {
        if self.agent.running {
            self.agent.msgs.push(Msg { role: Role::Info, text: tr("Parado.").into_owned(), streaming: false });
        }
        self.agent.kill();
    }

    /// Ficheros soltados en el panel: se le dan a Claude con el próximo mensaje.
    pub fn agent_attach(&mut self, paths: Vec<PathBuf>) {
        if let Some(d) = self.agent.other() {
            let msg = format!("{} {}", d.nombre, tr("no lee ficheros: pregúntale con texto (o elige el texto en el editor)"));
            self.say(msg, true);
            return;
        }
        let a = &mut self.agent;
        for p in paths {
            if !a.attached.contains(&p) {
                a.attached.push(p);
            }
        }
        a.history_view = false;
        a.focus_input = true;
    }

    /// Si el portapapeles trae una imagen (y no texto), se adjunta al mensaje.
    /// Devuelve true si la ha cogido.
    fn paste_image_to_agent(&mut self, from_event: bool) -> bool {
        if self.agent.other().is_some() {
            return false;
        }
        let types = crate::sys::clip_types();
        let has_text = types.iter().any(|t| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING");
        let Some(mime) = types.iter().find(|t| matches!(t.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp")).cloned() else { return false };
        if has_text && !from_event {
            return false;
        }
        let Some(bytes) = crate::sys::clip(&mime) else { return false };
        if bytes.len() > 20 * 1024 * 1024 {
            return false;
        }
        let ext = match mime.as_str() {
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            _ => "png",
        };
        let a = &mut self.agent;
        a.pasted_n += 1;
        a.pasted.push((format!("imagen-{}.{ext}", a.pasted_n), mime, bytes));
        a.focus_input = true;
        true
    }

    /// Lanza la CLI, que se queda leyendo mensajes por su entrada.
    fn start_agent(&mut self, key: &(String, String, String), ctx: &egui::Context) -> bool {
        let Some(cli) = find_cli(&key.2) else {
            self.agent.msgs.push(Msg { role: Role::Error, text: tr("No se encuentra Claude Code: instálalo (o la extensión de VS Code) o indica el programa en Ajustes → Modelos de IA").into_owned(), streaming: false });
            return false;
        };
        let mut cmd = crate::sys::command(&cli);
        cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
        // Los permisos se piden aquí, por la entrada y la salida.
        cmd.args(["--permission-prompt-tool", "stdio", "--permission-mode", &key.1]);
        if !key.0.is_empty() {
            cmd.args(["--model", &key.0]);
        }
        if let Some(s) = &self.agent.session {
            cmd.args(["--resume", s]);
        }
        cmd.current_dir(&self.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.agent.msgs.push(Msg { role: Role::Error, text: format!("{} «{}»: {e}", tr("No se pudo lanzar"), cli.display()), streaming: false });
                return false;
            }
        };
        let Some(stdin) = child.stdin.take() else { return false };
        let out = child.stdout.take();
        let err = child.stderr.take();
        let shared = Arc::new(Mutex::new(Some(child)));
        let (tx, rx) = channel();
        let errbuf = Arc::new(Mutex::new(String::new()));
        if let Some(err) = err {
            let eb = errbuf.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(err).lines().map_while(Result::ok) {
                    let mut g = eb.lock().unwrap();
                    g.push_str(&l);
                    g.push('\n');
                }
            });
        }
        let c2 = ctx.clone();
        let waiter = shared.clone();
        std::thread::spawn(move || {
            if let Some(out) = out {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if tx.send(Ev::Json(v)).is_err() {
                            break;
                        }
                        c2.request_repaint();
                    }
                }
            }
            let code = waiter.lock().unwrap().as_mut().and_then(|c| c.wait().ok()).and_then(|s| s.code());
            std::thread::sleep(Duration::from_millis(30));
            let _ = tx.send(Ev::Done(code, errbuf.lock().unwrap().clone()));
            c2.request_repaint();
        });
        let a = &mut self.agent;
        a.rx = Some(rx);
        a.proc = Some(Proc { child: shared, stdin, key: key.clone() });
        true
    }

    /// Manda un mensaje a la CLI (lanzándola si hace falta) y va leyendo lo
    /// que contesta.
    pub fn send_to_agent(&mut self, ctx: &egui::Context) {
        let mut text = self.agent.input.trim().to_string();
        if (text.is_empty() && self.agent.attached.is_empty() && self.agent.pasted.is_empty()) || self.agent.running {
            return;
        }
        self.agent.input.clear();
        if let Some(def) = self.agent.other().cloned() {
            if text.is_empty() {
                return;
            }
            self.send_to_other(ctx, def, text);
            return;
        }
        let attached = std::mem::take(&mut self.agent.attached);
        let pasted = std::mem::take(&mut self.agent.pasted);
        if text.is_empty() {
            text = if attached.is_empty() { tr("Mira esta imagen.").into_owned() } else { tr("Mira estos ficheros.").into_owned() };
        }
        // El contexto: el fichero activo y lo elegido, y los ficheros adjuntos.
        // Va todo en el primer párrafo (ver `strip_context`).
        let mut context: Vec<String> = Vec::new();
        if self.settings.agent_context {
            if let Some(d) = self.doc().filter(|d| !d.is_media() && !d.temp) {
                if let Some(p) = &d.path {
                    let rel = p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned();
                    let line = d.buf.line_of(d.caret.min(d.buf.len_chars())) + 1;
                    let sel = d.selection().map(|(a, b)| format!("; {} {}-{}", tr("selección: líneas"), d.buf.line_of(a) + 1, d.buf.line_of(b) + 1)).unwrap_or_default();
                    context.push(format!("Fichero abierto en el editor: {rel}, línea {line}{sel}."));
                }
            }
        }
        let mut shown = text.clone();
        if !attached.is_empty() {
            context.push("Ficheros que el usuario adjunta a este mensaje (léelos antes de contestar):".to_string());
            for p in &attached {
                context.push(format!("- {}", p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy()));
            }
            let names: Vec<String> = attached.iter().map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()).collect();
            shown = format!("{text}\n[{}]", names.join(", "));
        }
        if !pasted.is_empty() {
            let names: Vec<&str> = pasted.iter().map(|p| p.0.as_str()).collect();
            shown = format!("{shown}\n[{}]", names.join(", "));
        }
        let prompt = if context.is_empty() { text.clone() } else { format!("[Cid] {}\n\n{text}", context.join("\n")) };
        self.agent.msgs.push(Msg { role: Role::User, text: shown, streaming: false });
        // La CLI sigue viva de un mensaje al siguiente; si han cambiado el
        // modelo, los permisos o el programa, se vuelve a lanzar (y retoma
        // la conversación).
        let key = (self.settings.agent_model.clone(), self.settings.agent_permission.clone(), self.settings.agent_cli.trim().to_string());
        if self.agent.proc.as_ref().is_some_and(|p| p.key != key) {
            self.agent.kill();
        }
        if self.agent.proc.is_none() && !self.start_agent(&key, ctx) {
            return;
        }
        let a = &mut self.agent;
        let content = if pasted.is_empty() {
            json!(prompt)
        } else {
            let mut blocks: Vec<Value> = pasted.iter().map(|(_, mime, bytes)| json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": b64(bytes)}})).collect();
            blocks.push(json!({"type": "text", "text": prompt}));
            Value::Array(blocks)
        };
        if !a.write_line(&json!({"type": "user", "message": {"role": "user", "content": content}})) {
            a.kill();
            a.msgs.push(Msg { role: Role::Error, text: tr("No se pudo hablar con Claude Code").into_owned(), streaming: false });
            return;
        }
        a.running = true;
        a.turn_done = false;
        a.got_delta = false;
    }

    /// La barra lateral de la derecha.
    pub fn agent_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        p.vline(rect.left(), rect.y_range(), egui::Stroke::new(1.0, t.border));
        // La cabecera.
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), (s * 2.6).round()));
        let bw = (s * 2.0).round();
        let claude = self.agent.other().is_none();
        let color = self.agent.color();
        // El nombre del agente: se pulsa para elegir otro. Los tres botones
        // de la derecha (y, con Claude, el del modelo) ocupan su sitio.
        let buttons_x = head.right() - 8.0 - 3.0 * (bw + 4.0);
        let name_room = (buttons_x - head.left() - 36.0 - 22.0 - if claude { 90.0 } else { 0.0 }).max(40.0);
        let name = crate::widgets::elide(&p, &self.agent.name(), ui_bold(s), name_room);
        let nr = Rect::from_min_max(pos2(head.left() + 6.0, head.center().y - s * 0.95), pos2(head.left() + 36.0 + text_w(&p, &name, ui_bold(s)) + 20.0, head.center().y + s * 0.95));
        let pick = ui.interact(nr, Id::unique("agent-pick"), egui::Sense::click());
        if pick.hovered() {
            p.rect_filled(nr, lk.radius, t.raised);
        }
        crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(head.left() + 20.0, head.center().y), vec2(s * 1.2, s * 1.2)), self.agent.icon(), color, color);
        p.text(pos2(head.left() + 36.0, head.center().y), Align2::LEFT_CENTER, &name, ui_bold(s), t.fg);
        crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(nr.right() - 10.0, head.center().y + 1.0), vec2(8.0, 8.0)), crate::widgets::Icon::ChevronDown, t.muted, t.muted);
        if pick.clicked() {
            self.actions.push(Action::PickAgent);
        }
        pick.on_hover_text(tr("Elegir el agente (Claude o los de agentes.json)"));
        if claude {
            let model = if self.settings.agent_model.is_empty() {
                if self.agent.model_seen.is_empty() { tr("modelo por defecto").into_owned() } else { self.agent.model_seen.clone() }
            } else {
                self.agent.models.iter().find(|m| m.0 == self.settings.agent_model).map(|m| m.1.clone()).unwrap_or_else(|| self.settings.agent_model.clone())
            };
            // El nombre del modelo se acorta si no cabe.
            let mx = (head.left() + 100.0).max(nr.right() + 8.0);
            let room = (buttons_x - mx - 18.0 - 6.0).max(30.0);
            let model = crate::widgets::elide(&p, &model, ui_font(s * 0.85), room);
            let mw = text_w(&p, &model, ui_font(s * 0.85)) + 18.0;
            let mr = Rect::from_min_size(pos2(mx, head.center().y - s * 0.8), vec2(mw, s * 1.6));
            if button(ui, mr, Id::unique("agent-model"), &model, lk, true, false).clicked() {
                self.actions.push(Action::PickAgentModel);
            }
        }
        let mut x = head.right() - 8.0 - bw;
        let close = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
        if crate::widgets::icon_button(ui, close, Id::unique("agent-close"), crate::widgets::Icon::Close, lk, false, true).clicked() {
            self.agent.open = false;
        }
        x -= bw + 4.0;
        let hist = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
        let hr = crate::widgets::icon_button(ui, hist, Id::unique("agent-hist"), crate::widgets::Icon::History, lk, self.agent.history_view, true);
        if hr.clicked() {
            self.agent.history_view = !self.agent.history_view;
            if self.agent.history_view {
                self.refresh_history();
            }
        }
        hr.on_hover_text(tr("Conversaciones anteriores"));
        x -= bw + 4.0;
        let new = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
        let nr = crate::widgets::icon_button(ui, new, Id::unique("agent-new"), crate::widgets::Icon::Plus, lk, false, true);
        if nr.clicked() {
            self.new_conversation();
        }
        nr.on_hover_text(tr("Conversación nueva"));
        p.hline(rect.x_range(), head.bottom(), egui::Stroke::new(1.0, t.border));
        let body = Rect::from_min_max(pos2(rect.left() + 1.0, head.bottom() + 1.0), rect.max);

        if self.agent.history_view {
            self.agent.keys = false;
            self.agent_history(ui, body, lk);
            return;
        }
        // La entrada, abajo.
        // La caja crece con lo escrito, pero nunca más de casi media barra: a
        // partir de ahí el texto se desplaza dentro de ella (antes seguía
        // creciendo hacia abajo, por encima de los botones y fuera de la ventana).
        let pad = 8.0;
        let min_h = (s * 6.0).round();
        let max_h = (body.height() * 0.45).max(min_h);
        let input_h = (self.agent.input_h + pad * 2.0).clamp(min_h, max_h).min((body.height() - 34.0 - 80.0).max(s * 3.0)).round();
        let input = Rect::from_min_max(pos2(body.left() + 10.0, body.bottom() - input_h - 34.0), pos2(body.right() - 10.0, body.bottom() - 34.0));
        // Encima, los ficheros adjuntos (soltados en el panel).
        let chips_h = if self.agent.attached.is_empty() && self.agent.pasted.is_empty() { 0.0 } else { (s * 2.1).round() };
        let chips = Rect::from_min_max(pos2(input.left(), input.top() - chips_h), pos2(input.right(), input.top() - 4.0));
        let list = Rect::from_min_max(body.min, pos2(body.right(), chips.top() - 8.0));
        self.agent_messages(ui, list, lk);
        if chips_h > 0.0 {
            self.agent_chips(ui, chips, lk);
        }
        let id = Id::unique("agent-input");
        let has_focus = ui.memory(|m| m.has_focus(id));
        // El fondo de la caja; un clic en cualquier parte lleva el teclado al texto.
        if ui.interact(input, Id::unique("agent-input-box"), egui::Sense::click()).clicked() {
            self.agent.focus_input = true;
        }
        p.rect_filled(input, lk.radius, t.raised);
        p.rect_stroke(input, lk.radius, egui::Stroke::new(1.0, if has_focus { t.accent } else { t.border }), egui::StrokeKind::Inside);
        let inner = input.shrink(pad);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let v = child.visuals_mut();
        v.extreme_bg_color = t.raised;
        v.override_text_color = Some(t.fg);
        v.selection.bg_fill = alpha(t.accent, 0.35);
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, t.border);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.border);
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.accent);
        v.selection.stroke = egui::Stroke::new(1.0, t.accent);
        if has_focus {
            let (img_ev, paste_key) = child.input(|i| {
                (
                    i.events.iter().any(|e| matches!(e, egui::Event::PasteImage(_))),
                    i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) || i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command)),
                )
            });
            if (img_ev || paste_key) && self.paste_image_to_agent(img_ev) {
                child.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::PasteImage(_))));
            }
        }
        let send = has_focus && child.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let hint = match (self.agent.other().map(|d| d.nombre.clone()), self.agent.running) {
            (None, true) => tr("Claude está trabajando…"),
            (None, false) => tr("Pregunta o pide algo a Claude (Enter envía, Shift+Enter: otra línea)"),
            (Some(n), true) => tr(&format!("{n} está buscando…")).into_owned().into(),
            (Some(n), false) => tr(&format!("Pregunta a {n} (Enter envía, Shift+Enter: otra línea)")).into_owned().into(),
        };
        let text = &mut self.agent.input;
        let out = egui::ScrollArea::vertical().id_salt("agent-input-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            let w = ui.available_width();
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(id)
                    .hint_text(hint.as_ref())
                    .font(egui::FontId::new(s, egui::FontFamily::Proportional))
                    .desired_width(w)
                    .desired_rows(2)
                    .frame(egui::Frame::new()),
            );
        });
        // Lo que mide el texto: con eso se da el alto a la caja en el próximo fotograma.
        let text_h = out.content_size.y;
        if (text_h - self.agent.input_h).abs() > 0.5 {
            self.agent.input_h = text_h;
            ui.ctx().request_repaint();
        }
        if self.agent.focus_input {
            self.agent.focus_input = false;
            ui.memory_mut(|m| m.request_focus(id));
        }
        if send {
            let ctx = ui.ctx().clone();
            self.send_to_agent(&ctx);
        }
        // Debajo: el contexto y enviar / parar.
        let row = Rect::from_min_max(pos2(body.left() + 10.0, input.bottom() + 4.0), pos2(body.right() - 10.0, body.bottom() - 4.0));
        let mut ctxv = self.settings.agent_context;
        // A Claude se le dice el fichero; a los demás, lo elegido en él.
        let ctx_label = if !claude {
            if self.doc().and_then(|d| d.selection()).is_some() { tr("Con la selección").into_owned() } else { tr("Sin selección").into_owned() }
        } else {
            match self.doc().and_then(|d| d.path.as_ref()).map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()) {
                Some(n) => format!("{} {n}", tr("Con")),
                None => tr("Sin fichero").into_owned(),
            }
        };
        // El nombre largo se acorta para no quedar debajo de Enviar (y del coste).
        let cost_w = if self.agent.cost > 0.0 { 70.0 } else { 0.0 };
        let side = (s * 1.15).round() + 8.0;
        let ctx_room = (row.width() - 90.0 - cost_w - 12.0 - side).max(40.0);
        let ctx_label = crate::widgets::elide(&p, &ctx_label, ui_font(s), ctx_room);
        if checkbox(ui, row.left_top(), row.height(), Id::unique("agent-ctx"), &ctx_label, &mut ctxv, lk).0 {
            self.settings.agent_context = ctxv;
            self.settings.save();
        }
        let br = Rect::from_min_size(pos2(row.right() - 90.0, row.top()), vec2(90.0, row.height()));
        if self.agent.running {
            if outline_button(ui, br, Id::unique("agent-stop"), "Parar", lk, false).clicked() {
                self.stop_agent();
            }
        } else if outline_button(ui, br, Id::unique("agent-send"), "Enviar", lk, !self.agent.input.trim().is_empty() || !self.agent.attached.is_empty() || !self.agent.pasted.is_empty()).clicked() {
            let ctx = ui.ctx().clone();
            self.send_to_agent(&ctx);
        }
        if self.agent.cost > 0.0 {
            let cost = if claude { format!("${:.3}", self.agent.cost) } else { self.euros(self.agent.cost) };
            let cr = p.text(pos2(br.left() - 8.0, br.center().y), Align2::RIGHT_CENTER, cost, ui_font(s * 0.85), t.muted);
            if !claude {
                ui.interact(cr, Id::unique("agent-cost"), egui::Sense::hover()).on_hover_text(tr("Coste estimado de la conversación"));
            }
        }
    }

    /// Los ficheros adjuntos, en fila encima de la caja; cada uno con su aspa.
    fn agent_chips(&mut self, ui: &mut Ui, row: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(row);
        let font = ui_font(s * 0.9);
        let mut x = row.left();
        let mut remove = None;
        let na = self.agent.attached.len();
        let n = na + self.agent.pasted.len();
        for i in 0..n {
            let (name, full) = if i < na {
                let path = &self.agent.attached[i];
                (path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(), path.to_string_lossy().into_owned())
            } else {
                let n = self.agent.pasted[i - na].0.clone();
                (n.clone(), n)
            };
            let name = crate::widgets::elide(&p, &name, font.clone(), 180.0);
            let w = text_w(&p, &name, font.clone()) + 34.0;
            // Los que no caben se cuentan al final.
            let room = if i + 1 < n { 40.0 } else { 0.0 };
            if i > 0 && x + w > row.right() - room {
                p.text(pos2(x + 4.0, row.center().y), Align2::LEFT_CENTER, format!("+{}", n - i), font.clone(), t.muted);
                break;
            }
            let r = Rect::from_min_size(pos2(x, row.top()), vec2(w, row.height()));
            x += w + 6.0;
            p.rect_filled(r, lk.radius.min(r.height() * 0.5), alpha(CLAUDE, 0.18));
            p.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, name, font.clone(), t.fg);
            let cr = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
            let c = ui.interact(cr, Id::unique(("agent-chip", i)), egui::Sense::click());
            if c.hovered() {
                p.rect_filled(cr, 4.0, alpha(t.fg, 0.2));
            }
            crate::widgets::draw_icon(&p, Rect::from_center_size(cr.center(), vec2(8.0, 8.0)), crate::widgets::Icon::Close, t.fg, t.fg);
            if c.clicked() {
                remove = Some(i);
            }
            c.on_hover_text(full);
        }
        if let Some(i) = remove {
            if i < na {
                self.agent.attached.remove(i);
            } else {
                self.agent.pasted.remove(i - na);
            }
        }
    }

    fn agent_messages(&mut self, ui: &mut Ui, list: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink2(vec2(8.0, 6.0))));
        child.visuals_mut().override_text_color = Some(t.fg);
        // Lo de la conversación se elige con el ratón aquí (de un mensaje a
        // otro, con su menú), no con la selección de etiquetas de egui.
        child.style_mut().interaction.selectable_labels = false;
        let color = self.agent.color();
        if self.agent.msgs.is_empty() {
            self.agent.sel.clear();
            let c = list.center();
            let p = ui.painter_at(list);
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(c.x, c.y - 40.0), vec2(48.0, 48.0)), self.agent.icon(), color, color);
            match self.agent.other() {
                None => {
                    p.text(pos2(c.x, c.y + 10.0), Align2::CENTER_CENTER, tr("¿En qué te ayudo?"), ui_bold(s * 1.1), t.fg);
                    p.text(pos2(c.x, c.y + 34.0), Align2::CENTER_CENTER, tr("Trabaja en la carpeta del proyecto"), ui_font(s * 0.9), t.muted);
                }
                Some(d) => {
                    p.text(pos2(c.x, c.y + 10.0), Align2::CENTER_CENTER, tr("¿Qué quieres consultar?"), ui_bold(s * 1.1), t.fg);
                    let mut y = c.y + 34.0;
                    if !d.descripcion.is_empty() {
                        let desc = crate::widgets::elide(&p, &d.descripcion, ui_font(s * 0.9), list.width() - 30.0);
                        p.text(pos2(c.x, y), Align2::CENTER_CENTER, desc, ui_font(s * 0.9), t.muted);
                        y += s * 1.5;
                    }
                    p.text(pos2(c.x, y), Align2::CENTER_CENTER, tr("Las respuestas las genera una IA"), ui_font(s * 0.9), t.muted);
                }
            }
            return;
        }
        let waiting = match self.agent.started {
            Some(t0) if self.agent.other().is_some() => format!("{} {} s", tr("Consultando…"), t0.elapsed().as_secs()),
            _ => tr("Pensando…").into_owned(),
        };
        let mono = egui::FontId::new(self.settings.font_size * 0.92, egui::FontFamily::Monospace);
        let prop = egui::FontId::new(s, egui::FontFamily::Proportional);
        // Las respuestas se leen como Markdown solo cuando cambian.
        let a = &mut self.agent;
        a.md.retain(|(k, _, _)| *k < a.msgs.len());
        for (i, m) in a.msgs.iter().enumerate() {
            if m.role != Role::Assistant {
                continue;
            }
            let len = m.text.len();
            match a.md.iter_mut().find(|(k, _, _)| *k == i) {
                Some(e) if e.1 == len => {}
                Some(e) => *e = (i, len, crate::preview::markdown_blocks(&m.text)),
                None => a.md.push((i, len, crate::preview::markdown_blocks(&m.text))),
            }
        }
        let base = self.root.clone();
        let running = self.agent.running;
        let mut clicked: Option<String> = None;
        let (msgs, md, pictures) = (&self.agent.msgs, &self.agent.md, &mut self.agent.pictures);
        let mut ask_act: Option<AskAct> = None;
        // Los textos de la conversación, en su orden, y lo elegido de ellos.
        let mut pieces: Vec<crate::viewsel::Piece> = Vec::new();
        let sel = self.agent.sel.range();
        let sel_col = alpha(t.accent, 0.3);
        let mut ask_rect: Option<Rect> = None;
        let mut area = egui::ScrollArea::vertical().id_salt("agent-scroll").stick_to_bottom(true).auto_shrink([false, false]);
        if let Some(y) = self.agent.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let shown = area.show(&mut child, |ui| {
            ui.set_width(list.width() - 16.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, m) in msgs.iter().enumerate() {
                match m.role {
                    Role::User => {
                        // Lo de uno, del color de la carpeta elegida en las notas: se distingue del fondo.
                        egui::Frame::new().fill(alpha(t.accent, 0.14)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            sel_label(ui, &m.text, prop.clone(), t.fg, &mut pieces, sel, sel_col);
                        });
                    }
                    Role::Assistant => {
                        // Con su formato: títulos, listas, tablas, código y enlaces.
                        if let Some((_, _, blocks)) = md.iter().find(|(k, _, _)| *k == i) {
                            if let Some(url) = crate::preview::draw_compact(ui, blocks, lk, s, &base, pictures, &mut pieces, sel) {
                                clicked = Some(url);
                            }
                        }
                        if m.streaming {
                            ui.label(egui::RichText::new("▍").color(color));
                        }
                    }
                    Role::Tool => {
                        sel_label(ui, &format!("›  {}", m.text), egui::FontId::new(s * 0.88, egui::FontFamily::Monospace), t.muted, &mut pieces, sel, sel_col);
                    }
                    Role::Info => sel_label(ui, &m.text, prop.clone(), t.muted, &mut pieces, sel, sel_col),
                    Role::Error => sel_label(ui, &m.text, prop.clone(), t.red, &mut pieces, sel, sel_col),
                }
            }
            // Lo que Claude pide antes de seguir, al final de la conversación.
            if let Some(ask) = &self.agent.ask {
                let btn = |ui: &mut Ui, label: &str, fill: Color32, fg: Color32| ui.add(egui::Button::new(egui::RichText::new(tr(label)).font(prop.clone()).color(fg)).fill(fill).corner_radius(6.0)).clicked();
                let asked = egui::Frame::new().fill(t.raised).stroke(egui::Stroke::new(1.0, CLAUDE)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if ask.questions.is_empty() {
                        ui.label(egui::RichText::new(format!("{} {}", tr("Claude quiere usar"), ask.tool)).font(egui::FontId::new(s, egui::FontFamily::Name("ui-bold".into()))).color(CLAUDE));
                        ui.label(egui::RichText::new(&ask.title).font(egui::FontId::new(s * 0.9, egui::FontFamily::Monospace)).color(t.fg));
                        if !ask.detail.is_empty() {
                            egui::Frame::new().fill(mix(t.surface, t.bg, 0.6)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(egui::RichText::new(&ask.detail).font(mono.clone()).color(t.fg));
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            if btn(ui, "Permitir", CLAUDE, Color32::WHITE) {
                                ask_act = Some(AskAct::Allow);
                            }
                            if ask.suggestions.as_array().is_some_and(|a| !a.is_empty()) && btn(ui, "Permitir siempre", t.surface, t.fg) {
                                ask_act = Some(AskAct::Always);
                            }
                            if btn(ui, "Denegar", t.surface, t.fg) {
                                ask_act = Some(AskAct::Deny);
                            }
                        });
                    } else {
                        ui.label(egui::RichText::new(tr("Claude pregunta")).font(egui::FontId::new(s, egui::FontFamily::Name("ui-bold".into()))).color(CLAUDE));
                        for (i, q) in ask.questions.iter().enumerate() {
                            ui.label(egui::RichText::new(&q.text).font(prop.clone()).color(t.fg));
                            ui.horizontal_wrapped(|ui| {
                                for (label, desc) in &q.options {
                                    let on = q.answer.as_deref() == Some(label.as_str());
                                    let r = ui.add(egui::Button::new(egui::RichText::new(label).font(prop.clone()).color(if on { Color32::WHITE } else { t.fg })).fill(if on { CLAUDE } else { t.surface }).corner_radius(6.0));
                                    let r = if desc.is_empty() { r } else { r.on_hover_text(desc) };
                                    if r.clicked() {
                                        ask_act = Some(AskAct::Answer(i, label.clone()));
                                    }
                                }
                            });
                        }
                        if btn(ui, "No contestar", t.surface, t.fg) {
                            ask_act = Some(AskAct::Deny);
                        }
                    }
                });
                ask_rect = Some(asked.response.rect);
            } else if running && !msgs.last().is_some_and(|m| m.streaming) {
                ui.label(egui::RichText::new(&waiting).italics().color(color));
            }
        });
        // Elegir texto con el ratón: en toda la conversación, salvo en la
        // barra de desplazamiento y en los botones de lo que Claude pregunta.
        let area = Rect::from_min_max(list.min, pos2(list.right() - 14.0, list.bottom()));
        let modal = self.menu.is_some() || self.dialog.is_some();
        let (mouse, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_pressed()));
        let hot = !modal && ui.rect_contains_pointer(area) && !mouse.is_some_and(|m| ask_rect.is_some_and(|r| r.contains(m)));
        let out = self.agent.sel.interact(ui, area, hot, &pieces);
        if out.scroll != 0.0 {
            self.agent.scroll_to = Some((shown.state.clamped_offset().y + out.scroll).max(0.0));
        }
        if out.started {
            // Ctrl+C y Ctrl+A pasan a ser de la conversación.
            self.agent.keys = true;
            self.split.keys = false;
        } else if pressed {
            self.agent.keys = false;
        }
        if let Some(at) = out.menu {
            self.view_menu(crate::viewsel::ViewMenu { at, copy: out.chosen, ..Default::default() }, crate::viewsel::Target::Agent);
        }
        if let Some(url) = clicked {
            // Claude habla con rutas de la carpeta del proyecto, no de la del fichero abierto.
            let url = if url.contains("://") || url.starts_with("mailto:") || url.starts_with('#') || Path::new(&url).is_absolute() {
                url
            } else {
                self.root.join(&url).to_string_lossy().into_owned()
            };
            self.actions.push(Action::OpenLink(url));
        }
        if let Some(act) = ask_act {
            self.agent.answer(act);
        }
        if self.agent.running {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }

    fn agent_history(&mut self, ui: &mut Ui, body: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let p = ui.painter_at(body);
        p.text(pos2(body.left() + 14.0, body.top() + 18.0), Align2::LEFT_CENTER, tr("Conversaciones en esta carpeta"), ui_bold(s * 0.95), t.fg);
        if self.agent.history.is_empty() {
            let msg = if self.agent.history_rx.is_some() { tr("Buscando…") } else { tr("Todavía no hay ninguna") };
            p.text(pos2(body.left() + 14.0, body.top() + 50.0), Align2::LEFT_CENTER, msg, ui_font(s), t.muted);
            return;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(body.left() + 6.0, body.top() + 36.0), pos2(body.right() - 6.0, body.bottom()))));
        let mut open = None;
        let now = SystemTime::now();
        egui::ScrollArea::vertical().id_salt("agent-hist").auto_shrink([false, false]).show(&mut child, |ui| {
            for c in &self.agent.history {
                let h = (s * 3.2).round();
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::click());
                let on = self.agent.session.as_deref() == Some(c.id.as_str());
                if resp.hovered() || on {
                    ui.painter().rect_filled(r, 6.0, if on { alpha(t.accent, 0.15) } else { t.raised });
                }
                let title = crate::widgets::elide(ui.painter(), &c.title, ui_font(s), r.width() - 20.0);
                ui.painter().text(pos2(r.left() + 10.0, r.top() + h * 0.33), Align2::LEFT_CENTER, title, ui_font(s), t.fg);
                let ago = now.duration_since(c.when).map(|d| d.as_secs()).unwrap_or(0);
                let when = if ago < 3600 {
                    tr(&format!("hace {} min", (ago / 60).max(1))).into_owned()
                } else if ago < 86400 {
                    tr(&format!("hace {} h", ago / 3600)).into_owned()
                } else {
                    tr(&format!("hace {} d", ago / 86400)).into_owned()
                };
                ui.painter().text(pos2(r.left() + 10.0, r.top() + h * 0.72), Align2::LEFT_CENTER, when, ui_font(s * 0.85), t.muted);
                if resp.clicked() {
                    open = Some(c.id.clone());
                }
            }
        });
        if let Some(id) = open {
            self.open_conversation(id);
        }
    }

    /// La ventanita del uso (clic derecho en el botón de Claude).
    pub fn agent_usage_ui(&mut self, ctx: &egui::Context) {
        let Some(at) = self.agent.usage_at else { return };
        let t = self.theme.clone();
        let s = self.settings.ui_font_size;
        let mut close = false;
        let mut change = false;
        // Los límites, con su texto.
        let mut rows: Vec<(String, Option<f64>, String)> = Vec::new();
        let mut limits: Vec<(String, Limit)> = self.agent.limits.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        limits.sort_by(|a, b| a.0.cmp(&b.0));
        for (kind, name) in [("five_hour", "Sesión (5 h)"), ("seven_day", "Semana"), ("seven_day_opus", "Semana (Opus)"), ("seven_day_sonnet", "Semana (Sonnet)")] {
            let l = limits.iter().find(|(k, _)| k == kind).map(|(_, l)| l.clone());
            let text = match &l {
                None => tr("sin datos aún (llegan con la primera respuesta)").into_owned(),
                Some(l) => {
                    let when = if l.resets_at > 0 { format!(" · {} {}", tr("se renueva"), self.agent.when(l.resets_at)) } else { String::new() };
                    let state = match (l.status.as_str(), l.utilization) {
                        (_, Some(u)) => format!("{:.0} % {}", u * 100.0, tr("usado")),
                        ("allowed", None) => tr("disponible").into_owned(),
                        ("allowed_warning", None) => tr("cerca del límite").into_owned(),
                        ("rejected", None) => tr("agotado").into_owned(),
                        (other, None) => other.to_string(),
                    };
                    format!("{state}{when}")
                }
            };
            if l.is_some() || kind == "five_hour" || kind == "seven_day" {
                rows.push((tr(name).into_owned(), l.and_then(|l| l.utilization.or(if l.status == "rejected" { Some(1.0) } else { None })), text));
            }
        }
        let model = if self.settings.agent_model.is_empty() { tr("el de Claude Code por defecto").into_owned() } else { self.agent.models.iter().find(|m| m.0 == self.settings.agent_model).map(|m| m.1.clone()).unwrap_or_else(|| self.settings.agent_model.clone()) };
        let usage = self.agent.usage.clone();
        let loading = self.agent.usage_rx.is_some();
        let resp = egui::Area::new(Id::unique("cid-usage")).order(egui::Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(10.0).inner_margin(14.0).show(ui, |ui| {
                ui.set_width(380.0);
                ui.visuals_mut().override_text_color = Some(t.fg);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr("Uso de Claude")).strong().size(s * 1.1).color(t.fg));
                });
                ui.add_space(6.0);
                for (name, util, text) in &rows {
                    ui.label(egui::RichText::new(name).strong().color(t.fg));
                    if let Some(u) = util {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 4.0, t.raised);
                        let c = if *u > 0.9 { t.red } else if *u > 0.7 { t.warn } else { CLAUDE };
                        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * (*u as f32).clamp(0.0, 1.0), r.height())), 4.0, c);
                    }
                    ui.label(egui::RichText::new(text).color(t.muted));
                    ui.add_space(4.0);
                }
                ui.separator();
                ui.label(egui::RichText::new(tr("Tokens por modelo en este equipo")).strong().color(t.fg));
                match &usage {
                    None => {
                        ui.label(egui::RichText::new(if loading { tr("Contando…") } else { tr("Sin datos") }).color(t.muted));
                    }
                    Some(u) => {
                        egui::Grid::new("usage-grid").num_columns(3).spacing([14.0, 4.0]).show(ui, |ui| {
                            ui.label(egui::RichText::new(tr("Modelo")).color(t.muted));
                            ui.label(egui::RichText::new(tr("5 h")).color(t.muted));
                            ui.label(egui::RichText::new(tr("7 días")).color(t.muted));
                            ui.end_row();
                            let mut models: Vec<(&String, &ModelUse)> = u.week.iter().collect();
                            models.sort_by(|a, b| (b.1.input + b.1.output).cmp(&(a.1.input + a.1.output)));
                            for (m, w) in models {
                                let f = u.five_hours.get(m).cloned().unwrap_or_default();
                                let short = m.trim_start_matches("claude-").to_string();
                                ui.label(egui::RichText::new(short).color(t.fg));
                                ui.label(egui::RichText::new(format!("{} / {}", tokens(f.input + f.cache), tokens(f.output))).color(t.fg));
                                ui.label(egui::RichText::new(format!("{} / {}", tokens(w.input + w.cache), tokens(w.output))).color(t.fg));
                                ui.end_row();
                            }
                        });
                        ui.label(egui::RichText::new(tr("entrada (con caché) / salida")).size(s * 0.85).color(t.muted));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{}: {model}", tr("Modelo activo"))).color(t.fg));
                });
                ui.horizontal(|ui| {
                    if ui.button(egui::RichText::new(tr("Cambiar el modelo…")).color(t.fg)).clicked() {
                        change = true;
                    }
                    if ui.button(egui::RichText::new(tr("Cerrar")).color(t.fg)).clicked() {
                        close = true;
                    }
                });
            });
        });
        if change {
            self.agent.usage_at = None;
            self.pick_agent_model();
            return;
        }
        let (pressed, esc, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(egui::Key::Escape), i.pointer.interact_pos()));
        if close || esc || (pressed && pos.is_some_and(|p| !resp.response.rect.contains(p) && p.distance(at) > 30.0)) {
            self.agent.usage_at = None;
        }
    }

    /// Ajustes → Modelos de IA.
    #[allow(clippy::too_many_arguments)]
    pub fn ai_settings(&mut self, ui: &mut Ui, y: &mut f32, x_label: f32, x_ctl: f32, bh: f32, row_h: f32, lk: &Look, id: Id, changed: &mut bool) {
        let t = &lk.t;
        let s = lk.size;
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
        };
        label(ui, *y, "Modelo");
        if self.agent.models.is_empty() {
            self.agent.models = load_models();
        }
        let name = if self.settings.agent_model.is_empty() { tr("El de Claude Code por defecto").into_owned() } else { self.agent.models.iter().find(|m| m.0 == self.settings.agent_model).map(|m| m.1.clone()).unwrap_or_else(|| self.settings.agent_model.clone()) };
        let w = text_w(ui.painter(), &name, ui_bold(s)) + 40.0;
        if button(ui, Rect::from_min_size(pos2(x_ctl, *y), vec2(w, bh)), id.with("ai-model"), &name, lk, true, false).clicked() {
            self.actions.push(Action::PickAgentModel);
        }
        *y += row_h;
        label(ui, *y, "Permisos de Claude");
        let mut x = x_ctl;
        // Como en la extensión de VS Code: lo que no esté permitido se pregunta en la conversación.
        for (mode, text) in [("plan", "Solo mirar (plan)"), ("default", "Preguntar siempre"), ("acceptEdits", "Puede editar"), ("bypassPermissions", "Todo, sin preguntar")] {
            let w = text_w(ui.painter(), &tr(text), ui_bold(s)) + 30.0;
            let on = self.settings.agent_permission == mode;
            if button(ui, Rect::from_min_size(pos2(x, *y), vec2(w, bh)), id.with(("perm", mode)), text, lk, true, on).clicked() && !on {
                self.settings.agent_permission = mode.to_string();
                *changed = true;
            }
            x += w + 10.0;
        }
        *y += row_h;
        label(ui, *y, "Contexto");
        let mut v = self.settings.agent_context;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-ctx"), "Decirle qué fichero y líneas tienes abiertos", &mut v, lk).0 {
            self.settings.agent_context = v;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Programa");
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-cli"), &mut self.settings.agent_cli, "claude", lk, false).changed() {
            *changed = true;
        }
        *y += row_h;
        ui.painter().text(
            pos2(x_label, *y + bh * 0.5),
            Align2::LEFT_CENTER,
            tr("Usa la CLI de Claude Code con tu cuenta; las conversaciones son las suyas."),
            ui_font(s * 0.9),
            t.muted,
        );
        *y += row_h;
        // Los de agentes.json: el fichero, fuera del repositorio, con sus códigos.
        label(ui, *y, "Otros agentes");
        if !self.agent.defs_read {
            self.agent.read_defs();
        }
        let text = tr("Editar agentes.json");
        let w = text_w(ui.painter(), &text, ui_bold(s)) + 30.0;
        if button(ui, Rect::from_min_size(pos2(x_ctl, *y), vec2(w, bh)), id.with("ai-agents"), &text, lk, true, false).clicked() {
            self.actions.push(Action::CloseDialog);
            self.actions.push(Action::OpenAgentsFile);
        }
        let names: Vec<&str> = self.agent.defs.iter().map(|d| d.nombre.as_str()).collect();
        let (info, col) = match &self.agent.defs_err {
            Some(e) => (e.clone(), t.red),
            None if names.is_empty() => (tr("Ninguno todavía").into_owned(), t.muted),
            None => (names.join(", "), t.muted),
        };
        let room = (ui.max_rect().right() - x_ctl - w - 30.0).max(60.0);
        let info = crate::widgets::elide(ui.painter(), &info, ui_font(s * 0.9), room);
        ui.painter().text(pos2(x_ctl + w + 12.0, *y + bh * 0.5), Align2::LEFT_CENTER, info, ui_font(s * 0.9), col);
        *y += row_h;
        let where_ = crate::agents::path().map(|p| p.display().to_string()).unwrap_or_default();
        ui.painter().text(
            pos2(x_label, *y + bh * 0.5),
            Align2::LEFT_CENTER,
            format!("{} {where_}", tr("Se leen de")),
            ui_font(s * 0.9),
            t.muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo elegido en la conversación va de un mensaje a otro: la pregunta
    /// (una etiqueta) y la respuesta (Markdown ya leído).
    #[test]
    fn select_across_messages() {
        use crate::viewsel::{Piece, TextSel};
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 600.0));
        let blocks = crate::preview::markdown_blocks("Una **respuesta**.

- uno
- dos
");
        let mut pictures = HashMap::new();
        let mut sel = TextSel::default();
        let mut t = 0.0;
        // Un fotograma sin ventana: devuelve lo copiado y lo que hay elegido.
        let mut run = |sel: &mut TextSel, events: Vec<Event>| {
            t += 0.2;
            let mut chosen = None;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(t), events, ..Default::default() }, |ui| {
                let mut pieces: Vec<Piece> = Vec::new();
                let range = sel.range();
                sel_label(ui, "¿Una pregunta?", egui::FontId::proportional(14.0), lk.t.fg, &mut pieces, range, lk.t.accent);
                crate::preview::draw_compact(ui, &blocks, &lk, 14.0, Path::new("."), &mut pictures, &mut pieces, range);
                assert_eq!(pieces.len(), 4);
                chosen = sel.interact(ui, rect, true, &pieces).chosen;
            });
            out.textures_delta.clear();
            let copied = out.platform_output.commands.into_iter().find_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s),
                _ => None,
            });
            (copied, chosen)
        };
        let all = "¿Una pregunta?

Una respuesta.

• uno
• dos";
        // «Seleccionar todo» y copiar, como los piden el menú y el teclado.
        sel.want_all = true;
        run(&mut sel, vec![]);
        sel.want_copy = true;
        assert_eq!(run(&mut sel, vec![]).0.as_deref(), Some(all));
        // Arrastrar de arriba abajo: lo mismo. Un clic lo suelta.
        let (top, bottom) = (pos2(2.0, 1.0), pos2(390.0, 590.0));
        let button = |pos: egui::Pos2, pressed: bool| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        run(&mut sel, vec![Event::PointerMoved(top)]);
        run(&mut sel, vec![button(top, true)]);
        run(&mut sel, vec![button(top, false)]);
        assert!(!sel.has());
        run(&mut sel, vec![button(top, true)]);
        run(&mut sel, vec![Event::PointerMoved(bottom)]);
        assert_eq!(run(&mut sel, vec![button(bottom, false)]).1.as_deref(), Some(all));
    }

    #[test]
    fn stream_events() {
        let mut a = AgentState::default();
        a.handle(&serde_json::json!({"type":"system","subtype":"init","session_id":"abc","model":"claude-x"}));
        assert_eq!(a.session.as_deref(), Some("abc"));
        for t in ["Hola", ", mundo"] {
            a.handle(&serde_json::json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":t}}}));
        }
        a.handle(&serde_json::json!({"type":"assistant","message":{"content":[{"type":"text","text":"Hola, mundo"},{"type":"tool_use","name":"Edit","input":{"file_path":"src/a.rs"}}]}}));
        assert_eq!(a.msgs.len(), 2);
        assert_eq!(a.msgs[0].text, "Hola, mundo");
        assert_eq!(a.msgs[1].text, "Edit  src/a.rs");
        a.handle(&serde_json::json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":100,"rateLimitType":"five_hour","utilization":0.25}}));
        assert_eq!(a.limits["five_hour"].utilization, Some(0.25));
        a.handle(&serde_json::json!({"type":"result","total_cost_usd":0.01,"session_id":"abc","is_error":false}));
        assert!((a.cost - 0.01).abs() < 1e-9);
        assert_eq!(parse_iso("1970-01-02T00:00:01.000Z"), Some(86401));
        assert_eq!(strip_context("[Cid] Fichero x.\n\nhola"), "hola");
    }

    #[test]
    fn permisos_y_preguntas() {
        let mut a = AgentState::default();
        a.handle(&json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Write","display_name":"Write",
            "input":{"file_path":"a.txt","content":"hola"},"permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}}));
        let ask = a.ask.clone().unwrap();
        assert_eq!((ask.title.as_str(), ask.detail.as_str()), ("Write  a.txt", "hola"));
        a.answer(AskAct::Deny);
        assert!(a.ask.is_none() && a.msgs.last().is_some_and(|m| m.role == Role::Info));
        // Un cambio: lo viejo y lo nuevo.
        assert_eq!(ask_detail("Edit", &json!({"old_string":"a\nb","new_string":"c"})), "- a\n- b\n+ c");
        // Las preguntas se mandan cuando están todas contestadas.
        a.handle(&json!({"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion",
            "input":{"questions":[{"question":"¿Uno?","options":[{"label":"A","description":"a"}]},{"question":"¿Dos?","options":[{"label":"B"}]}]}}}));
        a.answer(AskAct::Answer(0, "A".into()));
        assert_eq!(a.ask.as_ref().unwrap().questions[0].answer.as_deref(), Some("A"));
        a.answer(AskAct::Answer(1, "B".into()));
        assert!(a.ask.is_none());
        // Si la CLI lo retira, deja de pedirse.
        a.handle(&json!({"type":"control_request","request_id":"r3","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}));
        a.handle(&json!({"type":"control_cancel_request","request_id":"r3"}));
        assert!(a.ask.is_none());
        // Las ventanas de uso.
        a.handle(&json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","unifiedWindows":{"seven_day":{"utilization":0.03,"resetsAt":7,"status":"allowed"}}}}));
        assert_eq!(a.limits["seven_day"].utilization, Some(0.03));
        a.handle(&json!({"type":"result","session_id":"s","is_error":false}));
        assert!(a.turn_done);
        assert_eq!(extension_version("anthropic.claude-code-2.1.339-win32-x64"), vec![2, 1, 339]);
        assert!(extension_version("anthropic.claude-code-2.1.339-win32-x64") > extension_version("anthropic.claude-code-2.1.99"));
    }
}
