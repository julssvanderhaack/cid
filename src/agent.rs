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
use crate::diag::{self, Area, Level, Val};
use crate::i18n::tr;
use crate::job::{self, Job};
use crate::theme::{alpha, mix};
use crate::widgets::{button, checkbox, text_w, ui_bold, ui_font, Look};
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
/// El azul de GitHub Copilot.
pub const COPILOT: Color32 = Color32::from_rgb(0x58, 0xa6, 0xff);
/// El id de GitHub Copilot en `agent_active` (en `agentes.json` no vale).
pub const COPILOT_ID: &str = "copilot";
/// OpenCode (su color, el melocotón de su tema) y su id.
pub const OPENCODE: Color32 = Color32::from_rgb(0xfa, 0xb2, 0x83);
pub const OPENCODE_ID: &str = "opencode";
/// Codex (el verde de OpenAI) y su id.
pub const CODEX: Color32 = Color32::from_rgb(0x10, 0xa3, 0x7f);
pub const CODEX_ID: &str = "codex";
/// Gemini, con sus dos CLI: Antigravity (`agy`, la de las cuentas personales
/// de Google) y Gemini CLI (la de las empresas y las claves de API).
pub const ANTIGRAVITY: Color32 = Color32::from_rgb(0x2b, 0xb5, 0xc9);
pub const ANTIGRAVITY_ID: &str = "antigravity";
pub const GEMINI: Color32 = Color32::from_rgb(0x9b, 0x8a, 0xf5);
pub const GEMINI_ID: &str = "gemini";
/// Los agentes de programar con su CLI además de Claude: (id, nombre, lo
/// que se ve al elegirlo). Sus ids no valen en `agentes.json`.
pub const CLIS: &[(&str, &str, &str)] = &[
    (COPILOT_ID, "GitHub Copilot", "GitHub Copilot CLI, en la carpeta del proyecto"),
    (OPENCODE_ID, "OpenCode", "OpenCode, en la carpeta del proyecto"),
    (CODEX_ID, "Codex", "Codex CLI de OpenAI, en la carpeta del proyecto"),
    (ANTIGRAVITY_ID, "Antigravity", "Gemini, con tu cuenta de Google"),
    (GEMINI_ID, "Gemini CLI", "Gemini, de empresa o con clave de API"),
];

mod acp;
mod form;
pub(crate) mod claude;
mod clis;
mod codex;

pub use claude::find_cli;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    User,
    Assistant,
    Tool,
    Info,
    Error,
    /// Lo que razona antes de contestar (se enseña plegado).
    Thinking,
}

/// Una tarea de la lista de Claude (TodoWrite).
#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub text: String,
    /// «pending», «in_progress» o «completed».
    pub status: String,
    /// Lo que está haciendo, mientras la hace («Compilando…»).
    pub active: String,
}

/// La lista de tareas de una llamada a TodoWrite.
pub(crate) fn parse_todos(input: &Value) -> Vec<Todo> {
    input["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| Todo {
            text: t["content"].as_str().unwrap_or("").to_string(),
            status: t["status"].as_str().unwrap_or("pending").to_string(),
            active: t["activeForm"].as_str().unwrap_or("").to_string(),
        })
        .filter(|t| !t.text.is_empty())
        .collect()
}

/// Lo que se le dice a la CLI para lanzarla: modelo, permisos, programa y esfuerzo.
pub(crate) type Key = (String, String, String, String);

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

/// Lo que se le pide a Claude sobre lo elegido en el editor (menú del
/// botón derecho, Alt+K y la paleta).
#[derive(Clone, Debug, PartialEq)]
pub enum AiAsk {
    /// Añadirlo a la conversación y escribir la pregunta.
    Add,
    Explain,
    Fix,
    Improve,
    Tests,
    /// Arreglar un error del analizador: (mensaje, línea desde 0).
    FixError(String, usize),
}

/// Un fichero que Claude ha cambiado en la conversación y cómo estaba antes.
#[derive(Clone, Debug)]
pub struct Change {
    /// El mensaje del usuario (su sitio en `msgs`) tras el que se cambió.
    pub turn: usize,
    pub path: PathBuf,
    /// `None`: el fichero no existía (Claude lo creó).
    pub before: Option<String>,
}

/// Cómo estaba un fichero antes de una herramienta, por lo que cuenta la CLI
/// en el resultado (`tool_use_result`): `Some(None)` si no existía.
fn before_from_result(r: &Value) -> Option<Option<String>> {
    if r["type"] == "create" {
        return Some(None);
    }
    r["originalFile"].as_str().map(|s| Some(s.to_string()))
}

/// Lo que se hace con un mensaje de la cola.
#[derive(Clone, Copy)]
enum QueueAct {
    Edit,
    Remove,
    Now,
}

/// Un mensaje de la cola tal como se escribió.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub text: String,
    pub attached: Vec<PathBuf>,
    pub snippets: Vec<Snip>,
    pub pasted: Vec<(String, String, Vec<u8>)>,
}

/// Un trozo de código elegido en el editor que va con el próximo mensaje.
#[derive(Clone, Debug)]
pub struct Snip {
    /// «main.c:12-18»
    pub label: String,
    pub rel: String,
    pub lines: (usize, usize),
    pub lang: String,
    pub text: String,
}

impl Snip {
    /// Cómo se le cuenta a Claude.
    fn context(&self) -> String {
        let fence = if self.text.contains("```") { "````" } else { "```" };
        // Sin líneas: la salida de una tarea, de una prueba o de la terminal.
        if self.lines == (0, 0) {
            return format!("{} (lo que ha salido):\n{fence}\n{}\n{fence}", self.rel, self.text.trim_end_matches('\n'));
        }
        format!("Código que el usuario ha elegido en {}, líneas {}-{}:\n{fence}{}\n{}\n{fence}", self.rel, self.lines.0, self.lines.1, self.lang, self.text.trim_end_matches('\n'))
    }
}

/// Una pregunta de Claude (la herramienta AskUserQuestion) con sus opciones.
#[derive(Clone, Debug)]
pub struct Question {
    pub text: String,
    pub options: Vec<(String, String)>,
    pub answer: Option<String>,
    draft: String,
}

/// Lo que Claude pide antes de seguir: permiso para usar una herramienta o
/// la respuesta a unas preguntas.
#[derive(Clone, Debug)]
pub struct Ask {
    pub(crate) id: String,
    pub tool: String,
    /// «Write  src/main.rs», «Bash  cargo build»…
    pub title: String,
    /// La orden entera, lo que se escribe o lo que cambia.
    pub detail: String,
    pub(crate) input: Value,
    /// Ya se ha intentado abrir su revisión (ver `review.rs`).
    pub(crate) reviewed: bool,
    /// Lo que propone la CLI para no volver a preguntar («Permitir siempre»).
    suggestions: Value,
    pub questions: Vec<Question>,
    form: Option<form::Form>,
    /// La orden que quiere ejecutar, entera, si lo es.
    pub(crate) cmd: Option<String>,
    /// Se puede permitir sola si solo mira (se ejecuta en la carpeta del
    /// proyecto y no pide nada más, como salir a la red).
    pub(crate) plain: bool,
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
    pub(crate) key: Key,
    /// Cómo se le habla.
    proto: Proto,
    /// Se le ha pedido que proponga el mensaje siguiente.
    next: bool,
}

/// El idioma de cada CLI.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Proto {
    /// El stream-json de Claude Code.
    Claude,
    /// El Agent Client Protocol (Copilot y OpenCode, ver `acp.rs`).
    Acp,
    /// El app-server de Codex (ver `codex.rs`).
    Codex,
}

#[derive(Default)]
pub struct AgentState {
    pub open: bool,
    /// Cid como servidor MCP de PDF para el agente (su ruta), si está activado.
    pub pdf_mcp: Option<String>,
    /// Y como servidor de lo que sabe el editor: su ruta y el fichero con el
    /// puerto y la clave.
    pub(crate) editor_mcp: Option<(String, String)>,
    /// Mensajes escritos mientras Claude trabaja: (uuid, lo que se enseña).
    /// La CLI los mete en el turno en cuanto puede y los devuelve
    /// (`isReplay`); entonces pasan a la conversación.
    pub queued: Vec<(String, String)>,
    /// El chat paralelo (`/btw`), ver `sidechat.rs`.
    pub side: crate::sidechat::SideChat,
    pub history_view: bool,
    /// El mapa de los agentes y si se ve en lugar de la conversación.
    pub map: crate::agentmap::AgentMap,
    pub map_view: bool,
    /// Una conversación que se está leyendo del disco (las largas ocupan
    /// decenas de MB: leída aquí mismo, la ventana se quedaba congelada).
    loading: Option<Job<(Vec<Msg>, Vec<Change>, Vec<Todo>), String>>,
    /// Las peticiones de permiso que esperan a que se conteste la de ahora.
    ask_queue: std::collections::VecDeque<Ask>,
    pub msgs: Vec<Msg>,
    pub session: Option<String>,
    pub input: String,
    pub running: bool,
    rx: Option<Receiver<Ev>>,
    proc: Option<Proc>,
    pub ask: Option<Ask>,
    /// En este turno ya ha usado algo que puede cambiar ficheros, y las órdenes
    /// que ha lanzado y están por mirar.
    pub acted: bool,
    pub ran: Vec<String>,
    turn_done: bool,
    got_delta: bool,
    pub history: Vec<Conv>,
    history_rx: Option<Job<Vec<Conv>>>,
    pub limits: HashMap<String, Limit>,
    pub usage: Option<crate::usage::Panel>,
    pub models: Vec<(String, String, String)>,
    pub cost: f64,
    pub model_seen: String,
    pub(crate) focus_input: bool,
    tz: Option<i64>,
    /// Ficheros soltados en el panel: van con el próximo mensaje.
    pub attached: Vec<PathBuf>,
    /// Trozos de código elegidos en el editor: van con el próximo mensaje.
    pub snippets: Vec<Snip>,
    /// Imágenes pegadas del portapapeles: (nombre, tipo, bytes); van con el próximo mensaje.
    pub pasted: Vec<(String, String, Vec<u8>)>,
    pasted_n: usize,
    /// Lo que mide de alto el texto que se está escribiendo (la caja crece
    /// con él hasta un tope y, a partir de ahí, se desplaza por dentro).
    input_h: f32,
    /// Las respuestas ya leídas como Markdown: (mensaje, largo del texto, bloques).
    md: Vec<(usize, usize, Vec<crate::preview::Block>)>,
    pub(crate) pictures: HashMap<String, Option<crate::media::Picture>>,
    /// Lo elegido con el ratón en la conversación.
    pub sel: crate::viewsel::TextSel,
    /// Se ha pulsado en la conversación: Ctrl+C y Ctrl+A son suyos hasta
    /// que se pulse en otro sitio o se teclee otra cosa.
    pub keys: bool,
    /// A dónde llevar la conversación (se arrastra eligiendo fuera de la vista).
    scroll_to: Option<f32>,
    /// La conversación está en el final, y ahí sigue aunque llegue más.
    at_end: crate::momentum::AtEnd,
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
    /// Lo que Claude ha cambiado en esta conversación (para deshacerlo).
    pub changes: Vec<Change>,
    /// Las líneas que suman esos cambios y su pestaña (ver `agentdiff.rs`).
    pub live: crate::agentdiff::Live,
    /// Las herramientas pedidas (id → nombre y entrada) y cómo estaba el
    /// fichero cuando se pidió permiso, hasta que llega su resultado.
    tools: HashMap<String, (String, Value)>,
    snaps: HashMap<String, Option<String>>,
    /// «Deshacer desde aquí» pulsado en ese mensaje: falta confirmarlo.
    pub undo_ask: Option<usize>,
    /// La pestaña con el último plan de Claude.
    pub plan_doc: Option<u64>,
    /// El plan que ha propuesto (con el id de la herramienta), y el aprobado,
    /// hasta que se guarda (ver `plan.rs`).
    plan_use: Option<(String, String)>,
    approved: Option<String>,
    /// Lo que hay que contarle a Claude con el próximo mensaje.
    pub note_next: Option<String>,
    /// El mensaje que se está mandando no lo ha escrito el usuario (ver `turn.rs`).
    pub(crate) auto: bool,
    /// El cambio que se está revisando en su pestaña (ver `review.rs`).
    pub review: Option<crate::review::Review>,
    /// Una herramienta ha acabado: lo que haya escrito se lee ya.
    pub(crate) touched: bool,
    /// Las órdenes «/» de la CLI y sus habilidades (del evento init).
    pub(crate) slash: Vec<String>,
    /// La lista de tareas de Claude y si se ve entera.
    pub(crate) todos: Vec<Todo>,
    pub(crate) todos_open: bool,
    /// El contexto usado (tokens, máximo y %), según la CLI.
    pub(crate) ctx_used: u64,
    pub(crate) ctx_max: u64,
    pub(crate) ctx_pct: f64,
    ctx_n: u64,
    /// Desde cuándo trabaja en este turno y qué está haciendo.
    pub(crate) turn_t0: Option<Instant>,
    pub(crate) activity: String,
    /// El modo en que dice la CLI que está (cambia sola al aprobar un plan).
    pub(crate) mode_live: Option<String>,
    /// Los razonamientos desplegados (por mensaje).
    pub(crate) think_open: std::collections::HashSet<usize>,
    /// Lo escrito antes (↑/↓), por dónde se va y lo que había en la caja.
    pub(crate) sent: Vec<String>,
    pub(crate) sent_loaded: bool,
    pub(crate) hist_i: Option<usize>,
    pub(crate) hist_draft: String,
    /// El menú de «/» y «@»: la fila elegida, y el texto con que se cerró (Esc).
    pub(crate) comp_sel: usize,
    pub(crate) comp_closed: Option<String>,
    /// Llevar el cursor de la caja al final (al devolverle un mensaje).
    pub(crate) caret_end: bool,
    /// Lo último buscado para el menú («/cl», «@mai») y lo que salió.
    pub(crate) comp_cache: Option<(String, Vec<(String, String, String)>)>,
    /// Los ficheros del proyecto, para «@».
    pub(crate) files: Option<Vec<String>>,
    /// «!orden» en marcha: lo que devuelve (orden, salida).
    pub(crate) shell_rx: Option<Job<String, String>>,
    /// La última instrucción, fija arriba, se ve entera (se ha pulsado «Mostrar más»).
    pub(crate) pin_open: bool,
    /// Lo último copiado con los botones de la conversación (qué mensaje y
    /// cuándo): su botón enseña una marca un momento.
    pub(crate) copied: Option<(usize, Instant)>,
    /// Lo que se manda a Claude mientras trabaja: se guarda aquí (por su
    /// uuid) y se le da al acabar el turno, o antes con «Mandárselo ya».
    /// Mientras está aquí se puede editar o quitar de la cola.
    pub(crate) held: Vec<(String, Value)>,
    /// Cómo se escribió cada mensaje de la cola (texto y adjuntos), para
    /// devolverlo a la caja al editarlo.
    pub(crate) drafts: HashMap<String, Draft>,
    /// Cómo se escribieron los mensajes ya mandados (por su sitio en la
    /// conversación), para editarlos con sus adjuntos.
    pub(crate) sent_drafts: HashMap<usize, Draft>,
    /// El mensaje que se está editando: al mandarlo, la conversación sigue
    /// desde antes de él (y, si se quiere, se deshacen los cambios desde ahí).
    pub(crate) editing: Option<usize>,
    pub(crate) edit_undo: bool,
    /// Al volver a lanzar Claude, seguir desde este mensaje (en una
    /// conversación nueva, sacada de la de antes).
    pub(crate) resume_at: Option<String>,
    /// Lo escrito en el buscador del historial.
    pub(crate) hist_filter: String,
    /// La conversación con la CLI de Copilot u OpenCode (ver `acp.rs`).
    pub(crate) acp: acp::Acp,
    /// La conversación con Codex (ver `codex.rs`).
    pub(crate) codex: codex::Codex,
    /// El programa de Claude: si está y con la sesión iniciada (ver `claude.rs`).
    pub(crate) cli: claude::Cli,
    /// Los programas de todos los agentes, para Ajustes (ver `clis.rs`).
    clis: clis::Clis,
    /// Lo que Claude propone como mensaje siguiente al acabar el turno: se ve
    /// en gris en la caja vacía, y Tab lo pone.
    pub(crate) next_prompt: Option<String>,
    /// La carpeta del proyecto, si las órdenes que solo miran se permiten solas.
    pub(crate) auto_read: Option<PathBuf>,
    /// La petición de la que ya se ha avisado en el escritorio.
    asked: String,
    /// Los mensajes de la CLI ya leídos aquí, y si el hilo que los recibe ha
    /// avisado por su cuenta (con la ventana tapada no se dibuja nada, y sin
    /// dibujar esto no corre).
    seen: Arc<std::sync::atomic::AtomicU64>,
    told: Arc<std::sync::atomic::AtomicBool>,
}

/// Un texto de la conversación, como una etiqueta, que se puede elegir con
/// el ratón: se apunta en `pieces` y se pinta lo elegido de él.
pub(crate) fn sel_label(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32, pieces: &mut Vec<crate::viewsel::Piece>, sel: Option<(crate::viewsel::TPos, crate::viewsel::TPos)>, sel_col: Color32) -> Rect {
    let (job, links) = crate::preview::web_job(text, font, color, ui.visuals().hyperlink_color, ui.available_width());
    let galley = ui.painter().layout_job(job);
    let (rect, resp) = ui.allocate_exact_size(galley.size(), if links.is_empty() { egui::Sense::hover() } else { egui::Sense::click() });
    if ui.is_rect_visible(rect) {
        crate::viewsel::paint_piece(ui.painter(), sel, pieces.len(), rect.min, &galley, sel_col);
        ui.painter().galley(rect.min, galley.clone(), color);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    if let Some(m) = resp.hover_pos().filter(|_| !links.is_empty()) {
        let at = galley.cursor_from_pos(m - rect.min).index.0;
        if let Some((_, _, url)) = links.iter().find(|(a, b, _)| at >= *a && at < *b) {
            crate::links::over(ui, resp, url);
        }
    }
    let sep = if pieces.is_empty() { "" } else { "\n\n" };
    pieces.push(crate::viewsel::Piece { at: rect.min, galley, sep, lead: String::new() });
    rect
}

/// Lo que hace una herramienta, por su nombre (el de Claude) o su etiqueta
/// (la de los demás agentes, ya traducida): su icono, el verbo que se
/// enseña y si lo que va detrás es una ruta (que se abre pulsándola).
pub(crate) fn tool_kind(label: &str) -> (crate::widgets::Icon, String, bool) {
    use crate::widgets::Icon as I;
    let named = |icon, verb: &str, path| (icon, tr(verb).into_owned(), path);
    match label {
        "Read" | "NotebookRead" => named(I::Eye, "Leer", true),
        "Write" => named(I::Edit, "Escribir", true),
        "Edit" | "MultiEdit" | "NotebookEdit" => named(I::Edit, "Editar", true),
        "Bash" | "BashOutput" | "KillShell" | "KillBash" | "!" => named(I::Terminal, "Orden", false),
        "Grep" | "Glob" | "LS" => named(I::Search, "Buscar", false),
        "WebFetch" => named(I::DocSearch, "Web", false),
        "WebSearch" => named(I::DocSearch, "Buscar en la web", false),
        "Task" | "Agent" => named(I::Outline, "Subagente", false),
        "EnterPlanMode" | "ExitPlanMode" => named(I::Outline, "Plan", false),
        "AskUserQuestion" => named(I::Hammer, "Pregunta", false),
        l => {
            let is = |es: &str| l == es || l == tr(es);
            let (icon, path) = if is("Leer") {
                (I::Eye, true)
            } else if is("Editar") || is("Borrar") || is("Mover") {
                (I::Edit, true)
            } else if is("Buscar") {
                (I::Search, false)
            } else if is("Orden") {
                (I::Terminal, false)
            } else if is("Web") {
                (I::DocSearch, false)
            } else {
                (I::Hammer, false)
            };
            (icon, l.to_string(), path)
        }
    }
}

/// Una línea de herramienta («Edit  ~/src/main.rs», «! ls» con su salida)
/// en sus partes: etiqueta, argumento y lo de debajo.
pub(crate) fn tool_parts(text: &str) -> (&str, &str, &str) {
    let (head, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (label, arg) = match head.strip_prefix("! ") {
        Some(cmd) => ("!", cmd),
        None => head.split_once("  ").unwrap_or((head, "")),
    };
    (label, arg.trim(), rest)
}

/// La ruta de una herramienta, para abrirla: con «~» desplegado y, si es
/// relativa, desde la carpeta del proyecto (con varias, la primera).
fn tool_path(arg: &str, root: &Path) -> Option<PathBuf> {
    let first = arg.split(", ").next()?.trim();
    if first.is_empty() || first.contains('*') {
        return None;
    }
    let p = match first.strip_prefix("~/") {
        Some(rest) => crate::sys::home()?.join(rest),
        None => PathBuf::from(first),
    };
    let p = if p.is_absolute() { p } else { root.join(p) };
    p.is_file().then_some(p)
}

/// La carpeta donde Claude Code guarda las conversaciones de `root`.
fn project_dir(root: &Path) -> Option<PathBuf> {
    let enc: String = root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(claude::config_dir()?.join("projects").join(enc))
}

/// «/btw ¿qué es X?» → «¿qué es X?»; «/btw» a secas, vacío.
fn btw_question(text: &str) -> Option<String> {
    let rest = text.strip_prefix("/btw")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().to_string())
}

/// Un UUID v4 para los mensajes (la CLI los devuelve con ese mismo).
pub(crate) fn new_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut words = [0u64; 2];
    for w in &mut words {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u64(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        *w = h.finish();
    }
    let b: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mut b: [u8; 16] = b.try_into().unwrap_or([0; 16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// El programa de GitHub Copilot: el de Ajustes; si no, `copilot` del
/// `PATH` o el instalado en la carpeta del usuario.
pub fn find_copilot_cli(setting: &str) -> Option<PathBuf> {
    find_agent_cli("copilot", setting)
}

/// El programa de un agente (`copilot`, `opencode`, `codex`…): el de
/// Ajustes; si no, el del `PATH` o el instalado en la carpeta del usuario
/// (`~/.local/bin`, `~/.<nombre>/bin`, los de npm, los de winget).
pub fn find_agent_cli(name: &str, setting: &str) -> Option<PathBuf> {
    // Antigravity se llama de otra forma en la terminal.
    let name = if name == ANTIGRAVITY_ID { "agy" } else { name };
    let s = setting.trim();
    if !s.is_empty() {
        let s = crate::dialogs::expand_home(s);
        return Some(crate::sys::which(&s).unwrap_or_else(|| PathBuf::from(s)));
    }
    if let Some(p) = crate::sys::which(name) {
        return Some(p);
    }
    let home = crate::sys::home()?;
    let mut places = Vec::new();
    for exe in if cfg!(windows) { vec![format!("{name}.cmd"), format!("{name}.exe")] } else { vec![name.to_string()] } {
        places.push(home.join(".local").join("bin").join(&exe));
        places.push(home.join(format!(".{name}")).join("bin").join(&exe));
        places.push(home.join(".npm-global").join("bin").join(&exe));
        if cfg!(windows) {
            if let Some(a) = std::env::var_os("APPDATA") {
                places.push(PathBuf::from(a).join("npm").join(&exe));
            }
            // Los instaladores cambian el `PATH`, pero no el de un Cid abierto.
            if let Some(a) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                places.push(a.join(name).join("bin").join(&exe));
                places.push(a.join("Programs").join("OpenAI").join("Codex").join("bin").join(&exe));
                places.push(a.join("Microsoft").join("WinGet").join("Links").join(&exe));
            }
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// El texto de un mensaje de usuario guardado (sin los resultados de herramientas).
fn user_text(v: &Value) -> Option<String> {
    let c = v.pointer("/message/content")?;
    if let Some(s) = c.as_str() {
        return Some(s.to_string());
    }
    // El contexto que añade Cid va en su propio bloque: no es del usuario.
    let parts: Vec<String> = c.as_array()?.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str().map(str::to_string)).filter(|t| !t.starts_with("[Cid] ")).collect();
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
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

fn load_conversation(root: &Path, id: &str) -> (Vec<Msg>, Vec<Change>, Vec<Todo>) {
    let Some(dir) = project_dir(root) else { return (vec![], vec![], vec![]) };
    let Ok(f) = std::fs::File::open(dir.join(format!("{id}.jsonl"))) else { return (vec![], vec![], vec![]) };
    let mut msgs: Vec<Msg> = Vec::new();
    let mut changes: Vec<Change> = Vec::new();
    let mut todos: Vec<Todo> = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        // Lo que cambió Claude, si la CLI guardó cómo estaba el fichero.
        if let (Some(before), Some(file)) = (before_from_result(&v["toolUseResult"]), v["toolUseResult"]["filePath"].as_str()) {
            let turn = msgs.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
            changes.push(Change { turn, path: PathBuf::from(file), before });
        }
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
                        Some("tool_use") => {
                            if b["name"] == "TodoWrite" {
                                todos = parse_todos(&b["input"]);
                            } else {
                                msgs.push(Msg { role: Role::Tool, text: tool_summary(b), streaming: false })
                            }
                        }
                        Some("thinking") => {
                            let t = b["thinking"].as_str().unwrap_or("").trim().to_string();
                            if !t.is_empty() {
                                msgs.push(Msg { role: Role::Thinking, text: t, streaming: false });
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (msgs, changes, todos)
}

/// Dónde cortar la conversación guardada de Claude para seguirla desde
/// antes de su mensaje número `k` (contando como `load_conversation`) que
/// empieza por `text`: el último mensaje suyo antes de él. `Some(None)`:
/// es el primero (se empieza de cero); `None`: no se encuentra.
fn claude_cut_point(root: &Path, id: &str, k: usize, text: &str) -> Option<Option<String>> {
    cut_point_in(&project_dir(root)?.join(format!("{id}.jsonl")), k, text)
}

fn cut_point_in(file: &Path, k: usize, text: &str) -> Option<Option<String>> {
    let f = std::fs::File::open(file).ok()?;
    let want: String = text.lines().next().unwrap_or("").trim().chars().take(40).collect();
    let mut n = 0;
    let mut last: Option<String> = None;
    let mut found: Vec<(usize, Option<String>)> = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v["type"].as_str() {
            Some("user") if v["isMeta"] != true => {
                let Some(t) = user_text(&v) else { continue };
                let t = strip_context(&t).trim().to_string();
                if t.is_empty() || t.starts_with('<') {
                    continue;
                }
                if t.starts_with(&want) {
                    found.push((n, last.clone()));
                }
                n += 1;
            }
            Some("assistant") => last = v["uuid"].as_str().map(str::to_string).or(last),
            _ => {}
        }
    }
    // El de su sitio; si no cuadra (órdenes que no se guardan igual), el
    // más cercano con ese texto.
    found.iter().min_by_key(|(at, _)| at.abs_diff(k)).map(|(_, l)| l.clone())
}

/// «Edit src/main.rs», «Bash cargo build»…
fn tool_summary(b: &Value) -> String {
    let name = b["name"].as_str().unwrap_or("?");
    let inp = &b["input"];
    if let Some(line) = own_line(name, inp) {
        return line;
    }
    let (key, arg) = ["file_path", "path", "command", "pattern", "url", "query", "description", "notebook_path"]
        .iter()
        .find_map(|k| inp[*k].as_str().map(|v| (*k, v)))
        .unwrap_or(("", ""));
    // Las rutas, con «~» en lugar de la carpeta personal (como en la barra de abajo).
    let arg = if key.ends_with("path") { crate::chrome::short_path(arg) } else { arg.to_string() };
    let arg = arg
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

/// Lo mismo, de una herramienta del editor de Cid («Depurar  src/main.c:12»).
fn own_line(tool: &str, input: &Value) -> Option<String> {
    let (verb, what) = crate::edmcp::plain(tool, input)?;
    let what: String = what.lines().next().unwrap_or("").chars().take(120).collect();
    Some(format!("{verb}  {what}").trim_end().to_string())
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
pub(crate) fn parse_iso(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let days = days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?);
    Some(days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

pub(crate) fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn load_models() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if let Some(dir) = claude::config_dir() {
        let dir = dir.join("cache").join("model-catalog");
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

pub(crate) fn b64(data: &[u8]) -> String {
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

impl AgentState {
    /// El agente de `agentes.json` de la conversación de ahora (None: Claude).
    pub fn other(&self) -> Option<&crate::agents::AgentDef> {
        if self.cur.is_empty() {
            return None;
        }
        self.defs.iter().find(|d| d.id == self.cur)
    }

    /// La conversación es con Claude Code.
    pub fn is_claude(&self) -> bool {
        self.cur.is_empty()
    }

    /// La conversación es con GitHub Copilot.
    pub fn is_copilot(&self) -> bool {
        self.cur == COPILOT_ID
    }

    /// La conversación es con OpenCode.
    pub fn is_opencode(&self) -> bool {
        self.cur == OPENCODE_ID
    }

    /// La conversación es con Codex.
    pub fn is_codex(&self) -> bool {
        self.cur == CODEX_ID
    }

    /// La conversación es con Gemini: por Antigravity o por Gemini CLI.
    pub fn is_antigravity(&self) -> bool {
        self.cur == ANTIGRAVITY_ID
    }

    pub fn is_gemini(&self) -> bool {
        self.cur == GEMINI_ID
    }

    /// Se le habla por el Agent Client Protocol (todos menos Claude y Codex).
    pub fn is_acp(&self) -> bool {
        self.is_copilot() || self.is_opencode() || self.is_antigravity() || self.is_gemini()
    }

    /// Es un agente de programar con su CLI (Claude o los de `CLIS`): trabaja en el proyecto y pide permisos. Los de
    /// `agentes.json` solo contestan.
    pub fn is_cli(&self) -> bool {
        self.is_claude() || CLIS.iter().any(|c| c.0 == self.cur)
    }

    /// Da las sugerencias al escribir (Claude o Copilot: OpenCode y Codex
    /// arrancan un agente entero para cada una, demasiado lentos para eso).
    pub fn suggests(&self) -> bool {
        self.is_claude() || self.is_copilot()
    }

    /// Los modelos que se sabe que ofrece el agente de ahora: (id, nombre, descripción).
    pub fn cli_models(&self) -> &[(String, String, String)] {
        if self.is_codex() {
            &self.codex.models
        } else if self.is_acp() {
            &self.acp.models
        } else {
            &self.models
        }
    }

    /// El nombre, el color y el icono del agente de ahora.
    pub fn name(&self) -> String {
        if let Some(c) = CLIS.iter().find(|c| c.0 == self.cur) {
            return c.1.to_string();
        }
        self.other().map(|d| d.nombre.clone()).unwrap_or_else(|| "Claude".to_string())
    }

    pub fn color(&self) -> Color32 {
        match self.cur.as_str() {
            COPILOT_ID => COPILOT,
            OPENCODE_ID => OPENCODE,
            CODEX_ID => CODEX,
            ANTIGRAVITY_ID => ANTIGRAVITY,
            GEMINI_ID => GEMINI,
            _ => self.other().map(|d| d.color).unwrap_or(CLAUDE),
        }
    }

    pub fn icon(&self) -> crate::widgets::Icon {
        match self.cur.as_str() {
            COPILOT_ID => crate::widgets::Icon::Copilot,
            OPENCODE_ID => crate::widgets::Icon::OpenCode,
            CODEX_ID => crate::widgets::Icon::Codex,
            ANTIGRAVITY_ID => crate::widgets::Icon::Antigravity,
            GEMINI_ID => crate::widgets::Icon::Gemini,
            _ if self.other().is_some() => crate::widgets::Icon::DocSearch,
            _ => crate::widgets::Icon::Claude,
        }
    }

    /// Habla con la CLI de Copilot u OpenCode.
    fn acp_live(&self) -> bool {
        self.proc.as_ref().is_some_and(|p| p.proto == Proto::Acp)
    }

    /// Habla con Codex.
    fn codex_live(&self) -> bool {
        self.proc.as_ref().is_some_and(|p| p.proto == Proto::Codex)
    }

    /// Lee (otra vez) `agentes.json`.
    pub fn read_defs(&mut self) {
        let (defs, err) = crate::agents::load();
        self.defs = defs;
        self.defs_err = err;
        self.defs_read = true;
    }

    pub(crate) fn tz(&mut self) -> i64 {
        *self.tz.get_or_insert_with(crate::sys::tz_offset)
    }

    /// Una línea de JSON a la CLI.
    pub(crate) fn write_line(&mut self, v: &Value) -> bool {
        let Some(p) = &mut self.proc else { return false };
        let mut line = v.to_string();
        line.push('\n');
        p.stdin.write_all(line.as_bytes()).and_then(|_| p.stdin.flush()).is_ok()
    }

    /// Contesta a lo que pedía la CLI.
    fn respond(&mut self, id: &str, response: Value) {
        self.write_line(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}}));
    }

    fn push_ask(&mut self, ask: Ask) {
        // Una orden que solo mira no se pregunta (si no se apaga en Ajustes).
        if ask.plain && self.auto_read.as_ref().is_some_and(|root| ask.cmd.as_ref().is_some_and(|c| crate::agentsafe::read_only(c, root))) {
            let waiting = self.ask.replace(ask);
            self.answer(AskAct::Allow);
            self.ask = waiting;
            return;
        }
        if self.ask.is_some() {
            self.ask_queue.push_back(ask);
        } else {
            self.ask = Some(ask);
        }
    }

    fn answer(&mut self, act: AskAct) {
        let Some(mut ask) = self.ask.take() else { return };
        if ask.tool == "ExitPlanMode" && matches!(act, AskAct::Allow | AskAct::Always) {
            self.approved = ask.input["plan"].as_str().map(str::to_string);
        }
        if self.acp_live() {
            self.acp_answer(ask, act);
            return;
        }
        if self.codex_live() {
            self.codex_answer(ask, act);
            return;
        }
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

    /// No al plan, con lo que hay que cambiar (Claude sigue planeando).
    /// Quita un mensaje de la cola si aún no se le ha dado al agente; con
    /// él vuelve cómo se escribió.
    pub(crate) fn unqueue(&mut self, uuid: &str) -> Option<Draft> {
        let held = if let Some(k) = self.held.iter().position(|h| h.0 == uuid) {
            self.held.remove(k);
            true
        } else {
            self.acp_unqueue(uuid) || self.codex_unqueue(uuid)
        };
        if !held {
            return None;
        }
        self.queued.retain(|q| q.0 != uuid);
        Some(self.drafts.remove(uuid).unwrap_or_default())
    }

    /// Le da ya a Claude un mensaje de la cola (lo lee en cuanto puede,
    /// dentro del turno). Desde entonces ya no se puede editar.
    pub(crate) fn send_now(&mut self, uuid: &str) {
        if let Some(k) = self.held.iter().position(|h| h.0 == uuid) {
            let (_, line) = self.held.remove(k);
            self.drafts.remove(uuid);
            self.write_line(&line);
        }
    }

    pub fn plan_answer(&mut self, text: &str) {
        let Some(ask) = self.ask.take() else { return };
        if self.acp_live() {
            self.acp_plan_answer(ask, text);
            return;
        }
        if self.codex_live() {
            self.codex_plan_answer(ask, text);
            return;
        }
        self.respond(&ask.id, json!({"behavior": "deny", "message": format!("El usuario quiere cambios en el plan antes de empezar: {text}")}));
        self.msgs.push(Msg { role: Role::User, text: format!("{} {text}", tr("Cambios en el plan:")), streaming: false });
    }

    /// Contesta a lo pedido desde la revisión: `Some(input)` permite (con
    /// lo aceptado), `None` lo rechaza. `note` queda en la conversación.
    pub fn review_answer(&mut self, input: Option<Value>, note: String) {
        let Some(ask) = self.ask.take() else { return };
        if self.acp_live() || self.codex_live() {
            let act = if input.is_some() { AskAct::Allow } else { AskAct::Deny };
            if self.acp_live() {
                self.acp_answer(ask, act);
            } else {
                self.codex_answer(ask, act);
            }
            self.msgs.push(Msg { role: Role::Info, text: note, streaming: false });
            return;
        }
        match input {
            Some(input) => self.respond(&ask.id, json!({"behavior": "allow", "updatedInput": input})),
            None => self.respond(&ask.id, json!({"behavior": "deny", "message": "El usuario ha revisado el cambio en Cid y lo ha rechazado."})),
        }
        self.msgs.push(Msg { role: Role::Info, text: note, streaming: false });
    }

    /// Para la CLI (y lo que haya lanzado) y olvida lo que estuviera pidiendo.
    fn kill(&mut self) {
        self.next_prompt = None;
        if let Some(p) = self.proc.take() {
            if let Some(ch) = p.child.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                crate::sys::kill_tree(ch);
            }
        }
        if let Some(slot) = self.req.take() {
            if let Some(ch) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                crate::sys::kill_tree(ch);
            }
        }
        self.started = None;
        self.turn_t0 = None;
        self.activity.clear();
        self.rx = None;
        self.ask = None;
        self.ask_queue.clear();
        self.acp.reset();
        self.codex.reset();
        self.running = false;
        for m in &mut self.msgs {
            m.streaming = false;
        }
        // Lo que estaba en cola no ha llegado: vuelve a la caja, para no perderlo.
        self.held.clear();
        self.drafts.clear();
        let queued: Vec<String> = self.queued.drain(..).map(|(_, t)| t).collect();
        if !queued.is_empty() {
            let mut all = queued.join("\n\n");
            if !self.input.trim().is_empty() {
                all = format!("{all}\n\n{}", self.input.trim());
            }
            self.input = all;
        }
    }

    fn push_text(&mut self, text: &str) {
        match self.msgs.last_mut() {
            Some(m) if m.role == Role::Assistant && m.streaming => m.text.push_str(text),
            _ => self.msgs.push(Msg { role: Role::Assistant, text: text.to_string(), streaming: true }),
        }
    }

    pub(crate) fn handle(&mut self, v: &Value) {
        // Copilot y OpenCode hablan otro idioma (ACP), y Codex el suyo.
        match self.proc.as_ref().map(|p| p.proto) {
            Some(Proto::Codex) => return self.handle_codex(v),
            Some(Proto::Acp) => return self.handle_acp(v),
            _ if v.get("jsonrpc").is_some() => return self.handle_acp(v),
            _ => {}
        }
        self.map.on_event(v);
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => {
                if let Some(s) = v["session_id"].as_str() {
                    self.session = Some(s.to_string());
                }
                if let Some(m) = v["model"].as_str() {
                    self.model_seen = m.to_string();
                }
                let mut slash: Vec<String> = v["slash_commands"].as_array().into_iter().flatten().filter_map(|c| c.as_str()).filter(|c| !c.starts_with('_')).map(str::to_string).collect();
                slash.dedup();
                if !slash.is_empty() {
                    self.slash = slash;
                }
                if let Some(m) = v["permissionMode"].as_str() {
                    self.mode_live = Some(m.to_string());
                }
            }
            // El modo (al aprobar un plan, la CLI sale de él) y si está compactando.
            Some("system") if v["subtype"] == "status" => {
                if let Some(m) = v["permissionMode"].as_str() {
                    self.mode_live = Some(m.to_string());
                }
                if v["status"] == "compacting" {
                    self.activity = tr("Compactando la conversación").into_owned();
                }
            }
            Some("stream_event") => {
                let e = &v["event"];
                if e["type"] == "content_block_start" && e["content_block"]["type"] == "thinking" {
                    for m in &mut self.msgs {
                        m.streaming = false;
                    }
                    self.msgs.push(Msg { role: Role::Thinking, text: String::new(), streaming: true });
                    self.activity.clear();
                }
                if e["type"] == "content_block_delta" && e["delta"]["type"] == "thinking_delta" {
                    if let (Some(t), Some(m)) = (e["delta"]["thinking"].as_str(), self.msgs.last_mut()) {
                        if m.role == Role::Thinking && m.streaming {
                            m.text.push_str(t);
                        }
                    }
                }
                if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                    if let Some(t) = e["delta"]["text"].as_str() {
                        if self.msgs.last().is_some_and(|m| m.role == Role::Thinking) {
                            if let Some(m) = self.msgs.last_mut() {
                                m.streaming = false;
                            }
                        }
                        self.got_delta = true;
                        self.activity.clear();
                        self.push_text(t);
                    }
                }
            }
            // Lo que contesta la CLI a lo que se le pide (el contexto usado).
            Some("control_response") => {
                let r = &v["response"];
                if r["subtype"] == "success" && r["request_id"].as_str().is_some_and(|id| id.starts_with("cid-ctx")) {
                    let c = &r["response"];
                    self.ctx_used = c["totalTokens"].as_u64().unwrap_or(self.ctx_used);
                    self.ctx_max = c["maxTokens"].as_u64().unwrap_or(self.ctx_max);
                    self.ctx_pct = c["percentage"].as_f64().unwrap_or(if self.ctx_max > 0 { self.ctx_used as f64 * 100.0 / self.ctx_max as f64 } else { 0.0 });
                }
            }
            Some("assistant") => {
                if v["error"] == "authentication_failed" {
                    self.cli.auth_failed = true;
                    self.cli.again = true;
                }
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") if !self.got_delta => {
                            let t = b["text"].as_str().unwrap_or("");
                            self.push_text(t);
                        }
                        Some("tool_use") => {
                            let summary = tool_summary(b);
                            self.activity = summary.clone();
                            match (b["name"].as_str().unwrap_or(""), b["input"]["command"].as_str()) {
                                ("Bash", Some(c)) => self.ran.push(c.to_string()),
                                (name, _) => self.acted |= !crate::agentsafe::looks(name),
                            }
                            if b["name"] == "TodoWrite" {
                                self.todos = parse_todos(&b["input"]);
                                self.todos_open = true;
                            } else {
                                self.msgs.push(Msg { role: Role::Tool, text: summary, streaming: false });
                            }
                            if let (Some(id), Some(name)) = (b["id"].as_str(), b["name"].as_str()) {
                                if name == "ExitPlanMode" {
                                    self.plan_use = Some((id.to_string(), b["input"]["plan"].as_str().unwrap_or("").to_string()));
                                }
                                if crate::review::reviewable(name) {
                                    self.tools.insert(id.to_string(), (name.to_string(), b["input"].clone()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                self.got_delta = false;
            }
            Some("user") if v["isReplay"] == true => {
                // Claude ha cogido un mensaje de la cola: va a la conversación aquí.
                if let Some(k) = v["uuid"].as_str().and_then(|u| self.queued.iter().position(|q| q.0 == u)) {
                    let (uuid, text) = self.queued.remove(k);
                    if let Some(d) = self.drafts.remove(&uuid) {
                        self.sent_drafts.insert(self.msgs.len(), d);
                    }
                    for m in &mut self.msgs {
                        m.streaming = false;
                    }
                    self.got_delta = false;
                    self.msgs.push(Msg { role: Role::User, text, streaming: false });
                }
            }
            Some("user") => {
                let results: Vec<&Value> = v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten().filter(|b| b["type"] == "tool_result").collect();
                let info = if v["tool_use_result"].is_object() { &v["tool_use_result"] } else { &v["toolUseResult"] };
                for b in &results {
                    let Some(id) = b["tool_use_id"].as_str() else { continue };
                    // El plan, si se aprueba sin que Cid lo haya preguntado.
                    if let Some((_, plan)) = self.plan_use.take_if(|p| p.0 == id) {
                        if b["is_error"] != true {
                            self.approved = Some(info["plan"].as_str().map_or(plan, str::to_string));
                        }
                    }
                    let snap = self.snaps.remove(id);
                    let Some((name, input)) = self.tools.remove(id) else { continue };
                    if b["is_error"] == true {
                        continue;
                    }
                    let Some(file) = input["file_path"].as_str() else { continue };
                    let path = PathBuf::from(file);
                    // Cómo estaba: lo que dice la CLI, lo que se vio al pedir
                    // permiso o, en un Edit, lo de ahora con el cambio al revés.
                    let before = (results.len() == 1).then(|| before_from_result(info)).flatten().or(snap).or_else(|| {
                        (name == "Edit").then(|| {
                            let now = std::fs::read_to_string(&path).ok()?;
                            let s = |k: &str| input[k].as_str().unwrap_or("").to_string();
                            let (new, old) = (s("new_string"), s("old_string"));
                            // Solo si no hay duda de dónde fue: el texto nuevo está una
                            // vez y no era «cambiar todos» (si no, se desharía también
                            // lo que ya estaba igual en otro sitio y se escribiría mal).
                            if new.is_empty() || input["replace_all"] == true || now.matches(new.as_str()).count() != 1 {
                                return None;
                            }
                            Some(Some(now.replacen(&new, &old, 1)))
                        })?
                    });
                    if let Some(before) = before {
                        let turn = self.msgs.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
                        self.changes.push(Change { turn, path, before });
                    }
                }
                for b in v.pointer("/message/content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if b["type"] == "tool_result" {
                        self.touched = true;
                    }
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
                    // Cómo está el fichero antes de dejar que lo cambie.
                    if let (Some(tid), Some(tool)) = (r["tool_use_id"].as_str(), r["tool_name"].as_str()) {
                        if crate::review::reviewable(tool) {
                            if let Some(f) = r["input"]["file_path"].as_str() {
                                self.snaps.insert(tid.to_string(), std::fs::read_to_string(f).ok());
                                self.tools.entry(tid.to_string()).or_insert_with(|| (tool.to_string(), r["input"].clone()));
                            }
                        }
                    }
                    // Si ya hay una a la vista, esta espera su turno (antes la
                    // tapaba y la primera no se contestaba nunca).
                    self.push_ask(Ask::new(id, r));
                } else {
                    self.write_line(&json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": "Cid no sabe contestar a esto"}}));
                }
            }
            Some("control_cancel_request") => {
                if self.ask.as_ref().is_some_and(|a| v["request_id"] == a.id.as_str()) {
                    self.ask = None;
                }
                self.ask_queue.retain(|a| v["request_id"] != a.id.as_str());
            }
            // Llega después del `result` del turno.
            Some("prompt_suggestion") => {
                self.next_prompt = v["suggestion"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            }
            Some("result") => {
                self.next_prompt = None;
                if let Some(c) = v["total_cost_usd"].as_f64() {
                    self.cost += c;
                }
                if let Some(s) = v["session_id"].as_str() {
                    self.session = Some(s.to_string());
                }
                if v["is_error"] == true {
                    let t = v["result"].as_str().map(str::to_string).unwrap_or_else(|| v["subtype"].as_str().unwrap_or("error").to_string());
                    self.msgs.push(Msg { role: Role::Error, text: t, streaming: false });
                } else {
                    self.cli.auth_failed = false;
                }
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                // El turno ha acabado; la CLI se queda esperando el siguiente
                // (o, si queda algo en la cola, empieza otro con eso).
                self.turn_done = self.queued.is_empty();
                // Lo que se escribió mientras trabajaba, ahora (en su orden).
                for (uuid, line) in std::mem::take(&mut self.held) {
                    self.drafts.remove(&uuid);
                    self.write_line(&line);
                }
                self.ask = None;
                self.activity.clear();
                // Cuánto contexto queda: se le pregunta a la CLI.
                self.ctx_n += 1;
                let id = format!("cid-ctx-{}", self.ctx_n);
                self.write_line(&json!({"type": "control_request", "request_id": id, "request": {"subtype": "get_context_usage", "detail": "summary"}}));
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
                    draft: String::new(),
                    text: q["question"].as_str().unwrap_or("").to_string(),
                    options: q["options"].as_array().into_iter().flatten().map(|o| (o["label"].as_str().unwrap_or("").to_string(), o["description"].as_str().unwrap_or("").to_string())).collect(),
                    answer: None,
                })
                .collect()
        } else {
            vec![]
        };
        let title = own_line(&tool, &input).unwrap_or_else(|| tool_summary(&json!({"name": r["display_name"].as_str().unwrap_or(&tool), "input": input})));
        let cmd = matches!(tool.as_str(), "Bash" | "PowerShell").then(|| input["command"].as_str().unwrap_or("").to_string());
        let plain = tool == "Bash" && input["dangerouslyDisableSandbox"] != true;
        Ask { form: None, cmd, plain, id, title, detail: ask_detail(&tool, &input), tool, input, reviewed: false, suggestions: r["permission_suggestions"].clone(), questions }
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
        // De las de Cid, solo lo que no cabe en su línea.
        _ if crate::edmcp::own(tool).is_some() => {
            let what = crate::edmcp::plain(tool, input).map(|p| p.1).unwrap_or_default();
            if what.lines().count() > 1 || what.chars().count() > 120 { cut(what) } else { String::new() }
        }
        _ => match input.as_object() {
            Some(o) if !o.is_empty() => cut(serde_json::to_string_pretty(input).unwrap_or_default()),
            _ => String::new(),
        },
    }
}

/// Con qué código ha acabado; en negativo, la señal que lo ha matado.
fn exit_code(s: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&s).map(|n| -n);
    #[cfg(not(unix))]
    let signal = None;
    s.code().or(signal)
}

/// Por qué se ha quedado a medias, si se ha cerrado él.
fn closed(who: &str, code: Option<i32>) -> String {
    let text = match code {
        // Los avisos de memoria del sistema acaban en esta señal.
        Some(-9) if cfg!(unix) => format!("El sistema ha cerrado {who} a la fuerza: suele ser por falta de memoria, al compilar algo grande."),
        Some(n) if cfg!(unix) && n < 0 => format!("{who} se ha cerrado de golpe (señal {}).", -n),
        Some(0) => format!("{who} se ha cerrado antes de acabar."),
        Some(n) => format!("{who} se ha cerrado con un error ({n})."),
        None => format!("{who} se ha cerrado sin decir por qué."),
    };
    tr(&text).into_owned()
}

/// Un mensaje de la CLI con el que el turno acaba o que espera respuesta.
fn needs_you(v: &Value) -> bool {
    v["type"] == "result"
        || (v["type"] == "control_request" && v.pointer("/request/subtype").is_some_and(|s| s == "can_use_tool"))
        || v.pointer("/result/stopReason").is_some()
        || v["method"].as_str().is_some_and(|m| m == "turn/completed" || m == "session/request_permission" || m.ends_with("/requestApproval"))
}

impl App {
    pub fn agent_tick(&mut self) {
        self.agent.auto_read = self.settings.agent_auto_read.then(|| self.root.clone());
        self.review_tick();
        // Contestada una petición de permiso, la siguiente que esperaba.
        if self.agent.ask.is_none() {
            self.agent.ask = self.agent.ask_queue.pop_front();
        }
        // La conversación que se estaba leyendo, si ya está (y sigue siendo
        // la que se ve). Lo que se haya escrito mientras va detrás.
        if let Some((id, r)) = job::take(&mut self.agent.loading) {
            if let (Ok((mut msgs, ch, todos)), true) = (r, self.agent.session.as_deref() == Some(id.as_str())) {
                let after: Vec<Msg> = self.agent.msgs.drain(..).skip(1).collect();
                msgs.extend(after);
                self.agent.msgs = msgs;
                self.agent.changes = ch;
                // Los de antes no se marcan en el editor, ni valen las fotos.
                self.marks.clear();
                self.marks.seen = self.agent.changes.len();
                self.points = Default::default();
                self.agent.todos = todos;
            }
        }
        if let Some(plan) = self.agent.approved.take() {
            self.plan_save(&plan);
        }
        if std::mem::take(&mut self.agent.touched) {
            self.watch.last_check = None;
            // Lo que haya creado o borrado, a la vista.
            self.explorer.refresh();
        }
        // El agente elegido (en Ajustes, que comparten las ventanas): si ya
        // no está en agentes.json (ni es Copilot, OpenCode o Codex), Claude.
        if !self.agent.defs_read && (self.agent.open || !self.settings.agent_active.is_empty()) {
            self.agent.read_defs();
        }
        let active = &self.settings.agent_active;
        let want = if CLIS.iter().any(|c| c.0 == active) || self.agent.defs.iter().any(|d| d.id == *active) { active.clone() } else { String::new() };
        if want != self.agent.cur {
            self.switch_agent(&want);
        }
        self.agent_shell_tick();
        let a = &mut self.agent;
        a.side.tick();
        if let Some((_, Ok(h))) = job::take(&mut a.history_rx) {
            a.history = h;
        }
        let Some(rx) = a.rx.take() else { return };
        let mut done = None;
        let mut reply = None;
        let mut keep = true;
        loop {
            match rx.try_recv() {
                Ok(Ev::Json(v)) => {
                    a.seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    a.handle(&v)
                }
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
                a.turn_t0 = None;
            }
        } else {
            // La CLI se ha ido (o no llegó a arrancar).
            let cut = std::mem::take(&mut a.running) && !turn_done;
            a.proc = None;
            a.ask = None;
            for m in &mut a.msgs {
                m.streaming = false;
            }
            if let Some((code, err)) = done {
                let signal = cfg!(unix) && code.is_some_and(|c| c < 0);
                diag::note(Area::Agent, if code == Some(0) { Level::Info } else { Level::Warn }, "Se ha cerrado el agente", &[(if signal { "señal" } else { "código" }, code.map_or(Val::Is("ninguno"), |c| Val::N(c.unsigned_abs() as u64)))]);
                let said = a.msgs.last().is_some_and(|m| m.role == Role::Error);
                let err = err.trim().lines().last().filter(|_| code != Some(0) && !said);
                a.msgs.extend(err.map(|e| Msg { role: Role::Error, text: e.to_string(), streaming: false }));
                // Que no se quede parado sin que se sepa por qué.
                if cut && (signal || (err.is_none() && !said)) {
                    let text = format!("{} {}", closed(&a.name(), code), tr("La conversación sigue donde estaba: escribe «sigue»."));
                    a.msgs.push(Msg { role: Role::Error, text, streaming: false });
                }
            }
            a.req = None;
            a.started = None;
            a.turn_t0 = None;
        }
        if let Some((q, r)) = reply {
            self.got_reply(q, r);
        }
        self.sync_agent_mode();
        // Si ahora se va a comprobar, se avisa cuando se sepa cómo ha ido.
        let hold = turn_done && keep && self.turn.is_some() && self.turn_checks() && !self.agent.told.load(std::sync::atomic::Ordering::Relaxed);
        self.agent_notices((turn_done && !hold) || !keep);
        if turn_done && keep {
            // Los demás no piden que se apruebe: se les contesta que adelante.
            if !self.agent.is_claude() {
                self.idea_planned();
            }
            self.turn_ended();
        }
        if turn_done || !keep {
            // Lo que Claude haya cambiado se vuelve a leer (files_tick), y la lista de conversaciones.
            self.refresh_history();
        }
    }

    /// Avisa en el escritorio si ha acabado o pide algo y Cid no está delante.
    pub(crate) fn agent_notices(&mut self, done: bool) {
        let who = self.agent.name();
        let id = self.agent.ask.as_ref().map(|k| k.id.clone()).unwrap_or_default();
        let new_ask = !id.is_empty() && id != self.agent.asked;
        if !done && !new_ask {
            return;
        }
        // Ya lo ha dicho el hilo que lee.
        if self.agent.told.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.agent.asked = id;
            return;
        }
        if new_ask {
            let title = self.agent.ask.as_ref().map(|k| k.title.clone()).unwrap_or_default();
            self.agent.asked = id;
            self.notify_away(&format!("Cid · {}", tr(&format!("{who} te necesita"))), &title.chars().take(160).collect::<String>());
        } else {
            let last = self.agent.msgs.iter().rev().find(|m| matches!(m.role, Role::Assistant | Role::Error)).map(|m| m.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(160).collect::<String>());
            self.notify_away(&format!("Cid · {}", tr(&format!("{who} ha terminado"))), &last.unwrap_or_default());
        }
    }

    pub fn refresh_history(&mut self) {
        let root = self.root.clone();
        let other = self.agent.other().map(|d| d.id.clone());
        let cur = self.agent.cur.clone();
        let (oc_cli, cx_cli, ag_cli) = (self.settings.opencode_cli.clone(), self.settings.codex_cli.clone(), self.settings.antigravity_cli.clone());
        self.agent.history_rx = Some(Job::start("conversaciones", &self.ctx, move |_| match (other, cur.as_str()) {
            (Some(id), _) => crate::agents::list(&id, &root),
            (None, COPILOT_ID) => acp::list_history(&root),
            (None, OPENCODE_ID) => acp::list_acp_history(OPENCODE_ID, &oc_cli, &root),
            (None, ANTIGRAVITY_ID) => acp::list_acp_history(ANTIGRAVITY_ID, &ag_cli, &root),
            (None, GEMINI_ID) => acp::list_gemini_history(&root),
            (None, CODEX_ID) => codex::list_history(&cx_cli, &root),
            _ => list_history(&root),
        }));
    }

    /// Pasa la barra a otro agente («» Claude): lo que estuviera haciendo se
    /// para, y su conversación se guarda para cuando se vuelva a él.
    fn switch_agent(&mut self, to: &str) {
        // Solo trabaja una IA: el agente de antes se para, y con él lo que
        // estuviera sugiriendo al escribir (ahora sugiere el nuevo).
        self.stop_agent();
        self.turn = None;
        self.memo = None;
        self.ai.clear();
        self.ai.error = None;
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
        a.side.clear();
        // Lo que contó el agente de antes (sus órdenes «/», su modelo, su contexto).
        a.slash.clear();
        a.comp_cache = None;
        a.model_seen.clear();
        a.ctx_used = 0;
        a.ctx_max = 0;
        a.ctx_pct = 0.0;
        a.focus_input = a.open;
        if a.open && (a.history_view || a.history.is_empty()) {
            self.refresh_history();
        }
    }

    /// Elegir agente: Claude o uno de `agentes.json` (que se vuelve a leer).
    pub fn pick_agent(&mut self) {
        self.agent.read_defs();
        let mark = |on: bool| if on { "• " } else { "" };
        let mut items: Vec<(String, Action)> = vec![
            (format!("{}Claude\t{}", mark(self.agent.is_claude()), tr("Claude Code, en la carpeta del proyecto")), Action::SetAgent(String::new())),
        ];
        for (id, name, desc) in CLIS {
            items.push((format!("{}{name}\t{}", mark(self.agent.cur == *id), tr(desc)), Action::SetAgent(id.to_string())));
        }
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
            if self.agent.turns.is_empty() {
                if let Some(g) = crate::guide::context(&self.root) {
                    question = format!("{question}\n\n{g}");
                }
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
            // Por si se ha instalado, actualizado o cambiado de cuenta.
            self.agent.cli.again = true;
            if self.agent.history.is_empty() {
                self.refresh_history();
            }
            self.kit_refresh();
        }
    }

    /// El modelo del agente de ahora; con OpenCode, también en la sesión abierta.
    pub fn set_agent_model(&mut self, model: String) {
        if *self.agent_model_mut() == model {
            return;
        }
        *self.agent_model_mut() = model.clone();
        self.settings.save();
        if self.agent.is_opencode() && self.agent.acp_live() && !model.is_empty() {
            self.agent.acp_set_model(&model);
        }
    }

    pub fn pick_agent_model(&mut self) {
        if self.agent.is_cli() && !self.agent.is_claude() {
            // Los que ofrece la cuenta (los dice el agente al abrir la sesión
            // y, en OpenCode, también se le preguntan sin abrirla).
            if self.agent.is_opencode() {
                let (cli, root) = (self.settings.opencode_cli.clone(), self.root.clone());
                self.agent.refresh_opencode_models(&cli, &root);
            }
            let name = self.agent.name();
            let cur = self.agent_model_mut().clone();
            let mut items: Vec<(String, Action)> = vec![(format!("{}{}\t", if cur.is_empty() { "• " } else { "" }, tr(&format!("El de {name} por defecto"))), Action::SetAgentModel(String::new()))];
            for (id, mname, desc) in self.agent.cli_models() {
                let mark = if *id == cur { "• " } else { "" };
                items.push((format!("{mark}{}\t{desc}", if mname.is_empty() { id } else { mname }), Action::SetAgentModel(id.clone())));
            }
            if self.agent.cli_models().is_empty() {
                self.say(tr(&format!("Los modelos de tu cuenta se ven al empezar una conversación con {name}")).into_owned(), false);
            }
            self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr(&format!("Modelo de {name}")), items));
            return;
        }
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
        self.idea_planned();
        let a = &mut self.agent;
        a.map.reset();
        a.side.clear();
        a.msgs.clear();
        a.changes.clear();
        a.todos.clear();
        a.think_open.clear();
        a.ctx_used = 0;
        a.ctx_pct = 0.0;
        a.undo_ask = None;
        a.note_next = None;
        self.turn = None;
        self.memo = None;
        a.sel.clear();
        a.session = None;
        a.cost = 0.0;
        a.turns.clear();
        a.sent_drafts.clear();
        a.editing = None;
        a.next_prompt = None;
        a.resume_at = None;
        a.history_view = false;
        a.focus_input = true;
        self.kit_refresh();
    }

    pub fn open_conversation(&mut self, id: String) {
        self.stop_agent();
        self.turn = None;
        self.memo = None;
        self.agent.sent_drafts.clear();
        self.agent.editing = None;
        self.agent.resume_at = None;
        self.agent.map.reset();
        self.agent.side.clear();
        let (msgs, turns, cost) = match self.agent.other() {
            Some(d) => {
                let s = crate::agents::load_conv(&d.id, &id).unwrap_or_default();
                (s.msgs, s.turns, s.cost)
            }
            // Copilot, OpenCode y Codex la cuentan ellos al retomarla (ver
            // `acp.rs` y `codex.rs`).
            None if self.agent.is_acp() || self.agent.is_codex() => {
                self.agent.changes.clear();
                self.agent.todos.clear();
                if self.agent.is_codex() {
                    self.agent.codex.show_replay = true;
                } else {
                    self.agent.acp.show_replay = true;
                }
                (vec![Msg { role: Role::Info, text: tr("Cargando la conversación…").into_owned(), streaming: false }], vec![], 0.0)
            }
            None => {
                let (root, sid) = (self.root.clone(), id.clone());
                self.agent.loading = Some(Job::keyed("abrir conversación", id.clone(), &self.ctx, move |_| load_conversation(&root, &sid)));
                self.agent.changes.clear();
                self.agent.todos.clear();
                (vec![Msg { role: Role::Info, text: tr("Cargando la conversación…").into_owned(), streaming: false }], vec![], 0.0)
            }
        };
        let a = &mut self.agent;
        if a.other().is_some() {
            a.changes.clear();
        }
        if a.other().is_some() {
            a.todos.clear();
        }
        a.todos_open = false;
        a.think_open.clear();
        a.ctx_used = 0;
        a.ctx_pct = 0.0;
        a.undo_ask = None;
        a.note_next = None;
        a.msgs = msgs;
        a.turns = turns;
        a.sel.clear();
        a.session = Some(id);
        a.cost = cost;
        a.history_view = false;
        a.focus_input = true;
        if a.acp.show_replay || a.codex.show_replay {
            let (key, ctx) = (self.agent_key(), self.ctx.clone());
            self.start_agent(&key, &ctx);
        }
    }

    /// Para lo que esté haciendo (y la CLI: la siguiente vez se retoma la
    /// conversación donde estaba).
    /// Devuelve a la caja un mensaje (para editarlo y volver a mandarlo),
    /// con sus adjuntos; lo que hubiera escrito queda debajo.
    pub(crate) fn restore_draft(&mut self, d: Draft) {
        let a = &mut self.agent;
        let rest = a.input.trim().to_string();
        a.input = if rest.is_empty() { d.text } else { format!("{}\n\n{rest}", d.text) };
        for p in d.attached {
            if !a.attached.contains(&p) {
                a.attached.push(p);
            }
        }
        a.snippets.extend(d.snippets);
        a.pasted.extend(d.pasted);
        a.comp_closed = Some(a.input.clone());
        a.focus_input = true;
        a.caret_end = true;
    }

    /// Editar un mensaje ya mandado: vuelve a la caja y, al mandarlo, la
    /// conversación sigue desde antes de él.
    pub(crate) fn edit_sent(&mut self, i: usize) {
        let a = &mut self.agent;
        if a.running || a.msgs.get(i).is_none_or(|m| m.role != Role::User) {
            return;
        }
        let d = a.sent_drafts.get(&i).cloned().unwrap_or_else(|| Draft { text: a.msgs[i].text.clone(), ..Default::default() });
        a.input.clear();
        a.attached.clear();
        a.snippets.clear();
        a.pasted.clear();
        a.editing = Some(i);
        a.edit_undo = a.changes.iter().any(|c| c.turn >= i);
        self.restore_draft(d);
    }

    /// Antes de mandar el mensaje editado: deja la conversación como
    /// estaba antes del original. False si no se puede.
    fn cut_for_edit(&mut self, i: usize) -> bool {
        let first = !self.agent.msgs[..i.min(self.agent.msgs.len())].iter().any(|m| m.role == Role::User);
        let at = if first {
            Some(None)
        } else {
            let k = self.agent.msgs[..i].iter().filter(|m| m.role == Role::User).count();
            let text = self.agent.msgs.get(i).map(|m| m.text.clone()).unwrap_or_default();
            self.agent.session.clone().and_then(|sid| claude_cut_point(&self.root, &sid, k, &text))
        };
        let Some(at) = at else {
            self.agent.msgs.push(Msg { role: Role::Error, text: tr("No se encuentra ese mensaje en la conversación guardada: no se puede seguir desde él").into_owned(), streaming: false });
            return false;
        };
        let undo = self.agent.edit_undo && self.agent.changes.iter().any(|c| c.turn >= i);
        let kept = self.agent.changes.iter().any(|c| c.turn >= i) && !undo;
        if undo {
            self.agent_rewind(i);
        }
        let a = &mut self.agent;
        a.kill();
        a.input.clear();
        a.msgs.truncate(i);
        a.sent_drafts.retain(|k, _| *k < i);
        a.think_open.retain(|k| *k < i);
        a.changes.retain(|c| c.turn < i);
        a.todos.clear();
        a.undo_ask = None;
        a.note_next = kept.then(|| "Ojo: los ficheros pueden tener cambios hechos en una versión anterior de esta conversación (el usuario ha editado un mensaje suyo y la conversación sigue desde antes de él).".to_string());
        match at {
            None => a.session = None,
            Some(uuid) => a.resume_at = Some(uuid),
        }
        true
    }

    pub fn stop_agent(&mut self) {
        if self.agent.running {
            self.agent.msgs.push(Msg { role: Role::Info, text: tr("Parado.").into_owned(), streaming: false });
        }
        self.agent.kill();
    }

    /// Ficheros soltados en el panel: se le dan a Claude con el próximo mensaje.
    /// Pregunta a Claude por lo elegido en el editor (o, sin nada elegido,
    /// por la línea del error o el fichero): lo añade a la conversación y,
    /// salvo con `Add`, manda ya la petición.
    pub fn agent_ask(&mut self, kind: AiAsk, ctx: &egui::Context) {
        if !self.settings.agent_panel {
            return;
        }
        let Some(d) = self.doc().filter(|d| !d.is_media() && d.note.is_none()) else { return };
        let rel = d.path.as_ref().map(|p| p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned()).unwrap_or_else(|| d.name.clone());
        let name = d.name.clone();
        let lang = d.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let range = match (&kind, d.selection()) {
            (_, Some((a, b))) => Some((d.buf.line_of(a), d.buf.line_of(b.saturating_sub(1).max(a)))),
            // Un error: su línea y unas pocas alrededor.
            (AiAsk::FixError(_, l), None) => Some((l.saturating_sub(3), (l + 3).min(d.buf.len_lines().saturating_sub(1)))),
            // Añadir sin nada elegido: la línea del cursor.
            (AiAsk::Add, None) => {
                let l = d.buf.line_of(d.caret.min(d.buf.len_chars()));
                Some((l, l))
            }
            _ => None,
        };
        let snip = range.map(|(la, lb)| {
            let (a, b) = (d.buf.line_start(la), if lb + 1 < d.buf.len_lines() { d.buf.line_start(lb + 1) } else { d.buf.len_chars() });
            let label = if la == lb { format!("{name}:{}", la + 1) } else { format!("{name}:{}-{}", la + 1, lb + 1) };
            Snip { label, rel: rel.clone(), lines: (la + 1, lb + 1), lang: lang.clone(), text: d.buf.slice(a, b) }
        });
        if !self.agent.open {
            self.toggle_agent();
        }
        let a = &mut self.agent;
        a.history_view = false;
        a.focus_input = true;
        if let Some(sn) = snip {
            if !a.snippets.iter().any(|s| s.rel == sn.rel && s.lines == sn.lines) {
                a.snippets.push(sn);
            }
        }
        let what = if range.is_some() { "este código" } else { "este fichero" };
        let ask = match &kind {
            AiAsk::Add => return,
            AiAsk::Explain => format!("Explica {what}: qué hace y cómo."),
            AiAsk::Fix => format!("Busca y arregla los fallos de {what}."),
            AiAsk::Improve => format!("Mejora {what} (más claro y sencillo), sin cambiar lo que hace."),
            AiAsk::Tests => format!("Escribe pruebas para {what}, en el estilo de las del proyecto."),
            AiAsk::FixError(msg, l) => format!("Arregla este error de {rel}, línea {}: {msg}", l + 1),
        };
        if range.is_none() {
            // Sin trozo, que sepa de qué fichero se habla.
            a.input = format!("{} ({rel})", tr(&ask));
        } else {
            a.input = tr(&ask).into_owned();
        }
        if !a.running {
            self.send_to_agent(ctx);
        }
    }

    /// El error (o aviso) del analizador en la línea del cursor: (mensaje, línea).
    pub fn diag_at_caret(&self) -> Option<(String, usize)> {
        let d = self.doc()?;
        let line = d.buf.line_of(d.caret.min(d.buf.len_chars()));
        let here: Vec<&crate::lsp::Diag> = self.diags_of(d).iter().filter(|g| g.line <= line && line <= g.end_line && g.severity <= 2).collect();
        let g = here.iter().min_by_key(|g| g.severity)?;
        Some((g.message.lines().next().unwrap_or("").to_string(), g.line))
    }

    /// Los errores y avisos del analizador en el fichero, para el contexto.
    fn diags_context(&self, rel: &str) -> Option<String> {
        let d = self.doc()?;
        let mut list: Vec<&crate::lsp::Diag> = self.diags_of(d).iter().filter(|g| g.severity <= 2).collect();
        if list.is_empty() {
            return None;
        }
        list.sort_by_key(|g| (g.severity, g.line));
        let n = list.len();
        let mut out = format!("Errores y avisos del analizador en {rel}:");
        for g in list.iter().take(15) {
            let kind = if g.severity == 1 { "error" } else { "aviso" };
            out.push_str(&format!("\n- línea {} ({kind}): {}", g.line + 1, g.message.lines().next().unwrap_or("")));
        }
        if n > 15 {
            out.push_str(&format!("\n- … y {} más", n - 15));
        }
        Some(out)
    }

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
    fn start_agent(&mut self, key: &Key, ctx: &egui::Context) -> bool {
        let copilot = self.agent.is_copilot();
        let cur = self.agent.cur.clone();
        let find = || if cur.is_empty() { find_cli(&key.2) } else { find_agent_cli(&cur, &key.2) };
        // Recién instalado, puede no estar aún en el `PATH` de este Cid.
        let cli = find().or_else(|| {
            crate::sys::refresh_path();
            find()
        });
        let Some(cli) = cli else {
            let e = match cur.as_str() {
                COPILOT_ID => tr("No se encuentra GitHub Copilot CLI: instálalo o indica el programa en Ajustes → Modelos de IA"),
                OPENCODE_ID => tr("No se encuentra OpenCode: instálalo o indica el programa en Ajustes → Modelos de IA"),
                ANTIGRAVITY_ID => tr("No se encuentra Antigravity: instálalo o indica el programa en Ajustes → Modelos de IA"),
                GEMINI_ID => tr("No se encuentra Gemini CLI: instálalo o indica el programa en Ajustes → Modelos de IA"),
                CODEX_ID => tr("No se encuentra Codex: instálalo o indica el programa en Ajustes → Modelos de IA"),
                _ => tr("No se encuentra Claude Code: instálalo con el botón de arriba o indica el programa en Ajustes → Modelos de IA"),
            };
            self.agent.msgs.push(Msg { role: Role::Error, text: e.into_owned(), streaming: false });
            return false;
        };
        let mut cmd = if self.agent.is_claude() { claude::command(&cli) } else { crate::sys::command(&cli) };
        // Las herramientas de PDF de Cid (`cid --mcp-pdf`), si están activadas.
        self.agent.pdf_mcp = self.settings.agent_pdf_tools.then(|| std::env::current_exe().ok()).flatten().map(|p| p.to_string_lossy().into_owned());
        // Y lo que sabe el editor (`cid --mcp-editor`).
        self.agent.editor_mcp = None;
        if self.settings.agent_editor_tools {
            if let (Ok(exe), Some(f)) = (std::env::current_exe(), self.edmcp.file(self.settings.agent_drive, self.settings.agent_plan, ctx)) {
                self.agent.editor_mcp = Some((exe.to_string_lossy().into_owned(), f.to_string_lossy().into_owned()));
            }
        }
        if matches!(cur.as_str(), OPENCODE_ID | ANTIGRAVITY_ID | GEMINI_ID) {
            // Por el Agent Client Protocol; el modelo y el esfuerzo se le
            // dicen al abrir la sesión (ver `acp.rs`).
            cmd.arg(if cur == GEMINI_ID { "--acp" } else { "acp" });
            return self.spawn_agent(cmd, &cli, key, ctx, Proto::Acp);
        }
        if cur == CODEX_ID {
            // Su app-server: JSON-RPC por la entrada y la salida (ver `codex.rs`).
            if let Some(exe) = &self.agent.pdf_mcp {
                let q = serde_json::Value::String(exe.clone()).to_string();
                cmd.args(["-c", &format!("mcp_servers.cid-pdf.command={q}"), "-c", r#"mcp_servers.cid-pdf.args=["--mcp-pdf"]"#]);
            }
            if let Some((exe, f)) = &self.agent.editor_mcp {
                let q = |s: &str| serde_json::Value::String(s.to_string()).to_string();
                cmd.args(["-c", &format!("mcp_servers.cid-editor.command={}", q(exe)), "-c", &format!("mcp_servers.cid-editor.args=[\"--mcp-editor\",{}]", q(f))]);
                // Unas pruebas pueden tardar.
                cmd.args(["-c", "mcp_servers.cid-editor.tool_timeout_sec=900"]);
            }
            cmd.arg("app-server");
            return self.spawn_agent(cmd, &cli, key, ctx, Proto::Codex);
        }
        if copilot {
            // Por el Agent Client Protocol: se queda abierta y pide los
            // permisos y los formularios compatibles aquí.
            cmd.arg("--acp");
            if !key.0.is_empty() {
                cmd.args(["--model", &key.0]);
            }
            if !key.3.is_empty() {
                cmd.args(["--reasoning-effort", &key.3]);
            }
            return self.spawn_agent(cmd, &cli, key, ctx, Proto::Acp);
        }
        cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages"]);
        // Los permisos se piden aquí, por la entrada y la salida.
        cmd.args(["--permission-prompt-tool", "stdio", "--permission-mode", &key.1]);
        if !key.0.is_empty() {
            cmd.args(["--model", &key.0]);
        }
        if !key.3.is_empty() {
            cmd.args(["--effort", &key.3]);
        }
        // Que se vea lo que razona (resumido), y su lista de tareas.
        cmd.args(["--settings", r#"{"showThinkingSummaries":true}"#]);
        let mut servers = serde_json::Map::new();
        if let Some(exe) = &self.agent.pdf_mcp {
            servers.insert("cid-pdf".into(), json!({"type": "stdio", "command": exe, "args": ["--mcp-pdf"]}));
        }
        if let Some((exe, f)) = &self.agent.editor_mcp {
            servers.insert("cid-editor".into(), json!({"type": "stdio", "command": exe, "args": ["--mcp-editor", f]}));
            // Las que solo miran, sin preguntar.
            cmd.args(["--allowedTools", &crate::edmcp::READ_ONLY.iter().map(|t| format!("mcp__cid-editor__{t}")).collect::<Vec<_>>().join(",")]);
        }
        if !servers.is_empty() {
            cmd.args(["--mcp-config", &json!({ "mcpServers": servers }).to_string()]);
        }
        cmd.env("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1");
        if let Some(s) = &self.agent.session {
            cmd.args(["--resume", s]);
            // Editando un mensaje: desde antes de él, en otra conversación
            // (la de antes queda como estaba).
            if let Some(at) = self.agent.resume_at.take() {
                cmd.args(["--resume-session-at", &at, "--fork-session"]);
            }
        }
        self.spawn_agent(cmd, &cli, key, ctx, Proto::Claude)
    }

    /// Lanza la CLI y lee lo que dice, una línea de JSON por mensaje.
    fn spawn_agent(&mut self, cmd: std::process::Command, cli: &Path, key: &Key, ctx: &egui::Context, proto: Proto) -> bool {
        let mut cmd = crate::apart::with(cmd);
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
        let (seen, told) = (Arc::new(std::sync::atomic::AtomicU64::new(0)), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        self.agent.seen = seen.clone();
        self.agent.told = told.clone();
        let (notices, who) = (self.settings.agent_notify, self.agent.name().to_string());
        std::thread::spawn(move || {
            let mut n = 0;
            if let Some(out) = out {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        n += 1;
                        if notices && needs_you(&v) {
                            // Si en un par de segundos la ventana no lo ha
                            // leído es que está tapada: se avisa desde aquí.
                            let (seen, told, who) = (seen.clone(), told.clone(), who.clone());
                            std::thread::spawn(move || {
                                std::thread::sleep(Duration::from_secs(2));
                                if seen.load(std::sync::atomic::Ordering::Relaxed) < n && !told.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                    crate::tasks::notify("Cid", &tr(&format!("{who} te espera")));
                                }
                            });
                        }
                        if tx.send(Ev::Json(v)).is_err() {
                            break;
                        }
                        c2.request_repaint();
                    }
                }
            }
            // Sin quedarse con el cerrojo mientras espera: si la CLI siguiera
            // viva, pararla (que lo coge) dejaba la ventana esperando.
            let code = loop {
                let st = match waiter.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    Some(c) => c.try_wait(),
                    None => break None,
                };
                match st {
                    Ok(Some(s)) => break exit_code(s),
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(_) => break None,
                }
            };
            std::thread::sleep(Duration::from_millis(30));
            let _ = tx.send(Ev::Done(code, errbuf.lock().unwrap().clone()));
            c2.request_repaint();
        });
        let a = &mut self.agent;
        a.rx = Some(rx);
        let next = proto == Proto::Claude && self.settings.agent_next_prompt;
        a.proc = Some(Proc { child: shared, stdin, key: key.clone(), proto, next });
        match proto {
            Proto::Acp => a.acp_begin(self.root.clone(), key),
            Proto::Codex => a.codex_begin(self.root.clone(), key),
            // Con este mensaje y no con una opción al lanzarla: una CLI que no
            // lo conozca lo pasa por alto en lugar de no arrancar.
            Proto::Claude if next => {
                a.write_line(&json!({"type": "control_request", "request_id": "cid-init", "request": {"subtype": "initialize", "promptSuggestions": true}}));
            }
            Proto::Claude => {}
        }
        true
    }

    /// El mensaje que propone Claude, si toca enseñarlo: con la caja vacía y
    /// sin nada en marcha.
    fn shown_next_prompt(&self) -> Option<&str> {
        let a = &self.agent;
        let free = self.settings.agent_next_prompt && a.is_claude() && !a.running && a.input.is_empty() && a.editing.is_none();
        a.next_prompt.as_deref().filter(|_| free)
    }

    /// Lo pone en la caja, para mandarlo o cambiarlo antes.
    fn accept_next_prompt(&mut self) {
        let a = &mut self.agent;
        if let Some(s) = a.next_prompt.take() {
            // Que un «/» o una «@» del texto no abra el menú.
            a.comp_closed = Some(s.clone());
            a.input = s;
            a.caret_end = true;
        }
    }

    /// Manda un mensaje a la CLI (lanzándola si hace falta) y va leyendo lo
    /// que contesta.
    pub fn send_to_agent(&mut self, ctx: &egui::Context) {
        let mut text = self.agent.input.trim().to_string();
        let cli = self.agent.is_cli();
        // «/btw …»: al chat paralelo, sin parar ni tocar la conversación (con Claude).
        if cli && !self.agent.auto {
            if let Some(q) = btw_question(&text).filter(|_| self.agent.is_claude()) {
                self.agent.input.clear();
                self.remember_prompt(&text);
                self.ask_side(q, ctx);
                return;
            }
            // Las órdenes de Cid («/clear», «/model»…) y «!orden».
            if self.agent_local_command(&text, ctx) {
                self.remember_prompt(&text);
                self.agent.input.clear();
                return;
            }
        }
        let auto = self.agent.auto;
        if !text.is_empty() && !auto {
            self.remember_prompt(&text);
        }
        // Un mensaje editado: la conversación sigue desde antes del original.
        if let Some(i) = self.agent.editing.take() {
            let keep = std::mem::take(&mut self.agent.input);
            if !self.cut_for_edit(i) {
                self.agent.input = keep;
                return;
            }
            self.agent.input = keep;
        }
        // Con los agentes de programar se puede escribir mientras trabajan
        // (Claude lo añade al turno; a los demás se les manda al acabarlo);
        // los de agentes.json contestan de una vez.
        let busy = self.agent.running;
        if (text.is_empty() && self.agent.attached.is_empty() && self.agent.pasted.is_empty() && self.agent.snippets.is_empty()) || (busy && !cli) {
            return;
        }
        self.agent.input.clear();
        self.agent.next_prompt = None;
        let snippets = std::mem::take(&mut self.agent.snippets);
        if let Some(def) = self.agent.other().cloned() {
            if text.is_empty() && snippets.is_empty() {
                return;
            }
            // Los demás agentes solo leen texto: el código va en la pregunta.
            for s in &snippets {
                text = format!("{text}\n\n{}", s.context());
            }
            self.send_to_other(ctx, def, text.trim().to_string());
            return;
        }
        let attached = std::mem::take(&mut self.agent.attached);
        let pasted = std::mem::take(&mut self.agent.pasted);
        let draft = Draft { text: text.clone(), attached: attached.clone(), snippets: snippets.clone(), pasted: pasted.clone() };
        if text.is_empty() {
            text = if !snippets.is_empty() {
                tr("Mira este código.").into_owned()
            } else if attached.is_empty() {
                tr("Mira esta imagen.").into_owned()
            } else {
                tr("Mira estos ficheros.").into_owned()
            };
        }
        // El contexto: el fichero activo y lo elegido, y los ficheros adjuntos.
        // Va todo en el primer párrafo (ver `strip_context`).
        let mut context: Vec<String> = Vec::new();
        context.extend(self.save_for_agent());
        if !busy && !auto {
            context.extend(self.idea_start());
        }
        // La guía del proyecto, antes que nada en cada conversación.
        let first = !self.agent.msgs.iter().any(|m| m.role == Role::User);
        if first {
            context.extend(crate::guide::context(&self.root));
            context.extend(self.plan_context());
        }
        // Y con qué cuenta en este equipo.
        context.extend(self.kit_context(first));
        if !auto && self.agent.msgs.iter().any(|m| m.role == Role::User) {
            self.memo_look(&text);
        }
        if self.settings.agent_context {
            if let Some(d) = self.doc().filter(|d| !d.is_media() && !d.temp) {
                if let Some(p) = &d.path {
                    let rel = p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned();
                    let line = d.buf.line_of(d.caret.min(d.buf.len_chars())) + 1;
                    let sel = d.selection().map(|(a, b)| format!("; selección: líneas {}-{}", d.buf.line_of(a) + 1, d.buf.line_of(b) + 1)).unwrap_or_default();
                    context.push(format!("Fichero abierto en el editor: {rel}, línea {line}{sel}."));
                    if let Some(dc) = self.diags_context(&rel) {
                        context.push(dc);
                    }
                    // Lo elegido va entero (como en VS Code), si no es enorme y no va ya en un trozo.
                    if let Some((a, b)) = d.selection() {
                        let (la, lb) = (d.buf.line_of(a) + 1, d.buf.line_of(b) + 1);
                        if lb - la < 300 && b - a < 30_000 && !snippets.iter().any(|s| s.rel == rel && s.lines == (la, lb)) {
                            let lang = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                            context.push(Snip { label: String::new(), rel: rel.clone(), lines: (la, lb), lang, text: d.buf.slice(a, b) }.context());
                        }
                    }
                }
            }
        }
        for s in &snippets {
            context.push(s.context());
        }
        if let Some(n) = self.agent.note_next.take() {
            context.push(n);
        }
        let mut shown = text.clone();
        if !snippets.is_empty() {
            let names: Vec<&str> = snippets.iter().map(|s| s.label.as_str()).collect();
            shown = format!("{shown}\n[{}]", names.join(", "));
        }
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
        // El contexto va en su propio bloque (que el historial no enseña) y
        // la pregunta en otro: así el código puede llevar líneas en blanco.
        let ctx_block = (!context.is_empty()).then(|| format!("[Cid] {}", context.join("\n")));
        let uuid = new_uuid();
        if busy && self.agent.proc.is_some() {
            // Va a la cola hasta que Claude lo coja (ver `isReplay`).
            self.agent.queued.push((uuid.clone(), shown));
            self.agent.drafts.insert(uuid.clone(), draft);
        } else {
            if !auto {
                self.turn_close();
            }
            self.agent.msgs.push(Msg { role: Role::User, text: shown, streaming: false });
            self.agent.sent_drafts.insert(self.agent.msgs.len() - 1, draft.clone());
            self.checkpoint_take(ctx);
            self.turn_begin();
        }
        // La CLI sigue viva de un mensaje al siguiente; si han cambiado el
        // modelo, los permisos o el programa, se vuelve a lanzar (y retoma
        // la conversación).
        let key = self.agent_key();
        let next = self.settings.agent_next_prompt;
        if !busy && self.agent.proc.as_ref().is_some_and(|p| p.key != key || (p.proto == Proto::Claude && p.next != next)) {
            self.agent.kill();
        }
        if self.agent.proc.is_none() && !self.start_agent(&key, ctx) {
            return;
        }
        let a = &mut self.agent;
        if a.is_acp() || a.is_codex() {
            let ok = if a.is_codex() {
                // Las imágenes, como `data:` (Codex las admite así).
                let mut input: Vec<Value> = pasted.iter().map(|(_, mime, bytes)| json!({"type": "image", "url": format!("data:{mime};base64,{}", b64(bytes))})).collect();
                if let Some(c) = ctx_block {
                    input.push(json!({"type": "text", "text": c}));
                }
                input.push(json!({"type": "text", "text": text}));
                a.codex_prompt(uuid, input)
            } else {
                let mut blocks: Vec<Value> = pasted.iter().map(|(_, mime, bytes)| json!({"type": "image", "mimeType": mime, "data": b64(bytes)})).collect();
                if let Some(c) = ctx_block {
                    blocks.push(json!({"type": "text", "text": c}));
                }
                blocks.push(json!({"type": "text", "text": text}));
                a.acp_prompt(uuid, blocks)
            };
            if !ok {
                a.kill();
                let e = tr(&format!("No se pudo hablar con {}", a.name())).into_owned();
                a.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
                return;
            }
            if !busy {
                a.running = true;
                a.turn_done = false;
                a.got_delta = false;
                a.turn_t0 = Some(Instant::now());
                a.activity.clear();
            }
            return;
        }
        let content = if pasted.is_empty() && ctx_block.is_none() {
            json!(text)
        } else {
            let mut blocks: Vec<Value> = pasted.iter().map(|(_, mime, bytes)| json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": b64(bytes)}})).collect();
            if let Some(c) = ctx_block {
                blocks.push(json!({"type": "text", "text": c}));
            }
            blocks.push(json!({"type": "text", "text": text}));
            Value::Array(blocks)
        };
        let line = json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": content}});
        // Trabajando: se le da al acabar el turno (hasta entonces se puede
        // editar o quitar), o antes con «Mandárselo ya».
        if busy {
            a.held.push((uuid, line));
            return;
        }
        if !a.write_line(&line) {
            a.kill();
            a.msgs.push(Msg { role: Role::Error, text: tr("No se pudo hablar con Claude Code").into_owned(), streaming: false });
            return;
        }
        if busy {
            return;
        }
        a.running = true;
        a.turn_done = false;
        a.got_delta = false;
        a.turn_t0 = Some(Instant::now());
        a.activity.clear();
    }

    /// Con qué se lanza la CLI: si cambia (salvo el modo, que se le dice en
    /// marcha), se vuelve a lanzar retomando la conversación.
    pub(crate) fn agent_key(&self) -> Key {
        let st = &self.settings;
        let (model, cli) = match self.agent.cur.as_str() {
            COPILOT_ID => (st.copilot_model.trim(), st.copilot_cli.trim()),
            OPENCODE_ID => (st.opencode_model.trim(), st.opencode_cli.trim()),
            CODEX_ID => (st.codex_model.trim(), st.codex_cli.trim()),
            ANTIGRAVITY_ID => (st.antigravity_model.trim(), st.antigravity_cli.trim()),
            GEMINI_ID => (st.gemini_model.trim(), st.gemini_cli.trim()),
            _ => (st.agent_model.as_str(), st.agent_cli.trim()),
        };
        (model.to_string(), st.agent_permission.clone(), cli.to_string(), st.agent_effort.clone())
    }

    /// El modelo elegido en Ajustes para el agente de ahora (vacío: el suyo).
    pub(crate) fn agent_model_mut(&mut self) -> &mut String {
        match self.agent.cur.as_str() {
            COPILOT_ID => &mut self.settings.copilot_model,
            OPENCODE_ID => &mut self.settings.opencode_model,
            CODEX_ID => &mut self.settings.codex_model,
            ANTIGRAVITY_ID => &mut self.settings.antigravity_model,
            GEMINI_ID => &mut self.settings.gemini_model,
            _ => &mut self.settings.agent_model,
        }
    }

    /// Cambia el modo de permisos: a la CLI en marcha se le dice sin pararla.
    pub fn set_agent_mode(&mut self, mode: &str) {
        if self.settings.agent_permission != mode {
            self.settings.agent_permission = mode.to_string();
            self.settings.save();
        }
        let a = &mut self.agent;
        a.mode_live = None;
        if a.acp_live() || a.codex_live() {
            if a.acp_live() {
                a.acp_set_mode(mode);
            } else {
                a.codex_set_mode(mode);
            }
            if let Some(p) = &mut a.proc {
                p.key.1 = mode.to_string();
            }
            return;
        }
        if a.proc.as_ref().is_some_and(|p| p.key.1 != mode) {
            a.ctx_n += 1;
            let id = format!("cid-mode-{}", a.ctx_n);
            if a.write_line(&json!({"type": "control_request", "request_id": id, "request": {"subtype": "set_permission_mode", "mode": mode}})) {
                if let Some(p) = &mut a.proc {
                    p.key.1 = mode.to_string();
                }
            }
        }
    }

    /// El modo en que se ha puesto la CLI sola (al aprobar un plan) pasa a Ajustes.
    fn sync_agent_mode(&mut self) {
        let Some(m) = self.agent.mode_live.take() else { return };
        if !["default", "acceptEdits", "plan", "bypassPermissions"].contains(&m.as_str()) {
            return;
        }
        if let Some(p) = &mut self.agent.proc {
            p.key.1 = m.clone();
        }
        if self.settings.agent_permission != m {
            self.settings.agent_permission = m;
            self.settings.save();
        }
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
        let claude = self.agent.is_claude();
        // Los agentes de programar: con modelo, modos, esfuerzo, órdenes «/» y tareas.
        let cli = self.agent.is_cli();
        let color = self.agent.color();
        // El nombre del agente: se pulsa para elegir otro. Los tres botones
        // de la derecha (y, con Claude, el del modelo) ocupan su sitio.
        let buttons_x = head.right() - 8.0 - if claude { 5.0 } else { 3.0 } * (bw + 4.0);
        let name_room = (buttons_x - head.left() - 36.0 - 22.0 - if cli { 90.0 } else { 0.0 }).max(40.0);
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
        pick.on_hover_text(tr("Elegir el agente (Claude, GitHub Copilot, OpenCode, Codex, Gemini o los de agentes.json)"));
        if cli {
            let chosen = self.agent_model_mut().clone();
            let known = self.agent.cli_models();
            let model = if chosen.is_empty() {
                let seen = &self.agent.model_seen;
                if seen.is_empty() { tr("modelo por defecto").into_owned() } else { known.iter().find(|m| m.0 == *seen && !m.1.is_empty()).map(|m| m.1.clone()).unwrap_or_else(|| seen.clone()) }
            } else {
                known.iter().find(|m| m.0 == chosen && !m.1.is_empty()).map(|m| m.1.clone()).unwrap_or_else(|| chosen.clone())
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
        // El mapa de los agentes (con Claude): el árbol y los ficheros que tocan.
        if claude {
            x -= bw + 4.0;
            let mb = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
            let mr = crate::widgets::icon_button(ui, mb, Id::unique("agent-map"), crate::widgets::Icon::Outline, lk, self.agent.map_view, true);
            if mr.clicked() {
                self.agent.map_view = !self.agent.map_view;
                self.agent.history_view = false;
            }
            mr.on_hover_text(tr("Mapa de los agentes: subagentes y ficheros que tocan"));
            x -= bw + 4.0;
            let sb = Rect::from_min_size(pos2(x, head.center().y - bw * 0.5), vec2(bw, bw));
            let sr = crate::widgets::icon_button(ui, sb, Id::unique("agent-side"), crate::widgets::Icon::Split, lk, self.agent.side.open, true);
            if sr.clicked() {
                self.toggle_side_chat();
            }
            sr.on_hover_text(tr("Chat paralelo (/btw): preguntar sin parar el principal"));
        }
        p.hline(rect.x_range(), head.bottom(), egui::Stroke::new(1.0, t.border));
        let mut body = Rect::from_min_max(pos2(rect.left() + 1.0, head.bottom() + 1.0), rect.max);
        // Si falta el programa o la sesión, se dice aquí con su arreglo.
        if claude {
            self.claude_poll(ui.ctx());
            body = self.claude_banner(ui, body, lk);
        }

        if self.agent.history_view {
            self.agent.keys &= self.agent.side.keys;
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
        // Dentro de la caja, abajo, su barra (como en VS Code): adjuntar, el
        // fichero que se le da y enviar / parar. Debajo, con los agentes de
        // programar, otra fila (modo, esfuerzo y contexto usado).
        let tb = (s * 1.9).round();
        let foot = if cli { (s * 1.7).round() + 8.0 } else { 6.0 };
        let input_h = (self.agent.input_h + pad * 2.0 + tb).clamp(min_h, max_h).min((body.height() - foot - 80.0).max(s * 3.0)).round();
        let input = Rect::from_min_max(pos2(body.left() + 10.0, body.bottom() - input_h - foot), pos2(body.right() - 10.0, body.bottom() - foot));
        // Encima, los ficheros adjuntos (soltados en el panel).
        let chips_h = if self.agent.attached.is_empty() && self.agent.pasted.is_empty() && self.agent.snippets.is_empty() && self.agent.changes.is_empty() { 0.0 } else { (s * 2.1).round() };
        // Editando un mensaje ya mandado: un aviso justo encima de la caja.
        let edit_h = if self.agent.editing.is_some() { (s * 2.0).round() } else { 0.0 };
        let banner = Rect::from_min_max(pos2(input.left(), input.top() - edit_h), pos2(input.right(), input.top() - 4.0));
        let chips = Rect::from_min_max(pos2(input.left(), input.top() - edit_h - chips_h), pos2(input.right(), input.top() - edit_h - 4.0));
        // Y encima de ellos, la lista de tareas de Claude.
        let todos_h = if cli { self.todos_height(s).min((body.height() - foot - input_h - chips_h - 120.0).max(0.0)) } else { 0.0 };
        let todos = Rect::from_min_max(pos2(input.left(), chips.top() - if todos_h > 0.0 { todos_h + 6.0 } else { 0.0 }), pos2(input.right(), chips.top() - if todos_h > 0.0 { 6.0 } else { 0.0 }));
        let list = Rect::from_min_max(body.min, pos2(body.right(), todos.top() - 8.0));
        if self.agent.map_view && claude {
            let root = self.root.clone();
            if let Some(f) = crate::agentmap::map_ui(&mut self.agent.map, ui, list, &t, s, lk.radius, color, &root) {
                self.actions.push(Action::OpenPath(f));
            }
        } else {
            self.agent_messages(ui, list, lk);
        }
        if todos_h > (s * 1.55).round() {
            self.agent_todos(ui, todos, lk);
        }
        if chips_h > 0.0 {
            self.agent_chips(ui, chips, lk);
        }
        if let Some(i) = self.agent.editing {
            let font = ui_font(s * 0.88);
            p.rect_filled(banner, lk.radius, mix(t.surface, t.accent, 0.12));
            let ir = Rect::from_center_size(pos2(banner.left() + 12.0, banner.center().y), vec2(s * 0.9, s * 0.9));
            crate::widgets::draw_icon(&p, ir, crate::widgets::Icon::Edit, t.accent, t.accent);
            let cancel = tr("Cancelar");
            let cw = text_w(&p, &cancel, font.clone()) + 12.0;
            let cr = Rect::from_min_max(pos2(banner.right() - cw - 4.0, banner.top()), pos2(banner.right() - 4.0, banner.bottom()));
            let c = ui.interact(cr, Id::unique("agent-edit-cancel"), egui::Sense::click());
            p.text(cr.center(), Align2::CENTER_CENTER, &cancel, font.clone(), if c.hovered() { t.fg } else { t.accent });
            let mut right = cr.left() - 8.0;
            let has_changes = self.agent.changes.iter().any(|c| c.turn >= i);
            if has_changes {
                let label = tr("Deshacer sus cambios");
                let w = text_w(&p, &label, font.clone()) + s * 1.6 + 8.0;
                if right - w > banner.left() + 120.0 {
                    let mut on = self.agent.edit_undo;
                    let (ch, _) = checkbox(ui, pos2(right - w, banner.top()), banner.height(), Id::unique("agent-edit-undo"), &label, &mut on, lk);
                    if ch {
                        self.agent.edit_undo = on;
                    }
                    right -= w + 8.0;
                }
            }
            let msg = crate::widgets::elide(&p, &tr("Editando un mensaje"), font.clone(), right - ir.right() - 8.0);
            let mr = p.text(pos2(ir.right() + 6.0, banner.center().y), Align2::LEFT_CENTER, msg, font, t.fg);
            ui.interact(mr, Id::unique("agent-edit-note"), egui::Sense::hover()).on_hover_text(tr("Editando: al mandarlo, la conversación sigue desde antes de ese mensaje"));
            if c.clicked() {
                let a = &mut self.agent;
                a.editing = None;
                a.input.clear();
                a.attached.clear();
                a.snippets.clear();
                a.pasted.clear();
            }
        }
        let id = Id::unique("agent-input");
        let has_focus = ui.memory(|m| m.has_focus(id));
        // El fondo de la caja; un clic en cualquier parte lleva el teclado al texto.
        if ui.interact(input, Id::unique("agent-input-box"), egui::Sense::click()).clicked() {
            self.agent.focus_input = true;
        }
        p.rect_filled(input, lk.radius, t.raised);
        p.rect_stroke(input, lk.radius, egui::Stroke::new(1.0, if has_focus { t.accent } else { t.border }), egui::StrokeKind::Inside);
        let inner = Rect::from_min_max(input.min + vec2(pad, pad), pos2(input.right() - pad, input.bottom() - tb - 4.0));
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
            if !self.clips.replaying && (img_ev || paste_key) && self.paste_image_to_agent(img_ev) {
                child.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::PasteImage(_))));
            }
        }
        // Con Claude: el menú de «/» y «@», lo escrito antes (↑/↓), el modo
        // (Shift+Tab) y parar (Esc). Las teclas se cogen antes que la caja.
        use crate::agentbox::take_key;
        let ectx = ui.ctx().clone();
        let comp = if has_focus && cli {
            let cur = crate::agentbox::cursor_of(&ectx, id, &self.agent.input);
            self.agent_completion(cur)
        } else {
            None
        };
        let mut pick: Option<(usize, bool)> = None;
        if has_focus && cli && take_key(&child, egui::Key::Tab, true) {
            self.cycle_agent_mode();
        }
        if let Some(c) = &comp {
            let n = c.items.len();
            let sel = self.agent.comp_sel.min(n - 1);
            if take_key(&child, egui::Key::ArrowDown, false) {
                self.agent.comp_sel = (sel + 1) % n;
            } else if take_key(&child, egui::Key::ArrowUp, false) {
                self.agent.comp_sel = (sel + n - 1) % n;
            } else if take_key(&child, egui::Key::Tab, false) {
                pick = Some((sel, false));
            } else if take_key(&child, egui::Key::Enter, false) {
                pick = Some((sel, true));
            } else if take_key(&child, egui::Key::Escape, false) {
                self.agent.comp_closed = Some(self.agent.input.clone());
            }
        } else if has_focus && cli {
            // Sin menú, Tab pone lo que propone Claude (→ también) o no hace
            // nada (no mete un tabulador); Esc lo quita.
            let tab = take_key(&child, egui::Key::Tab, false);
            if self.shown_next_prompt().is_some() {
                if tab || take_key(&child, egui::Key::ArrowRight, false) {
                    self.accept_next_prompt();
                } else if take_key(&child, egui::Key::Escape, false) {
                    self.agent.next_prompt = None;
                }
            }
            let browsing = self.agent.hist_i.is_some();
            if (self.agent.input.trim().is_empty() || browsing) && child.input(|i| i.key_pressed(egui::Key::ArrowUp) && i.modifiers.is_none()) && self.prompt_history(true, &ectx, id) {
                take_key(&child, egui::Key::ArrowUp, false);
            } else if browsing && child.input(|i| i.key_pressed(egui::Key::ArrowDown) && i.modifiers.is_none()) && self.prompt_history(false, &ectx, id) {
                take_key(&child, egui::Key::ArrowDown, false);
            }
            if self.agent.running && take_key(&child, egui::Key::Escape, false) {
                self.stop_agent();
            }
        }
        if let Some(k) = comp.as_ref().and_then(|c| self.completion_ui(ui, input, c, lk)) {
            pick = Some((k, true));
        }
        // Enter envía; con Shift, otra línea (eso lo hace la caja).
        let send = has_focus && pick.is_none() && take_key(&child, egui::Key::Enter, false);
        if let (Some((k, run)), Some(c)) = (pick, &comp) {
            self.apply_completion(c, k, run, &ectx, id);
            self.agent.focus_input = true;
        }
        let next = self.shown_next_prompt().map(|s| format!("{s}   [Tab]"));
        let proposing = next.is_some();
        let hint = match (self.agent.other().map(|d| d.nombre.clone()), self.agent.running) {
            (None, true) if !claude => tr("Añade o aclara algo mientras trabaja (Enter): va en cuanto acabe"),
            (None, false) if !claude => tr(&format!("Pregunta o pide algo a {}: / órdenes, @ ficheros, ! una orden (Enter envía, Shift+Enter: otra línea)", self.agent.name())).into_owned().into(),
            (None, true) => tr("Añade o aclara algo mientras trabaja (Enter), o /btw para el chat paralelo"),
            (None, false) => tr("Pregunta o pide algo a Claude: / órdenes, @ ficheros, ! una orden (Enter envía, Shift+Enter: otra línea)"),
            (Some(n), true) => tr(&format!("{n} está buscando…")).into_owned().into(),
            (Some(n), false) => tr(&format!("Pregunta a {n} (Enter envía, Shift+Enter: otra línea)")).into_owned().into(),
        };
        let hint = next.map(std::borrow::Cow::Owned).unwrap_or(hint);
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
                    // Con Claude, Tab es del menú y Shift+Tab del modo: no pasa al siguiente control.
                    .lock_focus(cli)
                    .frame(egui::Frame::new()),
            )
        });
        let (response, text_h) = (out.inner, out.content_size.y);
        crate::widgets::text_edit_context_menu(response, id, text);
        // Con el menú abierto, una propuesta o Claude trabajando, Esc es de aquí
        // (cierra el menú, la quita o le para): que egui no le quite el teclado a la caja.
        if has_focus && cli && (comp.is_some() || proposing || self.agent.running) {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        }
        // Lo que mide el texto: con eso se da el alto a la caja en el próximo fotograma.
        if (text_h - self.agent.input_h).abs() > 0.5 {
            self.agent.input_h = text_h;
            ui.ctx().request_repaint();
        }
        if self.agent.focus_input {
            self.agent.focus_input = false;
            ui.memory_mut(|m| m.request_focus(id));
        }
        if std::mem::take(&mut self.agent.caret_end) {
            crate::agentbox::set_cursor(&ectx, id, self.agent.input.chars().count());
        }
        if send {
            let ctx = ui.ctx().clone();
            self.send_to_agent(&ctx);
        }
        if cli {
            let row2 = Rect::from_min_max(pos2(body.left() + 10.0, input.bottom() + 4.0), pos2(body.right() - 10.0, body.bottom() - 4.0));
            self.agent_status_row(ui, row2, lk);
        }
        // La barra de la caja.
        let bar = Rect::from_min_max(pos2(input.left() + 4.0, input.bottom() - tb - 3.0), pos2(input.right() - 4.0, input.bottom() - 3.0));
        let ib = bar.height();
        let small = ui_font(s * 0.88);
        // Adjuntar ficheros (también se sueltan en el panel o se escriben con @).
        let ar = Rect::from_min_size(bar.min, vec2(ib, ib));
        let attach = crate::widgets::icon_button(ui, ar, Id::unique("agent-attach"), crate::widgets::Icon::Attach, lk, false, true);
        if attach.clicked() {
            self.open_file_dialog(crate::dialogs::FileMode::AgentAttach);
        }
        attach.on_hover_text(tr(if cli { "Adjuntar ficheros (también se pueden soltar aquí o escribir @)" } else { "Adjuntar ficheros (también se pueden soltar aquí)" }));
        // Enviar (la flecha) o parar (el cuadrado), a la derecha.
        let can_send = !self.agent.input.trim().is_empty() || !self.agent.attached.is_empty() || !self.agent.pasted.is_empty() || !self.agent.snippets.is_empty();
        let round = |ui: &mut Ui, r: Rect, id: &str, icon: crate::widgets::Icon, on: bool, fill: Color32| {
            let resp = ui.interact(r, Id::unique(id), if on { egui::Sense::click() } else { egui::Sense::hover() });
            let bg = if !on { mix(t.raised, t.border, 0.5) } else if resp.hovered() { mix(fill, t.fg, 0.15) } else { fill };
            p.rect_filled(r.shrink(1.0), lk.radius.min(r.height() * 0.5), bg);
            let fg = if on { t.bg } else { t.muted };
            let side = (r.height() * 0.5).round();
            crate::widgets::draw_icon(&p, Rect::from_center_size(r.center(), vec2(side, side)), icon, fg, fg);
            if on && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            resp
        };
        let mut right = bar.right();
        let sr = Rect::from_min_size(pos2(right - ib, bar.top()), vec2(ib, ib));
        if self.agent.running {
            // Con los agentes de programar, lo escrito se le manda sin
            // pararlo: la flecha sigue en su sitio y parar va a su izquierda.
            if cli && can_send {
                if round(ui, sr, "agent-send-more", crate::widgets::Icon::Up, true, color).on_hover_text(tr("Enviar sin pararlo (Enter)")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.send_to_agent(&ctx);
                }
                right -= ib + 4.0;
            }
            let pr = Rect::from_min_size(pos2(right - ib, bar.top()), vec2(ib, ib));
            if round(ui, pr, "agent-stop", crate::widgets::Icon::Stop, true, t.fg).on_hover_text(tr("Parar (Esc)")).clicked() {
                self.stop_agent();
            }
            right -= ib + 4.0;
        } else {
            let r = round(ui, sr, "agent-send", crate::widgets::Icon::Up, can_send, color);
            let r = if can_send { r.on_hover_text(tr("Enviar (Enter)")) } else { r };
            if r.clicked() {
                let ctx = ui.ctx().clone();
                self.send_to_agent(&ctx);
            }
            right -= ib + 4.0;
        }
        // El coste, junto a enviar.
        if self.agent.cost > 0.0 {
            let cost = if claude { format!("${:.3}", self.agent.cost) } else { self.euros(self.agent.cost) };
            let cr = p.text(pos2(right - 4.0, bar.center().y), Align2::RIGHT_CENTER, cost, small.clone(), t.muted);
            ui.interact(cr, Id::unique("agent-cost"), egui::Sense::hover()).on_hover_text(tr("Coste estimado de la conversación"));
            right = cr.left() - 6.0;
        }
        // El fichero (o lo elegido en él) que se le da: se pulsa para darlo o no.
        let on = self.settings.agent_context;
        let ctx_label = if !cli {
            if self.doc().and_then(|d| d.selection()).is_some() { tr("La selección").into_owned() } else { tr("Sin selección").into_owned() }
        } else {
            match self.doc().and_then(|d| d.path.as_ref()).map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()) {
                Some(n) => n,
                None => tr("Sin fichero").into_owned(),
            }
        };
        let iw = (s * 0.95).round();
        let room = right - ar.right() - 4.0 - iw - 22.0;
        // Sin fichero abierto no hay nada que darle: no se enseña.
        let nothing = cli && self.doc().and_then(|d| d.path.as_ref()).is_none();
        if room > 30.0 && !nothing {
            let label = crate::widgets::elide(&p, &ctx_label, small.clone(), room);
            let w = text_w(&p, &label, small.clone()) + iw + 18.0;
            let cr = Rect::from_min_size(pos2(ar.right() + 4.0, bar.top() + 2.0), vec2(w, ib - 4.0));
            let c = ui.interact(cr, Id::unique("agent-ctx"), egui::Sense::click());
            let col = if on { t.fg } else { t.muted };
            p.rect_stroke(cr, lk.radius.min(cr.height() * 0.5), egui::Stroke::new(1.0, if c.hovered() { t.muted } else { t.border }), egui::StrokeKind::Inside);
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(cr.left() + 7.0 + iw * 0.5, cr.center().y), vec2(iw, iw)), if on { crate::widgets::Icon::File } else { crate::widgets::Icon::Eye }, col, col);
            let tr_ = p.text(pos2(cr.left() + iw + 11.0, cr.center().y), Align2::LEFT_CENTER, &label, small.clone(), col);
            if !on {
                p.hline(tr_.x_range(), tr_.center().y, egui::Stroke::new(1.0, t.muted));
            }
            if c.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let tip = match (cli, on) {
                (true, true) => "Se le dice el fichero abierto y lo elegido en él. Pulsa para no decírselo",
                (true, false) => "No se le dice el fichero abierto. Pulsa para decírselo",
                (false, true) => "Se le da lo elegido en el fichero abierto. Pulsa para no dárselo",
                (false, false) => "No se le da lo elegido en el fichero. Pulsa para dárselo",
            };
            if c.on_hover_text(tr(tip)).clicked() {
                self.settings.agent_context = !on;
                self.settings.save();
            }
        }
    }

    /// Los ficheros adjuntos, en fila encima de la caja; cada uno con su aspa.
    fn agent_chips(&mut self, ui: &mut Ui, row: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(row);
        let font = ui_font(s);
        let mut x = row.left();
        let mut remove = None;
        // Lo que Claude ha cambiado en la conversación: un menú con cada fichero.
        if !self.agent.changes.is_empty() {
            let mut paths: Vec<&PathBuf> = self.agent.changes.iter().map(|c| &c.path).collect();
            paths.sort();
            paths.dedup();
            let label = if paths.len() == 1 { tr("1 fichero cambiado").into_owned() } else { tr(&format!("{} ficheros cambiados", paths.len())).into_owned() };
            let w = text_w(&p, &label, font.clone()) + 34.0;
            let r = Rect::from_min_size(pos2(x, row.top()), vec2(w, row.height()));
            let c = ui.interact(r, Id::unique("agent-changes"), egui::Sense::click());
            p.rect_filled(r, lk.radius.min(r.height() * 0.5), if c.hovered() { alpha(t.green, 0.32) } else { alpha(t.green, 0.2) });
            p.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &label, font.clone(), t.fg);
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), vec2(8.0, 8.0)), crate::widgets::Icon::ChevronDown, t.fg, t.fg);
            if c.clicked() {
                self.agent_changes_menu(r.left_bottom() + vec2(0.0, 2.0));
            }
            c.on_hover_text(tr("Ver o deshacer lo que el agente ha cambiado en esta conversación"));
            x += w + 6.0;
        }
        let ns = self.agent.snippets.len();
        let na = ns + self.agent.attached.len();
        let n = na + self.agent.pasted.len();
        for i in 0..n {
            let (name, full) = if i < ns {
                let sn = &self.agent.snippets[i];
                let first: String = sn.text.lines().take(12).collect::<Vec<_>>().join("\n");
                (sn.label.clone(), first)
            } else if i < na {
                let path = &self.agent.attached[i - ns];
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
            p.rect_filled(r, lk.radius.min(r.height() * 0.5), alpha(self.agent.color(), 0.18));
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
            if i < ns {
                self.agent.snippets.remove(i);
            } else if i < na {
                self.agent.attached.remove(i - ns);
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
        child.visuals_mut().hyperlink_color = t.blue;
        // Lo de la conversación se elige con el ratón aquí (de un mensaje a
        // otro, con su menú), no con la selección de etiquetas de egui.
        child.style_mut().interaction.selectable_labels = false;
        let color = self.agent.color();
        if self.agent.msgs.is_empty() && self.agent.queued.is_empty() {
            self.agent.sel.clear();
            let c = list.center();
            let p = ui.painter_at(list);
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(c.x, c.y - 40.0), vec2(48.0, 48.0)), self.agent.icon(), color, color);
            let idea = self.idea_ready();
            let area = Rect::from_min_max(pos2(list.left() + 14.0, c.y - 4.0), list.max - vec2(14.0, 4.0));
            match self.agent.other() {
                None if idea => self.idea_ui(ui, area, lk),
                None if self.plan.next().is_some() => {
                    if let Some(act) = crate::plan::welcome(&self.plan, ui, area, lk) {
                        let ctx = ui.ctx().clone();
                        self.plan_act(act, &ctx);
                    }
                }
                None => {
                    p.text(pos2(c.x, c.y + 10.0), Align2::CENTER_CENTER, tr("¿En qué te ayudo?"), ui_bold(s * 1.1), t.fg);
                    p.text(pos2(c.x, c.y + 34.0), Align2::CENTER_CENTER, tr("Trabaja en la carpeta del proyecto"), ui_font(s * 0.9), t.muted);
                    // Unas ideas para empezar (como en VS Code): llenan la caja.
                    let has_file = self.doc().is_some_and(|d| d.path.is_some());
                    let ideas: Vec<&str> = if has_file {
                        vec!["Explica el fichero abierto", "Busca fallos en el fichero abierto", "Escribe pruebas para el fichero abierto", "Resume qué hace este proyecto"]
                    } else {
                        vec!["Resume qué hace este proyecto"]
                    };
                    let font = ui_font(s * 0.9);
                    let h = (s * 2.0).round();
                    let mut y = c.y + 60.0;
                    let mut pick = None;
                    for idea in ideas {
                        let label = tr(idea);
                        let w = (text_w(&p, &label, font.clone()) + 24.0).min(list.width() - 24.0);
                        let r = Rect::from_center_size(pos2(c.x, y + h * 0.5), vec2(w, h));
                        if r.bottom() > list.bottom() - 4.0 {
                            break;
                        }
                        let resp = ui.interact(r, Id::unique(("agent-idea", idea)), egui::Sense::click());
                        p.rect_filled(r, lk.radius.min(h * 0.5), if resp.hovered() { t.raised } else { mix(t.surface, t.raised, 0.5) });
                        p.rect_stroke(r, lk.radius.min(h * 0.5), egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                        let shown = crate::widgets::elide(&p, &label, font.clone(), w - 16.0);
                        p.text(r.center(), Align2::CENTER_CENTER, shown, font.clone(), if resp.hovered() { t.fg } else { t.muted });
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            pick = Some(label.into_owned());
                        }
                        y += h + 6.0;
                    }
                    if let Some(text) = pick {
                        self.agent.input = text;
                        self.agent.focus_input = true;
                        self.agent.caret_end = true;
                    }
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
        // Lo que está haciendo y cuánto lleva en este turno.
        let waiting = match (self.agent.started, self.agent.turn_t0) {
            (Some(t0), _) if self.agent.other().is_some() => format!("{} {} s", tr("Consultando…"), t0.elapsed().as_secs()),
            (_, Some(t0)) => {
                let doing = if self.agent.activity.is_empty() { tr("Pensando…").into_owned() } else { format!("{}…", self.agent.activity.replace(&format!("{}/", self.root.display()), "")) };
                format!("{doing}  ·  {}", crate::agentbox::elapsed(t0.elapsed().as_secs()))
            }
            _ => tr("Pensando…").into_owned(),
        };
        let mut think_toggle: Option<usize> = None;
        let mut turn_act = None;
        let mut memo_act = None;
        let project = self.project();
        let memo_file = self.memo_file();
        // Solo cuando se va a ver: mira el disco.
        let can_run = self.turn.as_ref().is_some_and(|t| t.state != crate::turn::State::Working) && self.run_project_cmd().is_some();
        // La última instrucción: si se va de la vista, queda fija arriba.
        let last_user = self.agent.msgs.iter().rposition(|m| m.role == Role::User);
        let mut last_user_rect: Option<Rect> = None;
        let mono = egui::FontId::new(self.settings.font_size * 0.92, egui::FontFamily::Monospace);
        let prop = egui::FontId::new(s, egui::FontFamily::Proportional);
        // Las respuestas se leen como Markdown solo cuando cambian.
        let a = &mut self.agent;
        a.md.retain(|(k, _, _)| *k < a.msgs.len());
        // Las direcciones y los ficheros del proyecto, como enlaces aunque
        // no vengan marcados. Buscarlos por todo el proyecto, cuando acaba.
        let all = self.code.index.as_ref().map(|ix| ix.files.as_slice());
        let root = &self.root;
        let read = |m: &Msg| {
            let mut b = crate::preview::markdown_blocks(&m.text);
            crate::preview::linkify(&mut b, &|p| crate::links::exists(p, root, all.filter(|_| !m.streaming)));
            b
        };
        for (i, m) in a.msgs.iter().enumerate() {
            if m.role != Role::Assistant {
                continue;
            }
            let len = m.text.len() * 2 + m.streaming as usize;
            match a.md.iter_mut().find(|(k, _, _)| *k == i) {
                Some(e) if e.1 == len => {}
                Some(e) => *e = (i, len, read(m)),
                None => a.md.push((i, len, read(m))),
            }
        }
        let base = self.root.clone();
        let running = self.agent.running;
        let mut clicked: Option<String> = None;
        let (who, tint) = (self.agent.name(), self.agent.color());
        let can_edit = !running && self.agent.ask.is_none() && self.agent.is_cli();
        let claude = self.agent.is_claude();
        let (msgs, md, pictures) = (&self.agent.msgs, &self.agent.md, &mut self.agent.pictures);
        let mut ask_act: Option<AskAct> = None;
        let mut show_review = false;
        let mut explain: Option<(String, String)> = None;
        let mut plan_more = false;
        // «Deshacer desde aquí»: en los mensajes tras los que Claude cambió algo.
        let undo_from: Vec<usize> = if running || self.agent.editing.is_some() { vec![] } else { self.agent.changes.iter().map(|c| c.turn).collect() };
        let undo_ask = self.agent.undo_ask;
        let root_slash = format!("{}/", self.root.display());
        let root_short = format!("{}/", crate::chrome::short_path(&self.root.to_string_lossy()));
        let mut undo_click: Option<Option<usize>> = None;
        let mut rewind: Option<usize> = None;
        let mut point: Option<crate::checkpoint::PointAct> = None;
        // Los textos de la conversación, en su orden, y lo elegido de ellos.
        let mut pieces: Vec<crate::viewsel::Piece> = Vec::new();
        let sel = self.agent.sel.range();
        let sel_col = alpha(t.accent, 0.3);
        let mut ask_rect: Option<Rect> = None;
        let mut copy: Option<(usize, String)> = None;
        let mut queue_act: Option<(String, QueueAct)> = None;
        let mut edit_click: Option<usize> = None;
        let mut seen_user = false;
        let editing = self.agent.editing;
        let copied = self.agent.copied.filter(|c| c.1.elapsed() < Duration::from_millis(1500)).map(|c| c.0);
        let mut area = egui::ScrollArea::vertical().id_salt("agent-scroll").stick_to_bottom(true).auto_shrink([false, false]);
        if let Some(y) = self.agent.scroll_to.take() {
            area = crate::momentum::place(&mut child, area, y);
        }
        let shown = area.show(&mut child, |ui| {
            ui.set_width(list.width() - 16.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, m) in msgs.iter().enumerate() {
                // Editando un mensaje: lo de después se va a descartar.
                ui.set_opacity(if editing.is_some_and(|e| i > e) { 0.4 } else { 1.0 });
                match m.role {
                    Role::User => {
                        // Lo de uno, del color de la carpeta elegida en las notas: se distingue del fondo.
                        let fr = egui::Frame::new().fill(alpha(t.accent, 0.14)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            sel_label(ui, &m.text, prop.clone(), t.fg, &mut pieces, sel, sel_col);
                        });
                        if last_user == Some(i) {
                            last_user_rect = Some(fr.response.rect);
                        }
                        // Al pasar el ratón: copiarlo y, si se puede, editarlo.
                        let ur = fr.response.rect;
                        let first = !seen_user;
                        seen_user = true;
                        if editing == Some(i) {
                            ui.painter().rect_stroke(ur, 6.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
                        }
                        if ui.rect_contains_pointer(ur) || copied == Some(i) {
                            let side = (s * 1.5).round();
                            let mut x = ur.right() - side - 3.0;
                            if can_edit && (claude || first) && editing != Some(i) {
                                let er = Rect::from_min_size(pos2(x, ur.top() + 3.0), vec2(side, side));
                                ui.painter().rect_filled(er, 4.0, mix(t.surface, t.accent, 0.14));
                                if crate::widgets::icon_button(ui, er, Id::unique(("agent-edit-user", i)), crate::widgets::Icon::Edit, lk, false, true).on_hover_text(tr("Editar y volver a mandar (la conversación sigue desde antes de este mensaje)")).clicked() {
                                    edit_click = Some(i);
                                }
                                x -= side + 2.0;
                            }
                            let cr = Rect::from_min_size(pos2(x, ur.top() + 3.0), vec2(side, side));
                            ui.painter().rect_filled(cr, 4.0, mix(t.surface, t.accent, 0.14));
                            let icon = if copied == Some(i) { crate::widgets::Icon::Check } else { crate::widgets::Icon::Copy };
                            if crate::widgets::icon_button(ui, cr, Id::unique(("agent-copy-user", i)), icon, lk, false, true).on_hover_text(tr("Copiar")).clicked() {
                                copy = Some((i, m.text.clone()));
                            }
                        }
                        if undo_from.iter().any(|&k| k >= i) {
                            let small = egui::FontId::new(s * 0.85, egui::FontFamily::Proportional);
                            if undo_ask == Some(i) {
                                let n = {
                                    let mut v: Vec<&PathBuf> = self.agent.changes.iter().filter(|c| c.turn >= i).map(|c| &c.path).collect();
                                    v.sort();
                                    v.dedup();
                                    v.len()
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(tr(&format!("¿Devolver {n} fichero(s) a como estaban antes de este mensaje?"))).font(small.clone()).color(t.warn));
                                    if ui.add(egui::Button::new(egui::RichText::new(tr("Deshacer")).font(small.clone()).color(Color32::WHITE)).fill(t.red).corner_radius(5.0)).clicked() {
                                        rewind = Some(i);
                                    }
                                    if ui.add(egui::Button::new(egui::RichText::new(tr("Cancelar")).font(small.clone())).fill(t.surface).corner_radius(5.0)).clicked() {
                                        undo_click = Some(None);
                                    }
                                });
                            } else {
                                let r = ui.add(egui::Label::new(egui::RichText::new(tr("Deshacer los cambios desde aquí")).font(small).color(t.muted)).sense(egui::Sense::click()));
                                if r.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if r.clicked() {
                                    undo_click = Some(Some(i));
                                }
                            }
                        }
                        if let Some(a) = App::checkpoint_ui(&self.points, ui, i, running, &t, s) {
                            point = Some(a);
                        }
                    }
                    Role::Assistant => {
                        // Con su formato: títulos, listas, tablas, código y enlaces.
                        if let Some((_, _, blocks)) = md.iter().find(|(k, _, _)| *k == i) {
                            crate::preview::draw_compact(ui, blocks, lk, s, &base, pictures, &mut pieces, sel);
                        }
                        if m.streaming {
                            // El cursor de lo que va llegando (pintado: no todas las fuentes traen «▍»).
                            let (cr, _) = ui.allocate_exact_size(vec2((s * 0.45).round(), s), egui::Sense::hover());
                            ui.painter().rect_filled(cr, 1.0, color);
                        }
                        // Al final de la respuesta (como en VS Code), copiarla
                        // entera: todo lo que ha dicho desde el último mensaje.
                        let end = msgs[i + 1..].iter().find(|n| matches!(n.role, Role::User | Role::Assistant)).is_none_or(|n| n.role == Role::User);
                        let done = !(running && !msgs[i + 1..].iter().any(|n| n.role == Role::User));
                        if end && done && !m.streaming {
                            let from = msgs[..i].iter().rposition(|n| n.role == Role::User).map_or(0, |k| k + 1);
                            let all: Vec<&str> = msgs[from..=i].iter().filter(|n| n.role == Role::Assistant).map(|n| n.text.trim()).filter(|x| !x.is_empty()).collect();
                            let side = (s * 1.5).round();
                            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), side), egui::Sense::hover());
                            let cr = Rect::from_min_size(row.min, vec2(side, side));
                            let icon = if copied == Some(i) { crate::widgets::Icon::Check } else { crate::widgets::Icon::Copy };
                            if crate::widgets::icon_button(ui, cr, Id::unique(("agent-copy", i)), icon, lk, false, true).on_hover_text(tr("Copiar la respuesta")).clicked() {
                                copy = Some((i, all.join("\n\n")));
                            }
                        }
                    }
                    Role::Tool => {
                        // Como en VS Code: su icono, lo que hace y sobre qué;
                        // las rutas se abren pulsándolas.
                        let (label, arg, rest) = tool_parts(&m.text);
                        // Las rutas del proyecto, desde su carpeta (como en VS Code).
                        let arg = arg.replace(&root_slash, "").replace(&root_short, "");
                        let arg = arg.as_str();
                        let (icon, verb, is_path) = tool_kind(label);
                        let small = egui::FontId::new(s * 0.88, egui::FontFamily::Monospace);
                        let target = if is_path { tool_path(arg, &base) } else { None };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let side = (s * 0.95).round();
                            let (ir, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                            crate::widgets::draw_icon(ui.painter(), ir, icon, t.muted, t.muted);
                            let line = if arg.is_empty() { verb.clone() } else { format!("{verb}  {arg}") };
                            let r = sel_label(ui, &line, small.clone(), t.muted, &mut pieces, sel, sel_col);
                            if let Some(path) = &target {
                                let vw = text_w(ui.painter(), &format!("{verb}  "), small.clone());
                                let ar = Rect::from_min_max(pos2((r.left() + vw).min(r.right()), r.top()), r.max);
                                let h = ui.interact(ar, Id::unique(("agent-tool-path", i)), egui::Sense::click());
                                if h.hovered() {
                                    ui.painter().hline(ar.x_range(), ar.bottom() - 1.0, egui::Stroke::new(1.0, t.muted));
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if h.on_hover_text(tr("Abrir el fichero")).clicked() {
                                    clicked = Some(path.to_string_lossy().into_owned());
                                }
                            }
                        });
                        if !rest.is_empty() {
                            sel_label(ui, rest, small, t.muted, &mut pieces, sel, sel_col);
                        }
                    }
                    Role::Info => {
                        sel_label(ui, &m.text, prop.clone(), t.muted, &mut pieces, sel, sel_col);
                    }
                    Role::Error => {
                        sel_label(ui, &m.text, prop.clone(), t.red, &mut pieces, sel, sel_col);
                    }
                    // Lo que razona: plegado, se abre pulsando.
                    Role::Thinking => {
                        if m.text.trim().is_empty() && !m.streaming {
                            continue;
                        }
                        let open = self.agent.think_open.contains(&i);
                        let small = egui::FontId::new(s * 0.88, egui::FontFamily::Proportional);
                        let head_col = if m.streaming { color } else { t.muted };
                        let head = ui.painter().layout_no_wrap(if m.streaming { tr("Pensando…") } else { tr("Razonamiento") }.into_owned(), small.clone(), head_col);
                        let (hr, r) = ui.allocate_exact_size(vec2(16.0 + head.size().x, head.size().y), egui::Sense::click());
                        let icon = if open { crate::widgets::Icon::ChevronDown } else { crate::widgets::Icon::ChevronRight };
                        crate::widgets::draw_icon(ui.painter(), Rect::from_center_size(pos2(hr.left() + 5.0, hr.center().y + 1.0), vec2(7.0, 7.0)), icon, head_col, head_col);
                        ui.painter().galley(pos2(hr.left() + 16.0, hr.top()), head, head_col);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            think_toggle = Some(i);
                        }
                        if open && !m.text.trim().is_empty() {
                            egui::Frame::new().fill(mix(t.surface, t.bg, 0.5)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                sel_label(ui, m.text.trim(), small, t.muted, &mut pieces, sel, sel_col);
                            });
                        }
                    }
                }
            }
            ui.set_opacity(1.0);
            if let Some(a) = App::checkpoint_ui(&self.points, ui, usize::MAX, running, &t, s) {
                point = Some(a);
            }
            // El turno que se acaba de ver y lo que se ofrece apuntar.
            if let Some(turn) = &self.turn {
                let around = crate::turn::Around { runner: &self.runner, points: &self.points, project: &project, plan: &self.plan, snaps: &self.snaps, can_run, busy: running };
                turn_act = crate::turn::card(turn, &around, ui, &t, s);
            }
            if let Some(rule) = &mut self.memo {
                memo_act = crate::memo::card(rule, memo_file, ui, &t, s);
            }
            // Lo que pide el agente antes de seguir, al final de la conversación.
            if let Some(ask) = &mut self.agent.ask {
                let reviewing = self.agent.review.as_ref().is_some_and(|r| r.ask_id == ask.id);
                let btn = |ui: &mut Ui, label: &str, fill: Color32, fg: Color32| ui.add(egui::Button::new(egui::RichText::new(tr(label)).font(prop.clone()).color(fg)).fill(fill).corner_radius(6.0)).clicked();
                let asked = egui::Frame::new().fill(t.raised).stroke(egui::Stroke::new(1.0, tint)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if let Some(form) = &mut ask.form {
                        ui.strong(tr(&format!("{who} pregunta")));
                        if !ask.title.is_empty() && ask.title != "Questions" { ui.label(&ask.title); }
                        ui.push_id(&ask.id, |ui| {
                            let valid = form.ui(ui);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled_ui(valid, |ui| btn(ui, "Enviar respuestas", tint, Color32::WHITE)).inner {
                                    ask_act = Some(AskAct::Allow);
                                }
                                if btn(ui, "No contestar", t.surface, t.fg) {
                                    ask_act = Some(AskAct::Deny);
                                }
                            });
                        });
                    } else if ask.questions.is_empty() {
                        // «Claude quiere depurar», si es una herramienta de Cid.
                        let (verb, what, _) = tool_parts(&ask.title);
                        let (head, title) = if ask.tool == "ExitPlanMode" {
                            (tr(&format!("{who} propone un plan")).into_owned(), "")
                        } else if crate::edmcp::own(&ask.tool).is_some() {
                            let low = verb.chars().next().map(|c| c.to_lowercase().chain(verb.chars().skip(1)).collect::<String>()).unwrap_or_default();
                            (format!("{} {low}", tr(&format!("{who} quiere"))), what)
                        } else {
                            (format!("{} {}", tr(&format!("{who} quiere usar")), ask.tool), ask.title.as_str())
                        };
                        ui.label(egui::RichText::new(head).font(egui::FontId::new(s, egui::FontFamily::Name("ui-bold".into()))).color(tint));
                        if !title.is_empty() {
                            ui.label(egui::RichText::new(title.replace(&root_slash, "")).font(egui::FontId::new(s * 0.9, egui::FontFamily::Monospace)).color(t.fg));
                        }
                        if ask.tool == "ExitPlanMode" && self.agent.plan_doc.is_some() {
                            ui.label(egui::RichText::new(tr("El plan está en su pestaña. Apruébalo para que empiece, o escribe abajo qué cambiar y pulsa «Pedir cambios».")).font(prop.clone()).color(t.muted));
                        } else if reviewing {
                            ui.label(egui::RichText::new(tr("Revisa el cambio en su pestaña: acepta o rechaza cada bloque, o todo aquí.")).font(prop.clone()).color(t.muted));
                        } else if !ask.detail.is_empty() {
                            egui::Frame::new().fill(mix(t.surface, t.bg, 0.6)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(egui::RichText::new(&ask.detail).font(mono.clone()).color(t.fg));
                            });
                        }
                        // De qué cuidarse, y qué hace si se le pregunta.
                        for w in ask.cmd.as_deref().map(crate::agentsafe::warnings).unwrap_or_default() {
                            ui.label(egui::RichText::new(format!("⚠ {}", tr(w))).font(prop.clone()).color(t.warn));
                        }
                        let told = self.quick.explain.as_ref().filter(|e| e.0 == ask.id);
                        match told {
                            Some((_, _, Some(Ok(text)))) => {
                                ui.label(egui::RichText::new(text).font(prop.clone()).color(t.fg));
                            }
                            Some((_, _, Some(Err(e)))) => {
                                ui.label(egui::RichText::new(e).font(prop.clone()).color(t.red));
                            }
                            Some(_) => {
                                ui.label(egui::RichText::new(tr("Mirando qué hace…")).font(prop.clone()).italics().color(t.muted));
                            }
                            None => {}
                        }
                        ui.horizontal_wrapped(|ui| {
                            let plan = ask.tool == "ExitPlanMode";
                            let (yes, no) = if plan {
                                ("Aprobar el plan", "Rechazar")
                            } else if reviewing || crate::review::reviewable(&ask.tool) {
                                ("Aceptar todo", "Rechazar")
                            } else {
                                ("Permitir", "Denegar")
                            };
                            if btn(ui, yes, tint, Color32::WHITE) {
                                ask_act = Some(AskAct::Allow);
                            }
                            if crate::review::reviewable(&ask.tool) && btn(ui, "Ver los cambios", t.surface, t.fg) {
                                show_review = true;
                            }
                            if let (Some(cmd), None) = (&ask.cmd, told) {
                                if btn(ui, "¿Qué hace?", t.surface, t.fg) {
                                    explain = Some((ask.id.clone(), cmd.clone()));
                                }
                            }
                            if plan && btn(ui, "Pedir cambios", t.surface, t.fg) {
                                plan_more = true;
                            }
                            if ask.suggestions.as_array().is_some_and(|a| !a.is_empty()) && btn(ui, "Permitir siempre", t.surface, t.fg) {
                                ask_act = Some(AskAct::Always);
                            }
                            if btn(ui, no, t.surface, t.fg) {
                                ask_act = Some(AskAct::Deny);
                            }
                        });
                    } else {
                        ui.label(egui::RichText::new(tr(&format!("{who} pregunta"))).font(egui::FontId::new(s, egui::FontFamily::Name("ui-bold".into()))).color(tint));
                        for (i, q) in ask.questions.iter_mut().enumerate() {
                            ui.label(egui::RichText::new(&q.text).font(prop.clone()).color(t.fg));
                            ui.horizontal_wrapped(|ui| {
                                for (label, desc) in &q.options {
                                    let on = q.answer.as_deref() == Some(label.as_str());
                                    let r = ui.add(egui::Button::new(egui::RichText::new(label).font(prop.clone()).color(if on { Color32::WHITE } else { t.fg })).fill(if on { tint } else { t.surface }).corner_radius(6.0));
                                    let r = if desc.is_empty() { r } else { r.on_hover_text(desc) };
                                    if r.clicked() {
                                        ask_act = Some(AskAct::Answer(i, label.clone()));
                                    }
                                }
                            });
                            ui.push_id((&ask.id, i), |ui| {
                                form::answer_box(ui, &mut q.draft, true, "Responder…");
                                if !q.draft.trim().is_empty() && btn(ui, "Responder", tint, Color32::WHITE) {
                                    ask_act = Some(AskAct::Answer(i, q.draft.clone()));
                                }
                            });
                        }
                        if btn(ui, "No contestar", t.surface, t.fg) {
                            ask_act = Some(AskAct::Deny);
                        }
                    }
                });
                ask_rect = Some(asked.response.rect);
            } else if running && !msgs.last().is_some_and(|m| m.streaming && m.role == Role::Assistant) {
                ui.label(egui::RichText::new(&waiting).italics().color(color));
            }
            // Lo escrito mientras trabaja: atenuado, hasta que lo coja.
            let small = egui::FontId::new(s * 0.82, egui::FontFamily::Proportional);
            // Mientras no lo haya leído, se puede editar, quitar o (con
            // Claude) dárselo ya, sin esperar a que acabe.
            for (k, (uuid, q)) in self.agent.queued.iter().enumerate() {
                let editable = self.agent.drafts.contains_key(uuid);
                let now_ok = editable && self.agent.held.iter().any(|h| &h.0 == uuid);
                egui::Frame::new().fill(alpha(t.accent, 0.06)).stroke(egui::Stroke::new(1.0, alpha(t.accent, 0.35))).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let note = if editable { "En cola: se lo digo en cuanto acabe" } else { "Enviado: lo leerá en cuanto pueda" };
                        ui.label(egui::RichText::new(tr(note)).font(small.clone()).color(t.muted));
                        if editable {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let side = (s * 1.4).round();
                                let b = |ui: &mut Ui, icon, tip: &str, id: &str| {
                                    let (r, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                                    crate::widgets::icon_button(ui, r, Id::unique((id, k)), icon, lk, false, true).on_hover_text(tr(tip)).clicked()
                                };
                                if b(ui, crate::widgets::Icon::Close, "Quitar de la cola", "agent-q-del") {
                                    queue_act = Some((uuid.clone(), QueueAct::Remove));
                                }
                                if b(ui, crate::widgets::Icon::Edit, "Editar", "agent-q-edit") {
                                    queue_act = Some((uuid.clone(), QueueAct::Edit));
                                }
                                if now_ok && b(ui, crate::widgets::Icon::Up, "Mandárselo ya, sin esperar a que acabe", "agent-q-now") {
                                    queue_act = Some((uuid.clone(), QueueAct::Now));
                                }
                            });
                        }
                    });
                    ui.label(egui::RichText::new(q).font(prop.clone()).color(mix(t.fg, t.muted, 0.5)));
                });
            }
        });
        if let Some(a) = turn_act {
            let ctx = ui.ctx().clone();
            self.turn_act(a, &ctx);
        }
        match memo_act {
            Some(true) => {
                let rule = self.memo.take().unwrap_or_default();
                self.memo_save(&rule);
            }
            Some(false) => self.memo = None,
            None => {}
        }
        if let Some(i) = edit_click {
            self.edit_sent(i);
        }
        if let Some((uuid, act)) = queue_act {
            match act {
                QueueAct::Now => self.agent.send_now(&uuid),
                QueueAct::Remove => {
                    self.agent.unqueue(&uuid);
                }
                QueueAct::Edit => {
                    if let Some(d) = self.agent.unqueue(&uuid) {
                        self.restore_draft(d);
                    }
                }
            }
        }
        if let Some((i, text)) = copy {
            ui.ctx().copy_text(text);
            self.agent.copied = Some((i, Instant::now()));
            ui.ctx().request_repaint_after(Duration::from_millis(1600));
        }
        // La última instrucción dada, fija arriba mientras su mensaje queda
        // fuera de la vista (como en la extensión de VS Code): recortada a
        // unas líneas, con «Mostrar más» para verla entera un momento.
        let mut pin_rect: Option<Rect> = None;
        let pinned = last_user.filter(|_| self.settings.agent_pin_prompt && last_user_rect.is_some_and(|r| r.bottom() < list.top() + 6.0));
        if let Some(text) = pinned.and_then(|i| self.agent.msgs.get(i)).map(|m| m.text.trim().to_string()) {
            let p = ui.painter_at(list);
            let w = list.width() - 16.0 - 14.0;
            let lines = self.settings.agent_pin_lines.clamp(1, 20) as usize;
            let job = |max_rows: usize| {
                let mut j = egui::text::LayoutJob::simple(text.clone(), prop.clone(), t.fg, w - 16.0);
                j.wrap.max_rows = max_rows;
                j
            };
            let full = p.layout_job(job(usize::MAX));
            let long = full.rows.len() > lines;
            let galley = if long && !self.agent.pin_open { p.layout_job(job(lines)) } else { full };
            let small = egui::FontId::new(s * 0.85, egui::FontFamily::Proportional);
            let more_h = if long { (s * 1.5).round() } else { 0.0 };
            // Entera, pero sin tapar toda la conversación.
            let text_h = galley.size().y.min((list.height() * 0.6).max(s * 2.0));
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top() + 4.0), vec2(w, text_h + 10.0 + more_h));
            let resp = ui.interact(r, Id::unique("agent-pin"), egui::Sense::click());
            p.rect_filled(r.expand2(vec2(0.0, 4.0)), 0.0, t.surface);
            p.rect_filled(r, 6.0, mix(t.surface, t.accent, 0.16));
            p.rect_stroke(r, 6.0, egui::Stroke::new(1.0, alpha(t.accent, 0.45)), egui::StrokeKind::Inside);
            let clip = Rect::from_min_size(r.min + vec2(8.0, 5.0), vec2(w - 16.0, text_h));
            p.with_clip_rect(clip).galley(clip.min, galley, t.fg);
            if long {
                let label = tr(if self.agent.pin_open { "Mostrar menos" } else { "Mostrar más" });
                let lw = text_w(&p, &label, small.clone());
                let br = Rect::from_min_size(pos2(r.left() + 8.0, r.bottom() - more_h - 3.0), vec2(lw + 4.0, more_h));
                let b = ui.interact(br, Id::unique("agent-pin-more"), egui::Sense::click());
                p.text(br.left_center(), Align2::LEFT_CENTER, &label, small, if b.hovered() { t.fg } else { t.accent });
                if b.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if b.clicked() {
                    self.agent.pin_open = !self.agent.pin_open;
                }
            }
            // Abierta solo un momento: se recoge al irse el ratón de ella (a
            // otro sitio de la ventana; si sale de Cid, sigue abierta).
            let away = ui.input(|i| i.pointer.latest_pos()).is_some_and(|m| !r.expand(6.0).contains(m));
            if self.agent.pin_open && away {
                self.agent.pin_open = false;
            }
            let _ = resp;
            pin_rect = Some(r);
        } else {
            self.agent.pin_open = false;
        }
        if let Some(i) = think_toggle {
            if !self.agent.think_open.remove(&i) {
                self.agent.think_open.insert(i);
            }
        }
        // Elegir texto con el ratón: en toda la conversación, salvo en la
        // barra de desplazamiento y en los botones de lo que Claude pregunta.
        let area = Rect::from_min_max(list.min, pos2(list.right() - 14.0, list.bottom()));
        let modal = self.menu.is_some() || self.dialog.is_some();
        let (mouse, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_pressed()));
        let hot = !modal && ui.rect_contains_pointer(area) && !mouse.is_some_and(|m| ask_rect.is_some_and(|r| r.contains(m)) || pin_rect.is_some_and(|r| r.contains(m)));
        let out = self.agent.sel.interact(ui, area, hot, &pieces);
        let hot = crate::links::take_hot(ui.ctx());
        if let Some(y) = self.agent.at_end.follow(shown.state.unclamped_offset().y, shown.content_size.y - shown.inner_rect.height()) {
            self.agent.scroll_to = Some(y);
            ui.ctx().request_repaint();
        }
        if out.scroll != 0.0 {
            self.agent.scroll_to = Some((shown.state.clamped_offset().y + out.scroll).max(0.0));
        }
        if out.started {
            // Ctrl+C y Ctrl+A pasan a ser de la conversación.
            self.agent.keys = true;
            self.agent.side.keys = false;
            self.split.keys = false;
            // La caja donde se escribía suelta el teclado: si no, Ctrl+C era suyo.
            crate::app::release_focus(ui.ctx());
        } else if pressed {
            self.agent.keys = false;
        }
        if let Some(at) = out.menu {
            self.view_menu(crate::viewsel::ViewMenu { at, copy: out.chosen, link: hot.over, ..Default::default() }, crate::viewsel::Target::Agent);
        }
        if let Some(path) = clicked {
            self.actions.push(Action::OpenLink(path));
        } else if let Some(url) = hot.clicked {
            self.actions.push(Action::OpenAgentLink(url));
        }
        if let Some(act) = ask_act {
            let plan = matches!(act, AskAct::Allow) && self.agent.ask.as_ref().is_some_and(|a| a.tool == "ExitPlanMode");
            self.agent.answer(act);
            if plan {
                self.idea_planned();
            }
        }
        if let Some((id, cmd)) = explain {
            let ctx = ui.ctx().clone();
            self.ai_explain_command(id, &cmd, &ctx);
        }
        if show_review {
            self.review_show();
        }
        if plan_more {
            self.plan_feedback();
        }
        if let Some(u) = undo_click {
            self.agent.undo_ask = u;
        }
        if let Some(turn) = rewind {
            self.agent_rewind(turn);
        }
        match point {
            Some(crate::checkpoint::PointAct::Ask(turn)) => {
                let ctx = ui.ctx().clone();
                self.checkpoint_ask(turn, &ctx);
            }
            Some(crate::checkpoint::PointAct::Restore) => self.checkpoint_restore(),
            Some(crate::checkpoint::PointAct::Cancel) => self.points.ask = None,
            None => {}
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
        // El buscador, como en VS Code: por el título.
        let fh = (s * 2.0).round();
        let fr = Rect::from_min_size(pos2(body.left() + 10.0, body.top() + 34.0), vec2(body.width() - 20.0, fh));
        crate::widgets::field(ui, fr, Id::unique("agent-hist-filter"), &mut self.agent.hist_filter, "Buscar en las conversaciones", lk, false);
        let needle = self.agent.hist_filter.trim().to_lowercase();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(body.left() + 6.0, fr.bottom() + 6.0), pos2(body.right() - 6.0, body.bottom()))));
        let mut open = None;
        let now = SystemTime::now();
        // Agrupadas por cuándo: hoy, ayer, esta semana, este mes y antes.
        let tz = self.agent.tz();
        let today = (now_secs() + tz).div_euclid(86400);
        let group = |w: SystemTime| -> usize {
            let secs = w.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            match today - (secs + tz).div_euclid(86400) {
                ..=0 => 0,
                1 => 1,
                2..=6 => 2,
                7..=29 => 3,
                _ => 4,
            }
        };
        const GROUPS: [&str; 5] = ["Hoy", "Ayer", "Esta semana", "Este mes", "Antes"];
        egui::ScrollArea::vertical().id_salt("agent-hist").auto_shrink([false, false]).show(&mut child, |ui| {
            let mut last = usize::MAX;
            let mut any = false;
            for c in self.agent.history.iter().filter(|c| needle.is_empty() || c.title.to_lowercase().contains(&needle)) {
                any = true;
                let g = group(c.when);
                if g != last {
                    last = g;
                    let (gr, _) = ui.allocate_exact_size(vec2(ui.available_width(), (s * 1.8).round()), egui::Sense::hover());
                    ui.painter().text(pos2(gr.left() + 10.0, gr.center().y + 2.0), Align2::LEFT_CENTER, tr(GROUPS[g]), ui_bold(s * 0.8), t.muted);
                }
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
            if !any {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(tr("Ninguna conversación tiene eso en el título")).font(ui_font(s * 0.9)).color(t.muted));
            }
        });
        if let Some(id) = open {
            self.open_conversation(id);
        }
    }

    /// Lo de la carpeta abierta: comprobar y guardar los turnos, y sus órdenes.
    fn project_settings(&mut self, ui: &mut Ui, y: &mut f32, x_label: f32, x_ctl: f32, bh: f32, row_h: f32, lk: &Look, id: Id) {
        let (t, s) = (&lk.t, lk.size);
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
        };
        let old = self.project();
        let mut p = old.clone();
        label(ui, *y, "Este proyecto");
        ui.painter().text(pos2(x_ctl, *y + bh * 0.5), Align2::LEFT_CENTER, self.root.display().to_string(), ui_font(s * 0.9), t.muted);
        *y += row_h;
        let mut on = p.check == Some(true);
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-check"), "Comprobar solo cada turno y, si falla, devolvérselo (3 veces como mucho)", &mut on, lk).0 {
            p.check = Some(on);
        }
        *y += row_h;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-commits"), "Guardar cada turno que pase en una rama aparte (cid/…), sin tocar la tuya", &mut p.commits, lk).0 && p.commits {
            // Solo se guarda lo comprobado.
            p.check = Some(true);
        }
        *y += row_h;
        if crate::screen::can_hide() {
            checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-shots"), "Al acabar cada turno, ejecutarlo sin que se vea y enseñar el antes y el después", &mut p.shots, lk);
            *y += row_h;
        }
        // Lo que se deduce, de pista (mirar el disco en cada cuadro sería mucho).
        let hints = ui.data_mut(|d| d.get_temp::<(std::path::PathBuf, f64, String, String)>(id.with("ai-cmds"))).filter(|h| h.0 == self.root && ui.input(|i| i.time) - h.1 < 3.0);
        let (_, _, check, run) = hints.unwrap_or_else(|| {
            let run = crate::check::run_command(&self.root).unwrap_or_default();
            let h = (self.root.clone(), ui.input(|i| i.time), crate::check::command(&self.root, &[]).unwrap_or_default(), run);
            ui.data_mut(|d| d.insert_temp(id.with("ai-cmds"), h.clone()));
            h
        });
        for (name, val, hint, key) in [("Cómo se comprueba", &mut p.check_cmd, check, "ai-check-cmd"), ("Cómo se ejecuta", &mut p.run_cmd, run, "ai-run-cmd")] {
            label(ui, *y, name);
            let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(360.0, bh));
            crate::widgets::field(ui, fr, id.with(key), val, if hint.is_empty() { "una orden" } else { &hint }, lk, true);
            ui.painter().text(pos2(fr.right() + 12.0, fr.center().y), Align2::LEFT_CENTER, tr("vacía: la que se deduce"), ui_font(s * 0.9), t.muted);
            *y += row_h;
        }
        if p != old {
            self.set_project(|x| *x = p);
        }
    }

    /// Ajustes → Modelos de IA.
    pub fn ai_settings(&mut self, ui: &mut Ui, y: &mut f32, x_label: f32, x_ctl: f32, bh: f32, row_h: f32, lk: &Look, id: Id, changed: &mut bool) {
        let t = &lk.t;
        let s = lk.size;
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x_label, y + bh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
        };
        // El agente que trabaja (el de la barra). Los permisos y el
        // contexto valen para todos.
        label(ui, *y, "Agente");
        let mut x = x_ctl;
        for (who, text) in std::iter::once(("", "Claude")).chain(CLIS.iter().map(|c| (c.0, c.1))) {
            let w = text_w(ui.painter(), text, ui_bold(s)) + 30.0;
            let on = self.agent.cur == who;
            if button(ui, Rect::from_min_size(pos2(x, *y), vec2(w, bh)), id.with(("ai-agent", who)), text, lk, true, on).clicked() && !on {
                self.actions.push(Action::SetAgent(who.to_string()));
            }
            x += w + 10.0;
        }
        if !self.agent.is_cli() {
            ui.painter().text(pos2(x + 6.0, *y + bh * 0.5), Align2::LEFT_CENTER, format!("{} {}", tr("Ahora:"), self.agent.name()), ui_font(s * 0.9), t.muted);
        }
        *y += row_h;
        label(ui, *y, "Modelo");
        if self.agent.models.is_empty() {
            self.agent.models = load_models();
        }
        let name = if self.agent.is_cli() && !self.agent.is_claude() {
            let m = self.agent_model_mut().clone();
            if m.is_empty() { tr(&format!("El de {} por defecto", self.agent.name())).into_owned() } else { self.agent.cli_models().iter().find(|x| x.0 == m && !x.1.is_empty()).map(|x| x.1.clone()).unwrap_or(m) }
        } else if self.settings.agent_model.is_empty() {
            tr("El de Claude Code por defecto").into_owned()
        } else {
            self.agent.models.iter().find(|m| m.0 == self.settings.agent_model).map(|m| m.1.clone()).unwrap_or_else(|| self.settings.agent_model.clone())
        };
        let w = text_w(ui.painter(), &name, ui_bold(s)) + 40.0;
        if button(ui, Rect::from_min_size(pos2(x_ctl, *y), vec2(w, bh)), id.with("ai-model"), &name, lk, true, false).clicked() {
            self.actions.push(Action::PickAgentModel);
        }
        *y += row_h;
        label(ui, *y, "Permisos del agente");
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
        // La última instrucción, fija arriba de la conversación.
        label(ui, *y, "Última instrucción");
        let mut v = self.settings.agent_pin_prompt;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-pin"), "Dejarla fija arriba mientras se lee la respuesta", &mut v, lk).0 {
            self.settings.agent_pin_prompt = v;
            *changed = true;
        }
        *y += row_h;
        if self.settings.agent_pin_prompt {
            label(ui, *y, "Líneas que se ven de ella");
            let mut x = x_ctl;
            for n in [1u8, 2, 3, 5, 8] {
                let on = self.settings.agent_pin_lines == n;
                if button(ui, Rect::from_min_size(pos2(x, *y), vec2(bh * 1.3, bh)), id.with(("ai-pin-lines", n)), &n.to_string(), lk, true, on).clicked() && !on {
                    self.settings.agent_pin_lines = n;
                    *changed = true;
                }
                x += bh * 1.3 + 8.0;
            }
            ui.painter().text(pos2(x + 6.0, *y + bh * 0.5), Align2::LEFT_CENTER, tr("si es más larga, «Mostrar más» la abre un momento"), ui_font(s * 0.9), t.muted);
            *y += row_h;
        }
        label(ui, *y, "Mensaje siguiente");
        let mut on = self.settings.agent_next_prompt;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-next"), "Que Claude proponga qué escribirle después (Tab lo pone)", &mut on, lk).0 {
            self.settings.agent_next_prompt = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Al mandar un mensaje");
        let mut on = self.settings.agent_save;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-save"), "Guardar antes lo que tengas sin guardar", &mut on, lk).0 {
            self.settings.agent_save = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Órdenes que solo miran");
        let mut on = self.settings.agent_auto_read;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-autoread"), "Permitirlas sin preguntar (ls, grep, git status…)", &mut on, lk).0 {
            self.settings.agent_auto_read = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Avisos del agente");
        let mut on = self.settings.agent_notify;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-notify"), "Avisar en el escritorio cuando acaba o te necesita, si estás en otra ventana", &mut on, lk).0 {
            self.settings.agent_notify = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Cambios del agente");
        let mut on = self.settings.agent_hunks;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-hunks"), "Marcarlos en el editor, para conservarlos o deshacerlos uno a uno", &mut on, lk).0 {
            self.settings.agent_hunks = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Puntos de control");
        let mut on = self.settings.agent_checkpoints;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-checkpoints"), "Guardar cómo estaba todo el proyecto en cada mensaje (con git, sin tocar la rama)", &mut on, lk).0 {
            self.settings.agent_checkpoints = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Herramientas del editor");
        let mut on = self.settings.agent_editor_tools;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-editor-tools"), "Que el agente use lo que sabe Cid: errores, usos, renombrar, pruebas y depurar", &mut on, lk).0 {
            self.settings.agent_editor_tools = on;
            *changed = true;
        }
        *y += row_h;
        if self.settings.agent_editor_tools {
            let mut on = self.settings.agent_drive;
            if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-drive"), "Y que use el programa que está haciendo: pulsar y escribir en él (pide permiso)", &mut on, lk).0 {
                self.settings.agent_drive = on;
                *changed = true;
            }
            *y += row_h;
        }
        label(ui, *y, "Resumen del turno");
        let mut on = self.settings.agent_turn_card;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-turn"), "Al acabar el agente, una tarjeta con lo que ha cambiado, para comprobarlo y probarlo", &mut on, lk).0 {
            self.settings.agent_turn_card = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "El plan del proyecto");
        let mut on = self.settings.agent_plan;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-plan"), "Guardar el plan que apruebes en .cid/plan.md y marcar cada objetivo cuando pase su prueba", &mut on, lk).0 {
            self.settings.agent_plan = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Memoria del proyecto");
        let mut on = self.settings.agent_memory;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-memory"), "Cuando le corriges algo, ofrecer apuntarlo en CLAUDE.md o AGENTS.md", &mut on, lk).0 {
            self.settings.agent_memory = on;
            *changed = true;
        }
        *y += row_h;
        if self.settings.agent_turn_card {
            self.project_settings(ui, y, x_label, x_ctl, bh, row_h, lk, id);
        }
        label(ui, *y, "Sugerencias al escribir");
        let mut on = self.settings.ai_suggest;
        if crate::widgets::checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-sug"), "Que la IA sugiera mientras escribes código", &mut on, lk).0 {
            self.settings.ai_suggest = on;
            self.ai.clear();
            *changed = true;
        }
        *y += row_h;
        // El modelo de las sugerencias, el del agente elegido (OpenCode y
        // Codex no las dan).
        let fr = Rect::from_min_size(pos2(x_ctl + 28.0, *y), vec2(200.0, bh));
        if self.agent.is_cli() && !self.agent.suggests() {
            let note = tr(&format!("{} no las da: con él quedan en pausa (las dan Claude o GitHub Copilot)", self.agent.name())).into_owned();
            ui.painter().text(pos2(x_ctl + 28.0, *y + bh * 0.5), Align2::LEFT_CENTER, note, ui_font(s * 0.9), t.muted);
        } else {
        let (field, hint, note) = if self.agent.is_copilot() {
            (&mut self.settings.copilot_suggest_model, "auto", tr("modelo de Copilot (vacío: el de tu cuenta)"))
        } else {
            (&mut self.settings.ai_suggest_model, "haiku", tr("modelo de Claude (uno rápido: haiku)"))
        };
        if crate::widgets::field(ui, fr, id.with(("ai-sug-model", self.agent.is_copilot())), field, hint, lk, false).changed() {
            *changed = true;
        }
        ui.painter().text(pos2(fr.right() + 12.0, fr.center().y), Align2::LEFT_CENTER, note, ui_font(s * 0.9), t.muted);
        }
        *y += row_h;
        ui.painter().text(pos2(x_ctl + 28.0, *y + bh * 0.5), Align2::LEFT_CENTER, tr("Las da el agente elegido: solo trabaja una IA a la vez."), ui_font(s * 0.9), t.muted);
        *y += row_h;
        label(ui, *y, "Próxima edición");
        let mut on = self.settings.ai_next_edit;
        if checkbox(ui, pos2(x_ctl, *y), bh, id.with("ai-next-edit"), "Proponer también el cambio siguiente, aunque sea en otras líneas (con Claude)", &mut on, lk).0 {
            self.settings.ai_next_edit = on;
            *changed = true;
        }
        *y += row_h;
        label(ui, *y, "Preguntas sueltas");
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(200.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-quick-model"), &mut self.settings.ai_quick_model, "sonnet", lk, false).changed() {
            *changed = true;
        }
        ui.painter().text(pos2(fr.right() + 12.0, fr.center().y), Align2::LEFT_CENTER, tr("modelo de Claude para editar aquí, el mensaje del commit, revisar…"), ui_font(s * 0.9), t.muted);
        *y += row_h;
        label(ui, *y, "Programa");
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-cli"), &mut self.settings.agent_cli, "claude", lk, false).changed() {
            *changed = true;
        }
        self.claude_settings_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id);
        *y += row_h;
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-copilot-cli"), &mut self.settings.copilot_cli, "copilot", lk, false).changed() {
            *changed = true;
        }
        let own = !self.settings.copilot_cli.trim().is_empty();
        self.cli_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id, COPILOT_ID, "GitHub Copilot CLI", own);
        *y += row_h;
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-opencode-cli"), &mut self.settings.opencode_cli, "opencode", lk, false).changed() {
            *changed = true;
        }
        let own = !self.settings.opencode_cli.trim().is_empty();
        self.cli_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id, OPENCODE_ID, "OpenCode", own);
        *y += row_h;
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-codex-cli"), &mut self.settings.codex_cli, "codex", lk, false).changed() {
            *changed = true;
        }
        let own = !self.settings.codex_cli.trim().is_empty();
        self.cli_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id, CODEX_ID, "Codex CLI", own);
        *y += row_h;
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-antigravity-cli"), &mut self.settings.antigravity_cli, "agy", lk, false).changed() {
            *changed = true;
        }
        let own = !self.settings.antigravity_cli.trim().is_empty();
        self.cli_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id, ANTIGRAVITY_ID, "Antigravity CLI (Gemini)", own);
        *y += row_h;
        let fr = Rect::from_min_size(pos2(x_ctl, *y), vec2(300.0, bh));
        if crate::widgets::field(ui, fr, id.with("ai-gemini-cli"), &mut self.settings.gemini_cli, "gemini", lk, false).changed() {
            *changed = true;
        }
        let own = !self.settings.gemini_cli.trim().is_empty();
        self.cli_note(ui, pos2(fr.right() + 12.0, fr.center().y), bh, lk, id, GEMINI_ID, "Gemini CLI", own);
        *y += row_h;
        ui.painter().text(
            pos2(x_label, *y + bh * 0.5),
            Align2::LEFT_CENTER,
            tr("Usan sus CLI con tu cuenta; las conversaciones son las suyas."),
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
    /// Las casillas de «Este proyecto», pulsadas de verdad.
    #[test]
    fn lo_de_este_proyecto() {
        let d = std::env::temp_dir().join(format!("cid-proy-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let mut app = App::new_window(&ctx, d.clone(), 1);
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 600.0))), events, ..Default::default() };
            let mut y = 0.0;
            let mut out = ctx.run_ui(input, |ui| {
                let lk = app.look();
                app.project_settings(ui, &mut y, 10.0, 200.0, 30.0, 40.0, &lk, Id::unique("t"));
            });
            out.textures_delta.clear();
            (y, app.project())
        };
        // La carpeta, tres casillas (la de las capturas, si se puede) y dos órdenes.
        assert_eq!(frame(vec![]).0, if crate::screen::can_hide() { 240.0 } else { 200.0 });
        // Guardar los turnos enciende también comprobarlos.
        let at = pos2(210.0, 95.0);
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![b(true)]);
        frame(vec![b(false)]);
        let p = frame(vec![]).1;
        assert_eq!((p.check, p.commits), (Some(true), true));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Para usar una herramienta de Cid no hace falta leer JSON.
    #[test]
    fn el_permiso_de_las_de_cid() {
        let ask = |input: Value| {
            let a = Ask::new("1".into(), &json!({"tool_name": "mcp__cid-editor__type_text", "display_name": "cid-editor - Teclado (MCP)", "input": input}));
            (a.title, a.detail)
        };
        assert_eq!(ask(json!({"text": "hola"})), ("Escribir en el programa  hola".into(), String::new()));
        // Lo que no cabe en su línea se ve entero.
        assert_eq!(ask(json!({"text": "uno\ndos"})), ("Escribir en el programa  uno".into(), "uno\ndos".into()));
    }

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

    /// El razonamiento, la lista de tareas, las órdenes y el contexto usado.
    #[test]
    fn ideas_de_claude_code() {
        let mut a = AgentState::default();
        a.handle(&json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m", "permissionMode": "plan", "slash_commands": ["compact", "context", "__oculta"]}));
        assert_eq!(a.slash, vec!["compact", "context"]);
        assert_eq!(a.mode_live.as_deref(), Some("plan"));
        a.handle(&json!({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "thinking"}}}));
        a.handle(&json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "thinking_delta", "thinking": "A ver"}}}));
        a.handle(&json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hola"}}}));
        assert_eq!(a.msgs.len(), 2);
        assert_eq!((a.msgs[0].role, a.msgs[0].text.as_str(), a.msgs[0].streaming), (Role::Thinking, "A ver", false));
        assert_eq!((a.msgs[1].role, a.msgs[1].text.as_str()), (Role::Assistant, "Hola"));
        a.handle(&json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "t1", "name": "TodoWrite", "input": {"todos": [
            {"content": "Compilar", "status": "completed", "activeForm": "Compilando"},
            {"content": "Probar", "status": "in_progress", "activeForm": "Probando"}]}}]}}));
        assert_eq!(a.todos.len(), 2);
        assert_eq!((a.todos[1].status.as_str(), a.todos[1].active.as_str()), ("in_progress", "Probando"));
        assert_eq!(a.activity, "TodoWrite");
        a.handle(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": "cid-ctx-1", "response": {"totalTokens": 34807, "maxTokens": 1000000, "percentage": 3}}}));
        assert_eq!((a.ctx_used, a.ctx_max, a.ctx_pct), (34807, 1000000, 3.0));
        a.handle(&json!({"type": "result", "total_cost_usd": 0.1}));
        assert!(a.activity.is_empty() && a.turn_done);
    }

    /// El plan aprobado queda en el proyecto, lo haya preguntado Cid o no.
    #[test]
    fn plan_aprobado() {
        let d = std::env::temp_dir().join(format!("cid-plan-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, d.clone(), 1);
        app.settings.agent_active = String::new();
        app.agent.cur.clear();
        let file = d.join(crate::plan::FILE);
        let use_ = |id: &str, plan: &str| json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": "ExitPlanMode", "input": {"plan": plan}}]}});
        let ask = |id: &str, plan: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": "can_use_tool", "tool_name": "ExitPlanMode", "tool_use_id": id, "input": {"plan": plan}}});
        let end = |id: &str, bad: bool| json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": bad, "content": "x"}]}});
        let one = "# Plan: uno\n\n- [ ] A · prueba: `a`";
        app.agent.handle(&use_("p1", one));
        app.agent.handle(&ask("r1", one));
        app.agent.answer(AskAct::Deny);
        app.agent.handle(&end("p1", true));
        app.agent_tick();
        assert!(!file.exists());
        app.agent.handle(&use_("p2", one));
        app.agent.handle(&ask("r2", one));
        app.agent.answer(AskAct::Allow);
        app.agent_tick();
        assert_eq!((app.plan.goals.len(), app.plan.title.as_str()), (1, "uno"));
        // Lo que llega después es el mismo: no se guarda otra vez.
        app.agent.handle(&end("p2", false));
        app.agent_tick();
        assert!(!d.join(".cid/planes").exists());
        // Y sin preguntar.
        app.agent.handle(&use_("p3", "# Plan: dos\n\n- [ ] B · prueba: `b`"));
        app.agent.handle(&end("p3", false));
        app.agent_tick();
        assert_eq!((app.plan.title.as_str(), app.plan.goals.len()), ("dos", 2));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Si el agente se cierra a medias, se dice por qué; si ya había acabado, no.
    #[cfg(unix)]
    #[test]
    fn si_se_cierra_a_medias() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("cid-cierra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cli = d.join("claude.sh");
        for (end, want) in [("kill -9 $$", "por falta de memoria"), ("kill -15 $$", "(señal 15)"), ("exit 3", "con un error (3)"), ("exit 0", "antes de acabar"), ("echo '{\"type\":\"result\",\"subtype\":\"success\"}'; exit 0", ""), ("echo se acabó >&2; exit 1", "se acabó")] {
            std::fs::write(&cli, format!("#!/bin/sh\nread -r l; {end}\n")).unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            let ctx = egui::Context::default();
            let mut app = App::new_window(&ctx, d.clone(), 1);
            app.settings.ask_trust = false;
            app.settings.agent_notify = false;
            app.settings.agent_next_prompt = false;
            app.settings.agent_editor_tools = false;
            app.settings.agent_pdf_tools = false;
            app.settings.agent_active = String::new();
            app.agent.cur.clear();
            app.settings.agent_cli = cli.to_string_lossy().into_owned();
            app.agent.input = "haz algo".into();
            app.send_to_agent(&ctx);
            let start = std::time::Instant::now();
            while app.agent.rx.is_some() {
                assert!(start.elapsed() < Duration::from_secs(20), "{end}: sigue ahí");
                app.agent_tick();
                std::thread::sleep(Duration::from_millis(5));
            }
            let errors: Vec<&str> = app.agent.msgs.iter().filter(|m| m.role == Role::Error).map(|m| m.text.as_str()).collect();
            match want {
                "" => assert!(errors.is_empty(), "{errors:?}"),
                w => assert!(errors.len() == 1 && errors[0].contains(w) && errors[0].contains("escribe «sigue»") != (w == "se acabó"), "{end}: {errors:?}"),
            }
            assert!(!app.agent.running);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Lo escrito mientras trabaja se le da al acabar, pasa a la conversación
    /// cuando lo coge y, contestado, el agente deja de trabajar.
    #[cfg(unix)]
    #[test]
    fn lo_escrito_mientras_trabaja() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("cid-cola-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cli = d.join("claude.sh");
        // Devuelve cada mensaje como lo hace la CLI, y acaba el turno.
        let script = "while read -r l; do case \"$l\" in *'\"type\":\"user\"'*) echo \"{\\\"isReplay\\\":true,${l#?}\"; sleep 0.2; echo '{\"type\":\"result\",\"subtype\":\"success\"}';; esac; done";
        std::fs::write(&cli, format!("#!/bin/bash\n{script}\n")).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, d.clone(), 1);
        app.settings.ask_trust = false;
        app.settings.agent_notify = false;
        app.settings.agent_editor_tools = false;
        app.settings.agent_pdf_tools = false;
        app.settings.agent_active = String::new();
        app.agent.cur.clear();
        app.settings.agent_cli = cli.to_string_lossy().into_owned();
        for text in ["uno", "dos"] {
            app.agent.input = text.into();
            app.send_to_agent(&ctx);
        }
        assert_eq!(app.agent.queued.len(), 1);
        let start = std::time::Instant::now();
        while app.agent.running && start.elapsed() < Duration::from_secs(10) {
            app.agent_tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        let said: Vec<&str> = app.agent.msgs.iter().filter(|m| m.role == Role::User).map(|m| m.text.as_str()).collect();
        assert_eq!((said, app.agent.queued.len(), app.agent.running), (vec!["uno", "dos"], 0, false));
        app.agent.kill();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn next_prompt_from_claude() {
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, std::env::temp_dir(), 1);
        app.settings.agent_next_prompt = true;
        app.agent.cur.clear();
        app.agent.handle(&json!({"type": "result"}));
        assert!(app.shown_next_prompt().is_none());
        app.agent.handle(&json!({"type": "prompt_suggestion", "suggestion": " haz el commit "}));
        assert_eq!(app.shown_next_prompt(), Some("haz el commit"));
        // Ni trabajando, ni con algo escrito, ni apagado en Ajustes.
        app.agent.running = true;
        assert!(app.shown_next_prompt().is_none());
        app.agent.running = false;
        app.agent.input = "x".into();
        assert!(app.shown_next_prompt().is_none());
        app.agent.input.clear();
        app.settings.agent_next_prompt = false;
        assert!(app.shown_next_prompt().is_none());
        app.settings.agent_next_prompt = true;
        app.accept_next_prompt();
        assert_eq!(app.agent.input, "haz el commit");
        assert!(app.agent.next_prompt.is_none() && app.agent.caret_end);
        // El turno siguiente (o cerrar la CLI) borra la de antes.
        app.agent.next_prompt = Some("vieja".into());
        app.agent.handle(&json!({"type": "result"}));
        assert!(app.agent.next_prompt.is_none());
        app.agent.next_prompt = Some("vieja".into());
        app.agent.kill();
        assert!(app.agent.next_prompt.is_none());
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
    fn herramientas_con_icono() {
        use crate::widgets::Icon;
        assert_eq!(tool_parts("Edit  ~/p/src/a.rs"), ("Edit", "~/p/src/a.rs", ""));
        assert_eq!(tool_parts("! ls\n   a\n   b"), ("!", "ls", "   a\n   b"));
        assert_eq!(tool_parts("TodoWrite"), ("TodoWrite", "", ""));
        let k = |l: &str| {
            let (i, v, p) = tool_kind(l);
            (i, v, p)
        };
        assert_eq!(k("Read"), (Icon::Eye, "Leer".to_string(), true));
        assert_eq!(k("Bash"), (Icon::Terminal, "Orden".to_string(), false));
        assert_eq!(k("Editar"), (Icon::Edit, "Editar".to_string(), true));
        assert_eq!(k("mcp__x__y").0, Icon::Hammer);
        assert_eq!((k("ExitPlanMode").1, k("AskUserQuestion").1), ("Plan".to_string(), "Pregunta".to_string()));
        // Las rutas: relativas al proyecto; solo si existen.
        let dir = std::env::temp_dir().join(format!("cid-tool-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "x").unwrap();
        assert_eq!(tool_path("src/a.rs, src/b.rs", &dir), Some(dir.join("src/a.rs")));
        assert_eq!(tool_path("src/nada.rs", &dir), None);
        assert_eq!(tool_path("src/*.rs", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cola_editable() {
        let mut a = AgentState::default();
        a.queued.push(("u1".into(), "uno".into()));
        a.queued.push(("u2".into(), "dos\n[a.rs]".into()));
        a.held.push(("u1".into(), json!({"type": "user", "uuid": "u1"})));
        a.held.push(("u2".into(), json!({"type": "user", "uuid": "u2"})));
        a.drafts.insert("u1".into(), Draft { text: "uno".into(), ..Default::default() });
        a.drafts.insert("u2".into(), Draft { text: "dos".into(), attached: vec![PathBuf::from("a.rs")], ..Default::default() });
        // Quitar uno devuelve cómo se escribió, con sus adjuntos.
        let d = a.unqueue("u2").unwrap();
        assert_eq!((d.text.as_str(), d.attached.len()), ("dos", 1));
        assert_eq!(a.queued.len(), 1);
        assert!(a.unqueue("u2").is_none());
        // Mandado ya: deja de poderse editar, pero sigue en la cola hasta que lo lea.
        a.send_now("u1");
        assert!(a.held.is_empty() && !a.drafts.contains_key("u1") && a.queued.len() == 1);
        assert!(a.unqueue("u1").is_none());
        // Al leerlo pasa a la conversación.
        a.handle(&json!({"type": "user", "isReplay": true, "uuid": "u1", "message": {"content": "uno"}}));
        assert!(a.queued.is_empty() && a.msgs.last().is_some_and(|m| m.text == "uno"));
        // Lo retenido se le da al acabar el turno.
        a.held.push(("u3".into(), json!({})));
        a.drafts.insert("u3".into(), Draft::default());
        a.handle(&json!({"type": "result", "session_id": "s", "is_error": false}));
        assert!(a.held.is_empty() && a.drafts.is_empty());
    }

    #[test]
    fn punto_de_corte() {
        let f = std::env::temp_dir().join(format!("cid-cut-{}.jsonl", std::process::id()));
        let lines = [
            json!({"type": "user", "uuid": "u1", "message": {"content": "uno"}}),
            json!({"type": "assistant", "uuid": "a1", "message": {"content": [{"type": "text", "text": "vale"}]}}),
            json!({"type": "user", "uuid": "t1", "message": {"content": [{"type": "tool_result", "content": "x"}]}}),
            json!({"type": "assistant", "uuid": "a2", "message": {"content": [{"type": "text", "text": "hecho"}]}}),
            json!({"type": "user", "uuid": "u2", "message": {"content": [{"type": "text", "text": "[Cid] Fichero: a.rs"}, {"type": "text", "text": "dos"}]}}),
            json!({"type": "assistant", "uuid": "a3", "message": {"content": [{"type": "text", "text": "ok"}]}}),
        ];
        std::fs::write(&f, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        // El primero: de cero; el segundo: tras la última respuesta antes de él.
        assert_eq!(cut_point_in(&f, 0, "uno"), Some(None));
        assert_eq!(cut_point_in(&f, 1, "dos\n[a.rs]"), Some(Some("a2".into())));
        // Si la cuenta no cuadra, el más cercano con ese texto.
        assert_eq!(cut_point_in(&f, 5, "dos"), Some(Some("a2".into())));
        assert_eq!(cut_point_in(&f, 1, "otro"), None);
        let _ = std::fs::remove_file(&f);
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
        // Con el visto bueno a lo que solo mira, esa ni se enseña; borrar, sí.
        #[cfg(unix)]
        {
            a.auto_read = Some(std::env::temp_dir());
            a.handle(&json!({"type":"control_request","request_id":"r4","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls -la | head -3"}}}));
            assert!(a.ask.is_none());
            a.handle(&json!({"type":"control_request","request_id":"r5","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"rm -rf x"}}}));
            assert_eq!(a.ask.as_ref().unwrap().id, "r5");
            a.answer(AskAct::Deny);
        }
        // Las ventanas de uso.
        a.handle(&json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","unifiedWindows":{"seven_day":{"utilization":0.03,"resetsAt":7,"status":"allowed"}}}}));
        assert_eq!(a.limits["seven_day"].utilization, Some(0.03));
        a.handle(&json!({"type":"result","session_id":"s","is_error":false}));
        assert!(a.turn_done);
        // Lo escrito mientras trabaja: entra cuando la CLI lo devuelve, y el
        // turno no acaba mientras quede algo en la cola.
        a.turn_done = false;
        a.queued.push(("u-1".into(), "y también esto".into()));
        a.handle(&json!({"type":"result","session_id":"s","is_error":false}));
        assert!(!a.turn_done);
        a.handle(&json!({"type":"user","isReplay":true,"uuid":"u-1","message":{"role":"user","content":"y también esto"}}));
        assert!(a.queued.is_empty() && a.msgs.last().is_some_and(|m| m.role == Role::User && m.text == "y también esto"));
        a.handle(&json!({"type":"result","session_id":"s","is_error":false}));
        assert!(a.turn_done);
        assert_eq!(btw_question("/btw ¿qué es X?").as_deref(), Some("¿qué es X?"));
        assert_eq!(btw_question("/btwx"), None);
        assert_eq!(btw_question("/btw   ").as_deref(), Some(""));
        let u = new_uuid();
        assert!(u.len() == 36 && u.as_bytes()[14] == b'4' && u != new_uuid());
    }
}
