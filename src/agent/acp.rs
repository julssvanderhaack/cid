//! GitHub Copilot, OpenCode y Gemini (Antigravity y Gemini CLI) en la barra
//! del agente, igual que Claude: su CLI (`copilot --acp`, `opencode acp`,
//! `agy acp`, `gemini --acp`) se queda abierta y se le habla por el Agent
//! Client Protocol (JSON-RPC, una línea por mensaje). Lo que
//! cuenta (el texto y lo que razona trozo a trozo, las herramientas, la
//! lista de tareas, el contexto usado) va a la misma conversación que la de
//! Claude, y lo que pide (permiso para una orden o para cambiar un fichero)
//! se contesta con los mismos botones.
//!
//! El protocolo, tal como lo hablan:
//! - `initialize` y, después, `session/new` o `session/load` (retomar una
//!   conversación: la vuelven a contar entera).
//! - `session/prompt` con el mensaje; mientras trabaja manda
//!   `session/update` (texto, razonamiento, herramientas, plan, uso) y pide
//!   permiso con `session/request_permission`. Las preguntas se reciben por
//!   `elicitation/create` y siempre esperan la decisión del usuario.
//! - `session/set_config_option` cambia el modo y, en Copilot, si se
//!   permite todo sin preguntar; en OpenCode, también el modelo y el
//!   esfuerzo (a Copilot se le dicen al lanzarlo).
//!
//! Diferencias de OpenCode: sus modos son «build» y «plan»; no tiene
//! «permitir todo» (con «Todo, sin preguntar» se le contesta que sí aquí),
//! pide permiso según su propia configuración (`permission` en su
//! `opencode.json`; por defecto no pregunta), y de una herramienta cuenta
//! primero solo el nombre y después lo que hace.
//!
//! Antigravity va como OpenCode (el modelo, el razonamiento y el modo son
//! opciones de la sesión). Gemini CLI los cambia con `session/set_model` y
//! `session/set_mode`, no manda `rawInput` (la orden es el título) ni sabe
//! listar sus conversaciones: se leen de `~/.gemini`. A los dos se les dice
//! solo si están en «plan»: lo que se permite sin preguntar lo contesta Cid,
//! que así sabe siempre qué han cambiado.

use super::*;
use std::collections::VecDeque;

/// Los modos de Copilot, con este prefijo.
const MODE_URL: &str = "https://agentclientprotocol.com/protocol/session-modes#";

/// Con quién se habla.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Who {
    #[default]
    Copilot,
    OpenCode,
    Antigravity,
    Gemini,
}

impl Who {
    fn of(id: &str) -> Self {
        match id {
            OPENCODE_ID => Who::OpenCode,
            ANTIGRAVITY_ID => Who::Antigravity,
            GEMINI_ID => Who::Gemini,
            _ => Who::Copilot,
        }
    }

    /// Google: Antigravity o Gemini CLI.
    fn google(self) -> bool {
        matches!(self, Who::Antigravity | Who::Gemini)
    }

    /// El modelo y el esfuerzo son opciones de la sesión (a Copilot se le
    /// dicen al lanzarlo; Gemini CLI tiene su propia petición).
    fn by_options(self) -> bool {
        matches!(self, Who::OpenCode | Who::Antigravity)
    }

    /// Cómo llama a la opción del esfuerzo.
    fn effort_id(self) -> &'static str {
        if self == Who::Antigravity { "thought_level" } else { "effort" }
    }

    /// Su modo para un modo de Cid, si no tiene «permitir todo» (Copilot sí).
    fn mode(self, mode: &str) -> &'static str {
        match (self, mode) {
            (_, "plan") => "plan",
            (Who::OpenCode, _) => "build",
            _ => "default",
        }
    }

    /// Qué hacer si no hay sesión iniciada.
    fn login_hint(self) -> &'static str {
        match self {
            Who::Copilot => "Inicia sesión en Copilot: ejecuta «copilot login» en la terminal.",
            Who::OpenCode => "Inicia sesión en OpenCode: ejecuta «opencode auth login» en la terminal.",
            Who::Antigravity => "Inicia sesión en Antigravity: ejecuta «agy login» en la terminal.",
            Who::Gemini => "Inicia sesión en Gemini CLI: ejecuta «gemini» en la terminal. Es para cuentas de empresa y claves de API: con una cuenta personal de Google, elige Antigravity.",
        }
    }
}

/// El mensaje de un error que llega envuelto en JSON, a veces dos veces (así
/// manda Gemini CLI los de Google).
fn plain_error(e: &str) -> String {
    let mut out = e.trim().to_string();
    for _ in 0..4 {
        let Ok(v) = serde_json::from_str::<Value>(&out) else { break };
        let v = v.get(0).unwrap_or(&v);
        let Some(m) = v["error"]["message"].as_str().or(v["message"].as_str()) else { break };
        out = m.trim().to_string();
    }
    out
}

/// Cómo va la conversación con la CLI.
#[derive(Default)]
pub(crate) struct Acp {
    /// El número de la próxima petición nuestra.
    next: u64,
    /// La carpeta del proyecto (va en `session/new` y `session/load`).
    cwd: PathBuf,
    init_id: Option<u64>,
    open_id: Option<u64>,
    /// Se está retomando una conversación (`session/load`).
    loading: bool,
    /// Lo que repite Copilot al retomarla se enseña (se ha abierto del
    /// historial) o se calla (se ha vuelto a lanzar la CLI en mitad de una).
    replay_shown: bool,
    pub(crate) show_replay: bool,
    prompt_id: Option<u64>,
    /// La sesión ya está abierta.
    ready: bool,
    /// El primer mensaje, mientras se abre la sesión.
    first: Option<Vec<Value>>,
    /// Lo escrito mientras trabaja: va en cuanto acabe el turno.
    queue: VecDeque<(String, Vec<Value>)>,
    /// Cómo estaban los ficheros que va a cambiar cada herramienta.
    snaps: HashMap<String, Vec<(PathBuf, Option<String>)>>,
    /// Los modelos que ofrece la cuenta: (id, nombre, descripción).
    pub(crate) models: Vec<(String, String, String)>,
    /// El modo de permisos de Cid con que se trabaja.
    mode: String,
    /// Lo que se le ha pedido (modo, permitir todo): hasta que lo confirme,
    /// lo que diga de antes no cambia los ajustes.
    expect: Option<(String, String)>,
    who: Who,
    /// El modelo y el esfuerzo de Ajustes (OpenCode: se le dicen al abrir).
    model: String,
    effort: String,
    /// Lo que se ve de cada herramienta: su mensaje y lo que se sabe de
    /// ella (OpenCode lo cuenta en dos veces).
    tool_msgs: HashMap<String, (usize, Value)>,
    /// OpenCode: el cambio de modelo pedido (el esfuerzo va después: cada
    /// modelo tiene los suyos).
    model_id: Option<u64>,
}

impl Acp {
    /// Para una CLI nueva (los modelos de la misma se recuerdan).
    pub(crate) fn reset(&mut self) {
        let models = std::mem::take(&mut self.models);
        let who = self.who;
        *self = Acp { models, who, ..Default::default() };
    }
}

/// El modo y el «permitir todo» de Copilot para un modo de Cid.
fn copilot_mode(mode: &str) -> (String, String) {
    let m = if mode == "plan" { "plan" } else { "agent" };
    let all = if mode == "bypassPermissions" { "on" } else { "off" };
    (format!("{MODE_URL}{m}"), all.to_string())
}

/// De los esfuerzos que ofrece, el que más se parece al de Cid.
fn pick_effort(want: &str, offered: &[String]) -> Option<String> {
    let tries: &[&str] = match want {
        "low" => &["low", "minimal"],
        "medium" => &["medium", "default"],
        "high" => &["high"],
        "xhigh" => &["xhigh", "max", "high"],
        "max" => &["max", "xhigh", "high"],
        _ => &[],
    };
    tries.iter().find(|t| offered.iter().any(|o| o == *t)).map(|t| t.to_string())
}

/// Los valores que ofrece una opción de `configOptions`.
fn option_values(opts: &[Value], id: &str) -> Vec<(String, String)> {
    let Some(o) = opts.iter().find(|o| o["id"] == id) else { return vec![] };
    o["options"].as_array().into_iter().flatten().filter_map(|x| Some((x["value"].as_str()?.to_string(), x["name"].as_str().unwrap_or("").to_string()))).collect()
}

/// Los modelos que da `opencode models`: uno por línea, `proveedor/modelo`.
pub(crate) fn models_from_list(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let id = line.trim();
        if id.is_empty() || id.starts_with('#') {
            continue;
        }
        let (provider, name) = id.split_once('/').unwrap_or(("", id));
        let desc = match provider {
            "opencode-go" => "OpenCode Go",
            "opencode" => "OpenCode API",
            _ => provider,
        };
        if !out.iter().any(|m| m.0 == id) {
            out.push((id.to_string(), name.to_string(), desc.to_string()));
        }
    }
    out
}

/// Le pregunta a `opencode models` qué modelos ofrece la cuenta, sin abrir
/// una conversación: así se pueden elegir desde el principio, también los
/// del plan de OpenCode.
pub(crate) fn list_models(cli: &str, root: &Path) -> Vec<(String, String, String)> {
    let Some(cli) = find_agent_cli(OPENCODE_ID, cli) else { return vec![] };
    let mut cmd = crate::sys::command(&cli);
    cmd.arg("models").current_dir(root);
    match crate::sys::output_limited(&mut cmd, Duration::from_secs(5), 1 << 20) {
        Ok((out, _)) if out.status.success() => models_from_list(&String::from_utf8_lossy(&out.stdout)),
        _ => vec![],
    }
}

/// El nombre de lo que hace una herramienta, según su clase.
pub(super) fn kind_label(kind: &str) -> String {
    tr(match kind {
        "read" => "Leer",
        "edit" => "Editar",
        "delete" => "Borrar",
        "move" => "Mover",
        "search" => "Buscar",
        "execute" => "Orden",
        "think" => "Pensar",
        "fetch" => "Web",
        "switch_mode" => "Cambiar de modo",
        _ => "Herramienta",
    })
    .into_owned()
}

/// Como mucho 14 líneas de 200 caracteres.
pub(super) fn cut(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: String = lines.iter().take(14).map(|l| l.chars().take(200).collect::<String>()).collect::<Vec<_>>().join("\n");
    if lines.len() > 14 {
        out.push_str(&format!("\n… (+{})", lines.len() - 14));
    }
    out
}

/// El texto de un bloque de contenido (`{"type": "text", "text": …}`).
fn block_text(c: &Value) -> &str {
    c["text"].as_str().unwrap_or("")
}

/// Cómo empieza el título con que Gemini CLI pide permiso para salir del
/// modo plan; sigue el fichero en el que lo ha escrito.
const GEMINI_PLAN: &str = "Requesting plan approval for: ";

/// Lo que cuenta Gemini CLI, como lo cuentan los demás: la orden (que es el
/// título) en `rawInput`, las herramientas de Cid por su nombre y el plan
/// como un cambio de modo.
fn from_gemini(tc: &Value) -> Value {
    let mut tc = tc.clone();
    let title = tc["title"].as_str().unwrap_or("").to_string();
    let mcp = &tc["_meta"]["gemini-cli"]["mcp"];
    if mcp["server_name"] == "cid-editor" {
        tc["title"] = json!(format!("cid-editor_{}", mcp["tool_name"].as_str().unwrap_or("")));
    } else if let Some(t) = title.strip_suffix(" (cid-editor MCP Server)") {
        tc["title"] = json!(format!("cid-editor_{t}"));
    } else if let Some(p) = title.strip_prefix(GEMINI_PLAN) {
        tc["kind"] = json!("switch_mode");
        let plan = std::fs::read_to_string(p).unwrap_or_default();
        tc["content"] = json!([{"type": "content", "content": {"type": "text", "text": plan}}]);
    } else if tc["kind"] == "execute" && tc["rawInput"].is_null() && !title.is_empty() {
        tc["rawInput"] = json!({"command": title});
    }
    tc
}

/// Las líneas que cambian entre dos textos (de la primera a la última).
fn changed_lines(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let post = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let minus = a[pre..a.len() - post].iter().map(|l| format!("-{l}"));
    minus.chain(b[pre..b.len() - post].iter().map(|l| format!("+{l}"))).collect::<Vec<_>>().join("\n")
}

/// El nombre de una herramienta de las de Cid: es lo primero del título.
fn own_name(tc: &Value) -> &str {
    tc["title"].as_str().unwrap_or("").split([' ', ':', '(']).next().unwrap_or("")
}

/// Lo que se ve de una herramienta: su clase y lo que toca (la orden, el
/// fichero) o, si no, su título.
fn tool_line(tc: &Value) -> String {
    let kind = tc["kind"].as_str().unwrap_or("");
    let raw = &tc["rawInput"];
    if let Some(line) = own_line(own_name(tc), raw) {
        return line;
    }
    let arg = if kind == "execute" {
        raw["command"].as_str().map(str::to_string)
    } else {
        None
    }
    .or_else(|| tc["locations"][0]["path"].as_str().map(crate::chrome::short_path))
    .or_else(|| ["path", "fileName", "file_path", "url", "query", "pattern"].iter().find_map(|k| raw[*k].as_str()).map(crate::chrome::short_path))
    .unwrap_or_else(|| tc["title"].as_str().unwrap_or("").to_string());
    let arg: String = arg.lines().next().unwrap_or("").chars().take(120).collect();
    let label = kind_label(kind);
    if arg.is_empty() {
        label
    } else {
        format!("{label}  {arg}")
    }
}

/// Lo que se va a hacer, para decidir: la orden, el cambio o lo que pide.
fn ask_detail(tc: &Value) -> String {
    let raw = &tc["rawInput"];
    if crate::edmcp::own(own_name(tc)).is_some() {
        return super::ask_detail(own_name(tc), raw);
    }
    if let Some(c) = raw["command"].as_str() {
        return cut(c);
    }
    if let Some(d) = raw["diff"].as_str() {
        // Sin la cabecera del diff: solo las líneas que cambian.
        let body: Vec<&str> = d
            .lines()
            .filter(|l| !(l.starts_with("diff --git") || l.starts_with("index ") || l.starts_with("--- ") || l.starts_with("+++ ") || l.starts_with("create file") || l.starts_with("copilot:") || l.is_empty()))
            .collect();
        return cut(&body.join("\n"));
    }
    // Sin más datos: el cambio que enseña.
    if raw.is_null() {
        let diffs = tc["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff");
        return cut(&diffs.map(|c| changed_lines(c["oldText"].as_str().unwrap_or(""), c["newText"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"));
    }
    match raw {
        Value::String(s) => cut(s),
        Value::Object(o) if !o.is_empty() => cut(&serde_json::to_string_pretty(raw).unwrap_or_default()),
        _ => String::new(),
    }
}

/// Los ficheros que va a tocar una herramienta de edición: los que dice y
/// los de un parche (`*** Update File: …`).
fn edit_paths(tc: &Value, cwd: &Path) -> Vec<PathBuf> {
    let mut out: Vec<String> = tc["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str().map(str::to_string)).collect();
    let raw = &tc["rawInput"];
    for k in ["path", "fileName", "file_path"] {
        if let Some(p) = raw[k].as_str() {
            out.push(p.to_string());
        }
    }
    let patch = raw.as_str().or_else(|| raw["patch"].as_str()).or_else(|| raw["input"].as_str()).unwrap_or("");
    for l in patch.lines() {
        for pre in ["*** Update File: ", "*** Add File: ", "*** Delete File: ", "*** Move to: "] {
            if let Some(p) = l.strip_prefix(pre) {
                out.push(p.trim().to_string());
            }
        }
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    for p in out {
        let p = PathBuf::from(p);
        let p = if p.is_absolute() { p } else { cwd.join(p) };
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    paths
}

/// Las conversaciones de Copilot en esta carpeta (las guarda en
/// `~/.copilot/session-state/<id>/workspace.yaml`), de la más nueva a la
/// más vieja.
pub(crate) fn list_history(root: &Path) -> Vec<Conv> {
    let Some(home) = crate::sys::home() else { return vec![] };
    let base = std::env::var_os("COPILOT_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".copilot"));
    let Ok(rd) = std::fs::read_dir(base.join("session-state")) else { return vec![] };
    let root_c = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut out = Vec::new();
    for e in rd.flatten() {
        let dir = e.path();
        let Ok(yaml) = std::fs::read_to_string(dir.join("workspace.yaml")) else { continue };
        let (mut id, mut cwd, mut name) = (String::new(), String::new(), String::new());
        let lines: Vec<&str> = yaml.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let Some((k, v)) = l.split_once(':') else { continue };
            if k.starts_with(' ') {
                continue;
            }
            let mut v = v.trim().to_string();
            // Un texto largo puede ir en las líneas siguientes (`name: >-`).
            if v.starts_with('>') || v.starts_with('|') {
                v = lines[i + 1..].iter().take_while(|n| n.starts_with(' ')).map(|n| n.trim()).collect::<Vec<_>>().join(" ");
            }
            let v = unquote(&v);
            match k {
                "id" => id = v,
                "cwd" => cwd = v,
                "name" | "summary" if name.is_empty() => name = v,
                _ => {}
            }
        }
        if id.is_empty() || name.trim().is_empty() {
            continue;
        }
        let same = Path::new(&cwd) == root || std::fs::canonicalize(&cwd).is_ok_and(|c| c == root_c);
        if !same {
            continue;
        }
        let when = std::fs::metadata(dir.join("events.jsonl")).or_else(|_| std::fs::metadata(dir.join("workspace.yaml"))).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        let title: String = name.lines().next().unwrap_or("").chars().take(120).collect();
        out.push(Conv { id, title, when });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

/// Habla un momento con una CLI (JSON-RPC, una línea por mensaje): le
/// manda `first` y, con cada respuesta, `next` dice qué más mandarle (None:
/// ya está). Como mucho 20 s; después se para.
pub(super) fn oneshot(mut cmd: std::process::Command, first: Vec<Value>, mut next: impl FnMut(&Value) -> Option<Vec<Value>>) {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return };
    let (Some(mut stdin), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
        crate::sys::kill_tree(&mut child);
        return;
    };
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });
    let mut send = |vs: &[Value]| vs.iter().all(|v| writeln!(stdin, "{v}").and_then(|_| stdin.flush()).is_ok());
    let end = Instant::now() + Duration::from_secs(20);
    if send(&first) {
        while let Ok(v) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            // Solo las respuestas (no lo que cuenta ni lo que pide).
            if v.get("method").is_some() || v.get("id").is_none_or(Value::is_null) {
                continue;
            }
            match next(&v) {
                Some(more) if send(&more) => {}
                _ => break,
            }
        }
    }
    crate::sys::kill_tree(&mut child);
    let _ = child.wait();
}

/// Las conversaciones de Gemini CLI en esta carpeta. En `~/.gemini` hay una
/// carpeta por proyecto (`projects.json` dice cuál es la de cada uno), con un
/// fichero por conversación y una línea por mensaje.
pub(crate) fn list_gemini_history(root: &Path) -> Vec<Conv> {
    let Some(home) = std::env::var_os("GEMINI_CLI_HOME").map(PathBuf::from).or_else(crate::sys::home) else { return vec![] };
    gemini_history_in(&home.join(".gemini"), root)
}

fn gemini_history_in(base: &Path, root: &Path) -> Vec<Conv> {
    let Some(projects) = std::fs::read_to_string(base.join("projects.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return vec![] };
    let root_c = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let same = |p: &str| Path::new(p) == root || std::fs::canonicalize(p).is_ok_and(|c| c == root_c);
    let Some(dir) = projects["projects"].as_object().into_iter().flatten().find(|(p, _)| same(p)).and_then(|(_, d)| d.as_str()) else { return vec![] };
    let mut out: Vec<Conv> = Vec::new();
    for e in std::fs::read_dir(base.join("tmp").join(dir).join("chats")).into_iter().flatten().flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(f) = std::fs::File::open(&path) else { continue };
        let mut lines = BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok());
        let Some(head) = lines.next() else { continue };
        let Some(id) = head["sessionId"].as_str().filter(|_| head["kind"].as_str().is_none_or(|k| k == "main")) else { continue };
        // El título, lo primero que se le pidió (sin lo que añaden Gemini y Cid).
        let title = lines.filter(|v| v["type"] == "user").find_map(|v| {
            let parts: Vec<&str> = match &v["content"] {
                Value::String(s) => vec![s],
                c => c.as_array().into_iter().flatten().map(block_text).collect(),
            };
            let t = parts.into_iter().map(str::trim).find(|t| !t.is_empty() && !t.starts_with("<session_context>") && !t.starts_with("[Cid] "))?;
            Some(t.lines().next()?.chars().take(120).collect::<String>())
        });
        let Some(title) = title else { continue };
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        out.push(Conv { id: id.to_string(), title, when });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

/// Las conversaciones de OpenCode o de Antigravity en esta carpeta: se le
/// preguntan a él (`session/list`), sin las que aún no tienen título.
pub(crate) fn list_acp_history(agent: &str, cli: &str, root: &Path) -> Vec<Conv> {
    let Some(cli) = find_agent_cli(agent, cli) else { return vec![] };
    let mut cmd = crate::sys::command(&cli);
    cmd.arg("acp").current_dir(root);
    let cwd = root.to_string_lossy().into_owned();
    let list = |id: u64, cursor: Option<&str>| {
        let mut p = json!({"cwd": cwd});
        if let Some(c) = cursor {
            p["cursor"] = json!(c);
        }
        json!({"jsonrpc": "2.0", "id": id, "method": "session/list", "params": p})
    };
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "cid", "version": env!("CARGO_PKG_VERSION")}}});
    let mut out: Vec<Conv> = Vec::new();
    let mut n = 1;
    oneshot(cmd, vec![init], |v| {
        n += 1;
        for se in v["result"]["sessions"].as_array().into_iter().flatten() {
            let (Some(id), Some(title)) = (se["sessionId"].as_str(), se["title"].as_str()) else { continue };
            // Las que no han llegado a empezar se llaman «New session - <fecha>».
            if title.trim().is_empty() || title.starts_with("New session - ") || out.iter().any(|c| c.id == id) {
                continue;
            }
            let when = se["updatedAt"].as_str().and_then(parse_iso).map(|t| UNIX_EPOCH + Duration::from_secs(t.max(0) as u64)).unwrap_or(UNIX_EPOCH);
            out.push(Conv { id: id.to_string(), title: title.lines().next().unwrap_or("").chars().take(120).collect(), when });
        }
        // Las primeras páginas bastan (las más nuevas).
        let cursor = v["result"]["nextCursor"].as_str();
        if n == 2 {
            Some(vec![list(n, None)])
        } else if n <= 6 && cursor.is_some() {
            Some(vec![list(n, cursor)])
        } else {
            None
        }
    });
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

/// Un valor de YAML sin sus comillas.
fn unquote(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        serde_json::from_str::<String>(v).unwrap_or_else(|_| v[1..v.len() - 1].to_string())
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].replace("''", "'")
    } else {
        v.to_string()
    }
}

impl AgentState {
    /// Una petición a la CLI: devuelve su número (None si no se pudo escribir).
    fn acp_send(&mut self, method: &str, params: Value) -> Option<u64> {
        self.acp.next += 1;
        let id = self.acp.next;
        self.write_line(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).then_some(id)
    }

    /// Contesta a lo que ha pedido la CLI.
    fn acp_result(&mut self, id: &Value, result: Value) {
        self.write_line(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// Recién lanzada la CLI: se presenta (lo demás sigue al contestar).
    pub(crate) fn acp_begin(&mut self, cwd: PathBuf, key: &Key) {
        let show = self.acp.show_replay;
        // Los modelos que se recuerdan son los del mismo agente.
        let who = Who::of(&self.cur);
        if self.acp.who != who {
            self.acp.models.clear();
        }
        self.acp.who = who;
        self.acp.reset();
        self.acp.show_replay = show;
        self.acp.cwd = cwd;
        self.acp.mode = key.1.clone();
        self.acp.model = key.0.clone();
        self.acp.effort = key.3.clone();
        self.acp.init_id = self.acp_send(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "elicitation": {"form": {}}},
                "clientInfo": {"name": "cid", "version": env!("CARGO_PKG_VERSION")},
            }),
        );
    }

    /// Quita de la cola un mensaje que aún no se le ha mandado.
    pub(crate) fn acp_unqueue(&mut self, uuid: &str) -> bool {
        let n = self.acp.queue.len();
        self.acp.queue.retain(|q| q.0 != uuid);
        self.acp.queue.len() != n
    }

    /// Un mensaje para Copilot: se manda ya o, si aún se abre la sesión o
    /// está trabajando, en cuanto pueda. False si la CLI no lo coge.
    pub(crate) fn acp_prompt(&mut self, uuid: String, blocks: Vec<Value>) -> bool {
        if !self.acp.ready {
            if self.acp.first.is_none() && self.acp.queue.is_empty() && !self.queued.iter().any(|q| q.0 == uuid) {
                self.acp.first = Some(blocks);
            } else {
                self.acp.queue.push_back((uuid, blocks));
            }
            return true;
        }
        if self.acp.prompt_id.is_some() {
            self.acp.queue.push_back((uuid, blocks));
            return true;
        }
        self.acp_send_prompt(blocks)
    }

    fn acp_send_prompt(&mut self, blocks: Vec<Value>) -> bool {
        let Some(s) = self.session.clone() else { return false };
        self.acp.prompt_id = self.acp_send("session/prompt", json!({"sessionId": s, "prompt": blocks}));
        self.got_delta = false;
        self.acp.prompt_id.is_some()
    }

    /// OpenCode: cambia el modelo de la sesión abierta (y el de las
    /// siguientes), sin esperar al próximo mensaje.
    pub(crate) fn acp_set_model(&mut self, model: &str) {
        self.acp.model = model.to_string();
        let Some(s) = self.session.clone().filter(|_| self.acp.ready) else { return };
        self.acp.model_id = self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": "model", "value": model}));
        self.model_seen = model.to_string();
    }

    /// Vuelve a preguntar a OpenCode sus modelos (la lista de la cuenta
    /// puede cambiar) y conserva los nombres que ya se sabían.
    pub(crate) fn refresh_opencode_models(&mut self, cli: &str, root: &Path) {
        let mut models = acp::list_models(cli, root);
        if models.is_empty() {
            return;
        }
        let known = std::mem::take(&mut self.acp.models);
        for (id, name, desc) in models.iter_mut() {
            if let Some((_, kname, kdesc)) = known.iter().find(|m| m.0 == *id) {
                if !kname.is_empty() {
                    *name = kname.clone();
                }
                if !kdesc.is_empty() {
                    *desc = kdesc.clone();
                }
            }
        }
        self.acp.models = models;
    }

    /// Le dice el modo de permisos (agente o plan, y si se permite todo).
    pub(crate) fn acp_set_mode(&mut self, mode: &str) {
        self.acp.mode = mode.to_string();
        let Some(s) = self.session.clone().filter(|_| self.acp.ready) else { return };
        if self.acp.who == Who::Gemini {
            // No contesta con cómo ha quedado: no hay nada que esperar.
            self.acp_send("session/set_mode", json!({"sessionId": s, "modeId": self.acp.who.mode(mode)}));
            return;
        }
        if self.acp.who != Who::Copilot {
            let m = self.acp.who.mode(mode);
            self.acp.expect = Some((m.into(), "off".into()));
            self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": "mode", "value": m}));
            return;
        }
        let (m, all) = copilot_mode(mode);
        self.acp.expect = Some((m.clone(), all.clone()));
        self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": "mode", "value": m}));
        self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": "allow_all", "value": all}));
    }

    /// Contesta a una petición de permiso con la opción que toca.
    pub(super) fn acp_answer(&mut self, ask: Ask, act: AskAct) {
        let id: Value = serde_json::from_str(&ask.id).unwrap_or(Value::Null);
        if let Some(form) = &ask.form {
            let Some(result) = form.response(matches!(act, AskAct::Allow)) else {
                self.ask = Some(ask);
                return;
            };
            self.acp_result(&id, result);
            return;
        }
        let want = match act {
            AskAct::Allow => "allow_once",
            AskAct::Always => "allow_always",
            _ => "reject_once",
        };
        let opts: Vec<&Value> = ask.input["options"].as_array().into_iter().flatten().collect();
        let pick = opts.iter().find(|o| o["kind"] == want).or_else(|| opts.iter().find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(&want[..5])))).and_then(|o| o["optionId"].as_str());
        let outcome = match pick {
            Some(o) => json!({"outcome": "selected", "optionId": o}),
            None => json!({"outcome": "cancelled"}),
        };
        self.acp_result(&id, json!({"outcome": outcome}));
        // Aprobado el plan, Gemini CLI se pone a trabajar sin decir que ha
        // cambiado de modo.
        if self.acp.who == Who::Gemini && ask.tool == "ExitPlanMode" && want != "reject_once" {
            self.acp_mode_seen("default".into(), "off".into());
        }
        if want == "reject_once" {
            self.msgs.push(Msg { role: Role::Info, text: format!("{} {}", tr("No permitido:"), ask.title), streaming: false });
        }
    }

    /// No al plan, con lo que hay que cambiar: va en el próximo mensaje.
    pub(super) fn acp_plan_answer(&mut self, ask: Ask, text: &str) {
        self.acp_answer(ask, AskAct::Deny);
        let shown = format!("{} {text}", tr("Cambios en el plan:"));
        let uuid = new_uuid();
        self.queued.push((uuid.clone(), shown));
        self.acp_prompt(uuid, vec![json!({"type": "text", "text": format!("El usuario quiere cambios en el plan antes de empezar: {text}")})]);
    }

    /// Un mensaje de la CLI.
    pub(crate) fn handle_acp(&mut self, v: &Value) {
        if let Some(m) = v["method"].as_str() {
            if v.get("id").is_some_and(|i| !i.is_null()) {
                self.acp_request(m, v);
            } else if m == "session/update" {
                self.acp_update(&v["params"]["update"]);
            }
            return;
        }
        let Some(id) = v["id"].as_u64() else { return };
        let err = v.get("error").filter(|e| !e.is_null()).map(|e| plain_error(e["message"].as_str().unwrap_or("error")));
        let r = &v["result"];
        if Some(id) == self.acp.init_id {
            self.acp.init_id = None;
            match err {
                Some(e) => self.acp_failed(e),
                None => self.acp_open(),
            }
        } else if Some(id) == self.acp.open_id {
            self.acp.open_id = None;
            match err {
                // La conversación no se puede retomar: una nueva.
                Some(_) if self.acp.loading => {
                    self.acp.loading = false;
                    self.session = None;
                    self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
                    self.msgs.push(Msg { role: Role::Info, text: tr("No se ha podido retomar esa conversación: empiezo una nueva.").into_owned(), streaming: false });
                    self.acp_open();
                }
                Some(e) => self.acp_failed(e),
                None => self.acp_opened(r),
            }
        } else if Some(id) == self.acp.prompt_id {
            self.acp.prompt_id = None;
            if let Some(e) = err {
                self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
            } else {
                match r["stopReason"].as_str() {
                    Some("max_tokens") => self.msgs.push(Msg { role: Role::Info, text: tr("Se ha quedado sin sitio para contestar.").into_owned(), streaming: false }),
                    Some("refusal") => self.msgs.push(Msg { role: Role::Info, text: tr("No ha querido contestar a esto.").into_owned(), streaming: false }),
                    _ => {}
                }
            }
            self.acp_turn_end();
        } else if let Some(e) = err {
            // Lo demás (cambiar el modo…): solo si falla.
            self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
        } else if let Some(opts) = r["configOptions"].as_array() {
            // OpenCode contesta con cómo han quedado las opciones (y no lo
            // cuenta aparte).
            let opts = opts.clone();
            if Some(id) == self.acp.model_id {
                self.acp.model_id = None;
                self.acp_effort(&opts);
            }
            self.acp_update(&json!({"sessionUpdate": "config_option_update", "configOptions": opts}));
        }
    }

    /// OpenCode: el esfuerzo de Ajustes, si el modelo tiene uno parecido.
    fn acp_effort(&mut self, opts: &[Value]) {
        let key = self.acp.who.effort_id();
        let efforts: Vec<String> = option_values(opts, key).into_iter().map(|x| x.0).collect();
        let cur = opts.iter().find(|o| o["id"] == key).and_then(|o| o["currentValue"].as_str());
        if let Some(e) = pick_effort(&self.acp.effort, &efforts).filter(|e| Some(e.as_str()) != cur) {
            let s = self.session.clone().unwrap_or_default();
            self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": key, "value": e}));
        }
    }

    /// Abre la sesión: retoma la de ahora o empieza una.
    fn acp_open(&mut self) {
        let cwd = self.acp.cwd.to_string_lossy().into_owned();
        // Las herramientas de PDF de Cid, si están activadas.
        let mut servers: Vec<Value> = self.pdf_mcp.iter().map(|exe| json!({"name": "cid-pdf", "command": exe, "args": ["--mcp-pdf"], "env": []})).collect();
        servers.extend(self.editor_mcp.iter().map(|(exe, f)| json!({"name": "cid-editor", "command": exe, "args": ["--mcp-editor", f], "env": []})));
        self.acp.open_id = match self.session.clone() {
            Some(s) => {
                self.acp.loading = true;
                self.acp.replay_shown = self.acp.show_replay;
                self.acp_send("session/load", json!({"sessionId": s, "cwd": cwd, "mcpServers": servers}))
            }
            None => self.acp_send("session/new", json!({"cwd": cwd, "mcpServers": servers})),
        };
    }

    /// La sesión está abierta: el modo de permisos y lo que esperaba.
    fn acp_opened(&mut self, r: &Value) {
        if let Some(s) = r["sessionId"].as_str() {
            self.session = Some(s.to_string());
        }
        self.acp.ready = true;
        self.acp.loading = false;
        if std::mem::take(&mut self.acp.replay_shown) {
            self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
            for m in &mut self.msgs {
                m.streaming = false;
            }
        }
        self.acp.show_replay = false;
        let mut models: Vec<(String, String, String)> = Vec::new();
        for m in r["models"]["availableModels"].as_array().into_iter().flatten() {
            let id = m["modelId"].as_str().unwrap_or("").to_string();
            if !id.is_empty() && !models.iter().any(|x| x.0 == id) {
                models.push((id, m["name"].as_str().unwrap_or("").to_string(), m["description"].as_str().unwrap_or("").to_string()));
            }
        }
        if !models.is_empty() {
            self.acp.models = models;
        }
        if let Some(m) = r["models"]["currentModelId"].as_str() {
            self.model_seen = m.to_string();
        }
        // OpenCode los da como opciones de la sesión (y el modelo, el modo y
        // el esfuerzo se cambian por ahí).
        let opts = r["configOptions"].as_array().cloned().unwrap_or_default();
        let offered = option_values(&opts, "model");
        if !offered.is_empty() {
            self.acp.models = offered.iter().map(|(v, n)| (v.clone(), n.clone(), String::new())).collect();
        }
        let current = |id: &str| opts.iter().find(|o| o["id"] == id).and_then(|o| o["currentValue"].as_str()).map(str::to_string);
        if let Some(m) = current("model") {
            self.model_seen = m;
        }
        let model = self.acp.model.clone();
        if self.acp.who == Who::Gemini && !model.is_empty() && self.model_seen != model {
            let s = self.session.clone().unwrap_or_default();
            self.acp_send("session/set_model", json!({"sessionId": s, "modelId": model}));
            self.model_seen = model;
        } else if self.acp.who.by_options() {
            let s = self.session.clone().unwrap_or_default();
            if !model.is_empty() && current("model").as_deref() != Some(model.as_str()) {
                self.acp.model_id = self.acp_send("session/set_config_option", json!({"sessionId": s, "configId": "model", "value": model}));
                self.model_seen = model;
            } else {
                self.acp_effort(&opts);
            }
        }
        let mode = self.acp.mode.clone();
        let change = if self.acp.who.google() {
            // El suyo de ahora puede ser otro (el de sus ajustes, o el de la
            // conversación que se retoma).
            r["modes"]["currentModeId"].as_str().is_none_or(|m| m != self.acp.who.mode(&mode))
        } else {
            mode != "default" && mode != "acceptEdits" && !(self.acp.who == Who::OpenCode && mode == "bypassPermissions")
        };
        if change {
            self.acp_set_mode(&mode);
        }
        match self.acp.first.take() {
            Some(b) => {
                if !self.acp_send_prompt(b) {
                    let e = tr(&format!("No se pudo hablar con {}", self.name())).into_owned();
                    self.acp_failed(e);
                }
            }
            None => self.acp_turn_end(),
        }
    }

    /// No arranca (sin sesión iniciada, sin red…): se dice y se para.
    fn acp_failed(&mut self, e: String) {
        let low = e.to_lowercase();
        let text = if low.contains("auth") || low.contains("login") || low.contains("sign in") || low.contains("token") || low.contains("api key") {
            format!("{e}\n{}", tr(self.acp.who.login_hint()))
        } else {
            e
        };
        self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
        self.msgs.push(Msg { role: Role::Error, text, streaming: false });
        self.acp.first = None;
        self.acp.queue.clear();
        self.turn_done = true;
    }

    /// Ha acabado el turno: lo siguiente de la cola o esperar.
    fn acp_turn_end(&mut self) {
        for m in &mut self.msgs {
            m.streaming = false;
        }
        self.activity.clear();
        self.ask = None;
        self.ask_queue.clear();
        self.touched = true;
        while let Some((uuid, blocks)) = self.acp.queue.pop_front() {
            // Lo que esperaba en la cola pasa ya a la conversación.
            self.drafts.remove(&uuid);
            if let Some(k) = self.queued.iter().position(|q| q.0 == uuid) {
                let (_, text) = self.queued.remove(k);
                self.msgs.push(Msg { role: Role::User, text, streaming: false });
            }
            if self.acp_send_prompt(blocks) {
                return;
            }
        }
        self.turn_done = true;
    }

    /// Lo que pide la CLI.
    fn acp_request(&mut self, method: &str, v: &Value) {
        if method == "elicitation/create" {
            let p = &v["params"];
            let Some(form) = form::Form::parse(p) else {
                self.acp_result(&v["id"], json!({"action": "cancel"}));
                return;
            };
            for m in &mut self.msgs {
                m.streaming = false;
            }
            self.push_ask(Ask {
                id: v["id"].to_string(),
                tool: "AskUserQuestion".into(),
                title: p["message"].as_str().unwrap_or("").into(),
                detail: String::new(),
                input: Value::Null,
                reviewed: false,
                suggestions: Value::Null,
                questions: vec![],
                form: Some(form),
                cmd: None,
                plain: false,
            });
            return;
        }
        if method != "session/request_permission" {
            self.write_line(&json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "Cid no sabe hacer esto"}}));
            return;
        }
        let p = &v["params"];
        let fixed = (self.acp.who == Who::Gemini).then(|| from_gemini(&p["toolCall"]));
        let tc = fixed.as_ref().unwrap_or(&p["toolCall"]);
        let kind = tc["kind"].as_str().unwrap_or("");
        let tid = tc["toolCallId"].as_str().unwrap_or("").to_string();
        if matches!(kind, "edit" | "delete" | "move") {
            self.acp_snapshot(&tid, tc);
        }
        let options = p["options"].clone();
        // «Editar solo»: los cambios de ficheros no se preguntan; «Todo, sin
        // preguntar» (OpenCode no lo tiene): nada.
        let auto = (self.acp.mode == "acceptEdits" && kind == "edit") || (self.acp.mode == "bypassPermissions" && kind != "switch_mode");
        if auto {
            if let Some(o) = options.as_array().into_iter().flatten().find(|o| o["kind"] == "allow_once").and_then(|o| o["optionId"].as_str()) {
                self.acp_result(&v["id"], json!({"outcome": {"outcome": "selected", "optionId": o}}));
                return;
            }
        }
        for m in &mut self.msgs {
            m.streaming = false;
        }
        let always = options.as_array().is_some_and(|o| o.iter().any(|o| o["kind"] == "allow_always"));
        let (tool, input) = if kind == "switch_mode" {
            // Salir del modo plan: el plan, para aprobarlo.
            let plan = tc["content"].as_array().into_iter().flatten().map(|c| block_text(&c["content"])).collect::<Vec<_>>().join("\n");
            ("ExitPlanMode".to_string(), json!({"options": options, "plan": plan}))
        } else if crate::edmcp::own(own_name(tc)).is_some() {
            (own_name(tc).to_string(), json!({"options": options}))
        } else {
            (kind_label(kind), json!({"options": options}))
        };
        let title = tool_line(tc);
        let detail = if tool == "ExitPlanMode" { cut(input["plan"].as_str().unwrap_or("")) } else { ask_detail(tc) };
        // La orden, tal cual la va a ejecutar, y si es en la carpeta del proyecto.
        let raw = &tc["rawInput"];
        let cmd = (kind == "execute").then(|| raw["command"].as_str().map(str::to_string)).flatten();
        let dir = ["cwd", "workdir"].iter().find_map(|k| raw[*k].as_str());
        let plain = cmd.is_some() && dir.is_none_or(|d| Path::new(d) == self.acp.cwd);
        let ask = Ask { form: None, cmd, plain, id: v["id"].to_string(), tool, title, detail, input, reviewed: false, suggestions: if always { json!(["always"]) } else { Value::Null }, questions: vec![] };
        self.push_ask(ask);
    }

    /// Cómo están los ficheros que va a tocar (para poder deshacerlo).
    fn acp_snapshot(&mut self, tid: &str, tc: &Value) {
        let paths = edit_paths(tc, &self.acp.cwd);
        let list = self.acp.snaps.entry(tid.to_string()).or_default();
        for p in paths {
            if !list.iter().any(|(q, _)| *q == p) {
                let before = std::fs::read_to_string(&p).ok();
                list.push((p, before));
            }
        }
    }

    /// Lo que cuenta mientras trabaja.
    fn acp_update(&mut self, u: &Value) {
        // Al volver a lanzar la CLI en mitad de una conversación, lo que
        // repite ya está en pantalla.
        let quiet = self.acp.loading && !self.acp.replay_shown;
        let replay = self.acp.loading && self.acp.replay_shown;
        let fixed = (self.acp.who == Who::Gemini && u["sessionUpdate"] == "tool_call").then(|| from_gemini(u));
        let u = fixed.as_ref().unwrap_or(u);
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" if !quiet => {
                let t = block_text(&u["content"]);
                if self.msgs.last().is_some_and(|m| m.role == Role::Thinking) {
                    if let Some(m) = self.msgs.last_mut() {
                        m.streaming = false;
                    }
                }
                if !t.is_empty() {
                    self.got_delta = true;
                    self.activity.clear();
                    self.push_text(t);
                }
            }
            "agent_thought_chunk" if !quiet => {
                let t = block_text(&u["content"]);
                match self.msgs.last_mut() {
                    Some(m) if m.role == Role::Thinking && m.streaming => m.text.push_str(t),
                    _ => {
                        for m in &mut self.msgs {
                            m.streaming = false;
                        }
                        self.msgs.push(Msg { role: Role::Thinking, text: t.to_string(), streaming: true });
                    }
                }
                self.activity.clear();
            }
            // Solo al retomar: lo que escribió el usuario (sin el contexto de Cid).
            "user_message_chunk" if replay => {
                let t = block_text(&u["content"]);
                if t.trim().is_empty() || t.starts_with("[Cid] ") {
                    return;
                }
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                self.msgs.push(Msg { role: Role::User, text: t.to_string(), streaming: false });
            }
            "tool_call" if !quiet => {
                let tid = u["toolCallId"].as_str().unwrap_or("").to_string();
                if matches!(u["kind"].as_str(), Some("edit" | "delete" | "move")) && !replay {
                    self.acp_snapshot(&tid, u);
                }
                let line = tool_line(u);
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                if u["kind"] != "think" {
                    self.msgs.push(Msg { role: Role::Tool, text: line.clone(), streaming: false });
                    self.acp.tool_msgs.insert(tid, (self.msgs.len() - 1, u.clone()));
                }
                self.activity = line;
                self.acp_touch(u, u["status"] == "pending");
                if matches!(u["status"].as_str(), Some("completed" | "failed")) {
                    self.acp_tool_done(u, replay);
                }
            }
            "tool_call_update" if !quiet => {
                self.acp_tool_more(u, replay);
                if matches!(u["status"].as_str(), Some("completed" | "failed")) {
                    self.acp_tool_done(u, replay);
                }
            }
            "plan" if !quiet => {
                self.todos = u["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| Todo { text: e["content"].as_str().unwrap_or("").to_string(), status: e["status"].as_str().unwrap_or("pending").to_string(), active: String::new() })
                    .filter(|t| !t.text.is_empty())
                    .collect();
                self.todos_open = !self.todos.is_empty();
            }
            "usage_update" => {
                self.ctx_used = u["used"].as_u64().unwrap_or(self.ctx_used);
                self.ctx_max = u["size"].as_u64().unwrap_or(self.ctx_max);
                self.ctx_pct = if self.ctx_max > 0 { self.ctx_used as f64 * 100.0 / self.ctx_max as f64 } else { 0.0 };
            }
            "available_commands_update" => {
                let slash: Vec<String> = u["availableCommands"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).map(str::to_string).collect();
                if !slash.is_empty() {
                    self.slash = slash;
                }
            }
            "config_option_update" => {
                let opts = u["configOptions"].as_array().cloned().unwrap_or_default();
                let val = |id: &str| opts.iter().find(|o| o["id"] == id).and_then(|o| o["currentValue"].as_str()).map(str::to_string);
                if let Some(m) = val("model") {
                    self.model_seen = m;
                }
                // OpenCode no tiene «permitir todo».
                if let Some(m) = val("mode") {
                    self.acp_mode_seen(m, val("allow_all").unwrap_or_else(|| "off".into()));
                }
            }
            "current_mode_update" => {
                if let Some(m) = u["currentModeId"].as_str() {
                    self.acp_mode_seen(m.to_string(), "off".into());
                }
            }
            _ => {}
        }
    }

    /// El modo en que dice estar: si lo ha cambiado él (al aprobar un plan),
    /// pasa a Ajustes.
    fn acp_mode_seen(&mut self, mode: String, all: String) {
        if !self.acp.ready {
            return;
        }
        if let Some(e) = &self.acp.expect {
            if e.0 == mode && e.1 == all {
                self.acp.expect = None;
            }
            return;
        }
        let cur = self.acp.mode.clone();
        let cur = cur.as_str();
        let live = if mode.ends_with("#autopilot") || all == "on" {
            "bypassPermissions"
        } else if mode.ends_with("#plan") || mode == "plan" {
            "plan"
        } else if cur == "plan" || (cur == "bypassPermissions" && self.acp.who == Who::Copilot) {
            "default"
        } else {
            cur
        };
        if live != cur {
            self.acp.mode = live.to_string();
            self.mode_live = Some(live.to_string());
        }
    }

    /// Apunta si puede cambiar ficheros. `soon`: aún puede faltar qué orden es.
    fn acp_touch(&mut self, tc: &Value, soon: bool) {
        match (tc["kind"].as_str().unwrap_or(""), tc["rawInput"]["command"].as_str()) {
            ("read" | "search" | "fetch" | "think", _) => {}
            _ if crate::edmcp::own(own_name(tc)).is_some_and(|t| crate::edmcp::READ_ONLY.contains(&t)) => {}
            ("execute", Some(c)) => self.ran.push(c.to_string()),
            ("execute", None) if soon => {}
            _ => self.acted = true,
        }
    }

    /// Lo que se sabe después de una herramienta (OpenCode, al empezar, solo
    /// dice su nombre): su línea se rehace y, si va a cambiar ficheros, se
    /// apunta cómo están.
    fn acp_tool_more(&mut self, u: &Value, replay: bool) {
        let Some(tid) = u["toolCallId"].as_str() else { return };
        let Some((idx, tc)) = self.acp.tool_msgs.get_mut(tid) else { return };
        for k in ["title", "kind"] {
            if u[k].as_str().is_some_and(|x| !x.is_empty()) {
                tc[k] = u[k].clone();
            }
        }
        if u["rawInput"].as_object().is_some_and(|o| !o.is_empty()) || u["rawInput"].is_string() {
            tc["rawInput"] = u["rawInput"].clone();
        }
        if u["locations"].as_array().is_some_and(|l| !l.is_empty()) {
            tc["locations"] = u["locations"].clone();
        }
        let (idx, tc) = (*idx, tc.clone());
        let line = tool_line(&tc);
        if let Some(m) = self.msgs.get_mut(idx).filter(|m| m.role == Role::Tool) {
            m.text = line.clone();
        }
        let running = !matches!(u["status"].as_str(), Some("completed" | "failed"));
        if running {
            self.activity = line;
            self.acp_touch(&tc, false);
        }
        if running && !replay && matches!(tc["kind"].as_str(), Some("edit" | "delete" | "move")) {
            self.acp_snapshot(tid, &tc);
        }
    }

    /// Una herramienta ha acabado: si ha fallado, se dice; si ha cambiado
    /// ficheros, se apunta cómo estaban (para «Deshacer desde aquí»).
    fn acp_tool_done(&mut self, u: &Value, replay: bool) {
        let tid = u["toolCallId"].as_str().unwrap_or("");
        let snaps = self.acp.snaps.remove(tid).unwrap_or_default();
        self.touched = true;
        if u["status"] == "failed" {
            let t = u["content"].as_array().into_iter().flatten().map(|c| block_text(&c["content"])).find(|t| !t.trim().is_empty()).map(str::to_string).or_else(|| u["rawOutput"]["content"].as_str().map(str::to_string)).unwrap_or_default();
            let first: String = t.lines().next().unwrap_or("").chars().take(200).collect();
            if !first.is_empty() {
                self.msgs.push(Msg { role: Role::Error, text: first, streaming: false });
            }
            return;
        }
        if replay {
            return;
        }
        let turn = self.msgs.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
        let mut done: Vec<PathBuf> = Vec::new();
        for (path, before) in snaps {
            let now = std::fs::read_to_string(&path).ok();
            if now != before {
                done.push(path.clone());
                self.changes.push(Change { turn, path, before });
            }
        }
        // Sin foto de antes (se permitió sin preguntar): del diff que cuenta.
        for c in u["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff") {
            let Some(p) = c["path"].as_str() else { continue };
            let path = PathBuf::from(p);
            if done.contains(&path) {
                continue;
            }
            let (old, new) = (c["oldText"].as_str().unwrap_or(""), c["newText"].as_str().unwrap_or(""));
            let Ok(now) = std::fs::read_to_string(&path) else { continue };
            let before = if old.is_empty() && now == new {
                Some(None)
            } else if !new.is_empty() && now.matches(new).count() == 1 {
                Some(Some(now.replacen(new, old, 1)))
            } else {
                None
            };
            if let Some(before) = before {
                self.changes.push(Change { turn, path, before });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AgentState {
        let mut a = AgentState { cur: COPILOT_ID.into(), ..Default::default() };
        a.acp.ready = true;
        a.session = Some("s".into());
        a
    }

    #[test]
    fn texto_razonamiento_y_herramientas() {
        let mut a = state();
        let up = |u: Value| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": u}});
        a.handle_acp(&up(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Pienso"}})));
        a.handle_acp(&up(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": " más"}})));
        a.handle_acp(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hola"}})));
        a.handle_acp(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": " mundo"}})));
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "execute", "title": "ls", "status": "pending", "rawInput": {"command": "ls -la"}})));
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed", "content": [{"type": "content", "content": {"type": "text", "text": "no existe\nmás"}}]})));
        a.handle_acp(&up(json!({"sessionUpdate": "plan", "entries": [{"content": "Uno", "status": "completed", "priority": "high"}, {"content": "Dos", "status": "in_progress", "priority": "high"}]})));
        a.handle_acp(&up(json!({"sessionUpdate": "usage_update", "used": 500, "size": 1000})));
        let roles: Vec<Role> = a.msgs.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::Thinking, Role::Assistant, Role::Tool, Role::Error]);
        assert_eq!(a.msgs[0].text, "Pienso más");
        assert_eq!(a.msgs[1].text, "Hola mundo");
        assert!(a.msgs[2].text.ends_with("ls -la"));
        assert_eq!(a.msgs[3].text, "no existe");
        assert_eq!(a.todos.len(), 2);
        assert_eq!(a.todos[1].status, "in_progress");
        assert_eq!(a.ctx_pct.round() as u64, 50);
    }

    /// Las herramientas de Cid salen por lo que hacen, y mirar no es tocar.
    #[test]
    fn las_de_cid() {
        let mut a = state();
        let mut call = |id: &str, title: &str, kind: &str, input: Value| {
            let u = json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": title, "kind": kind, "status": "in_progress", "rawInput": input});
            a.handle_acp(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": u}}));
            (a.msgs.last().unwrap().text.clone(), a.acted, a.ran.len())
        };
        assert_eq!(call("1", "cid-editor-diagnostics", "other", json!({"path": "a.c"})), ("Ver los errores  a.c".into(), false, 0));
        assert_eq!(call("2", "ls", "execute", json!({"command": "ls"})).2, 1);
        assert!(!call("3", "a.c", "read", json!({"path": "a.c"})).1);
        assert_eq!(call("4", "cid-editor_debug", "other", json!({"action": "next"})), ("Depurar: línea siguiente".into(), true, 1));
        // El permiso, igual: sin su nombre interno ni el JSON.
        a.handle_acp(&json!({"jsonrpc": "2.0", "id": 1, "method": "session/request_permission", "params": {"sessionId": "s", "options": [], "toolCall": {"toolCallId": "5", "kind": "other", "title": "cid-editor-click", "rawInput": {"x": 1, "y": 2}}}}));
        let ask = a.ask.take().unwrap();
        assert_eq!((ask.title.as_str(), ask.detail.as_str()), ("Pulsar en el programa  1, 2", ""));
        assert!(crate::edmcp::own(&ask.tool).is_some());
    }

    #[test]
    fn preguntas_acp_con_permisos_automaticos() {
        let mut a = state();
        a.acp.mode = "bypassPermissions".into();
        let req = |id: &str| json!({"jsonrpc":"2.0","id":id,"method":"elicitation/create","params":{
            "mode":"form","sessionId":"s","message":"¿Qué proyecto?",
            "requestedSchema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}
        }});
        a.handle_acp(&req("primera"));
        a.handle_acp(&req("segunda"));
        let ask = a.ask.take().unwrap();
        assert_eq!(ask.title, "¿Qué proyecto?");
        assert!(ask.form.is_some());
        a.acp_answer(ask, AskAct::Allow);
        let ask = a.ask.take().unwrap();
        a.acp_answer(ask, AskAct::Deny);
        assert!(a.ask.is_none());
        assert_eq!(a.ask_queue.len(), 1);
        a.acp_turn_end();
        assert!(a.ask_queue.is_empty());
    }

    #[test]
    fn permisos_en_cola_y_con_su_opcion() {
        let mut a = state();
        let opts = json!([{"optionId": "a1", "kind": "allow_once"}, {"optionId": "a2", "kind": "allow_always"}, {"optionId": "r1", "kind": "reject_once"}]);
        let req = |id: u64, cmd: &str| json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {"sessionId": "s", "toolCall": {"toolCallId": format!("t{id}"), "kind": "execute", "title": cmd, "rawInput": {"command": cmd}}, "options": opts}});
        a.handle_acp(&req(0, "make"));
        a.handle_acp(&req(1, "make install"));
        let ask = a.ask.take().unwrap();
        assert_eq!(ask.id, "0");
        assert_eq!(ask.detail, "make");
        assert!(ask.suggestions.is_array());
        assert_eq!(a.ask_queue.len(), 1);
        // Sin CLI no se escribe nada, pero se elige bien y se apunta el «no».
        a.acp_answer(ask, AskAct::Deny);
        assert_eq!(a.msgs.last().unwrap().role, Role::Info);
    }

    #[test]
    fn deshacer_lo_que_edita() {
        let dir = std::env::temp_dir().join(format!("cid-acp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("a.txt");
        std::fs::write(&f, "antes\n").unwrap();
        let mut a = state();
        a.acp.cwd = dir.clone();
        a.msgs.push(Msg { role: Role::User, text: "cámbialo".into(), streaming: false });
        let patch = format!("*** Begin Patch\n*** Update File: {}\n@@\n-antes\n+después\n*** Add File: nuevo.txt\n+x\n*** End Patch\n", f.display());
        let up = |u: Value| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": u}});
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "e1", "kind": "edit", "title": "apply_patch", "status": "pending", "rawInput": patch})));
        std::fs::write(&f, "después\n").unwrap();
        std::fs::write(dir.join("nuevo.txt"), "x\n").unwrap();
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed"})));
        assert_eq!(a.changes.len(), 2);
        assert_eq!(a.changes[0].before.as_deref(), Some("antes\n"));
        assert_eq!(a.changes[1].before, None);
        // Sin foto: del diff.
        std::fs::write(&f, "uno dos\n").unwrap();
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "e2", "status": "completed", "content": [{"type": "diff", "path": f.to_string_lossy(), "oldText": "uno", "newText": "uno dos"}]})));
        assert_eq!(a.changes.len(), 3);
        assert_eq!(a.changes[2].before.as_deref(), Some("uno\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn el_modo_que_cambia_el() {
        let mut a = state();
        a.acp.mode = "plan".into();
        let up = |m: &str, all: &str| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": {"sessionUpdate": "config_option_update", "configOptions": [{"id": "mode", "currentValue": format!("{MODE_URL}{m}")}, {"id": "allow_all", "currentValue": all}]}}});
        // Lo que se le pidió no cuenta hasta que lo confirma.
        a.acp.expect = Some((format!("{MODE_URL}plan"), "off".into()));
        a.handle_acp(&up("agent", "off"));
        assert_eq!(a.mode_live, None);
        a.handle_acp(&up("plan", "off"));
        assert_eq!(a.mode_live, None);
        // Aprobado el plan, vuelve a agente.
        a.handle_acp(&up("agent", "off"));
        assert_eq!(a.mode_live.as_deref(), Some("default"));
    }

    #[test]
    fn opencode_cuenta_las_herramientas_en_dos_veces() {
        let mut a = state();
        a.cur = OPENCODE_ID.into();
        a.acp.who = Who::OpenCode;
        let up = |u: Value| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": u}});
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "execute", "title": "shell", "status": "pending", "rawInput": {}})));
        assert!(a.msgs[0].text.ends_with("shell"));
        a.handle_acp(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "in_progress", "kind": "execute", "title": "cat hola.txt", "rawInput": {"command": "cat hola.txt"}})));
        assert!(a.msgs[0].text.ends_with("cat hola.txt"));
        assert_eq!(a.msgs.len(), 1);
    }

    #[test]
    fn opencode_modelos_modo_y_esfuerzo() {
        let mut a = state();
        a.cur = OPENCODE_ID.into();
        a.acp.who = Who::OpenCode;
        a.acp.ready = false;
        a.acp.open_id = Some(2);
        a.acp.mode = "bypassPermissions".into();
        a.acp.effort = "medium".into();
        a.handle_acp(&json!({"jsonrpc": "2.0", "id": 2, "result": {"sessionId": "s2", "configOptions": [
            {"id": "model", "currentValue": "x/b", "options": [{"value": "x/a", "name": "A"}, {"value": "x/b", "name": "B"}]},
            {"id": "effort", "currentValue": "default", "options": [{"value": "low"}, {"value": "high"}, {"value": "default"}]},
            {"id": "mode", "currentValue": "build", "options": [{"value": "build"}, {"value": "plan"}]}]}}));
        assert_eq!(a.session.as_deref(), Some("s2"));
        assert_eq!(a.acp.models.len(), 2);
        assert_eq!(a.model_seen, "x/b");
        // «Todo, sin preguntar» se queda aunque diga que está en «build»…
        let up = |m: &str| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": {"sessionUpdate": "config_option_update", "configOptions": [{"id": "mode", "currentValue": m}]}}});
        a.handle_acp(&up("build"));
        assert_eq!(a.mode_live, None);
        // …y si pasa él solo a «plan», se ve.
        a.handle_acp(&up("plan"));
        assert_eq!(a.mode_live.as_deref(), Some("plan"));
        // Y lo que pide se contesta solo.
        a.acp.mode = "bypassPermissions".into();
        let opts = json!([{"optionId": "a1", "kind": "allow_once"}, {"optionId": "r1", "kind": "reject_once"}]);
        a.handle_acp(&json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission", "params": {"sessionId": "s", "toolCall": {"toolCallId": "t", "kind": "execute", "rawInput": {"command": "rm x"}}, "options": opts}}));
        assert!(a.ask.is_none());
        assert_eq!(pick_effort("medium", &["low".into(), "default".into()]).as_deref(), Some("default"));
        assert_eq!(pick_effort("xhigh", &["low".into(), "max".into()]).as_deref(), Some("max"));
        assert_eq!(pick_effort("", &["low".into()]), None);
    }

    /// Lo que se le escribe a la CLI, sin CLI: el orden de las peticiones.
    fn abierta(who: &str, mode: &str, opened: Value) -> AgentState {
        let mut a = state();
        a.cur = who.into();
        a.acp.who = Who::of(who);
        a.acp.ready = false;
        a.acp.open_id = Some(2);
        a.acp.mode = mode.into();
        a.acp.effort = "high".into();
        a.handle_acp(&json!({"jsonrpc": "2.0", "id": 2, "result": opened}));
        a
    }

    #[test]
    fn antigravity_modelos_modo_y_permisos() {
        let mut a = abierta(ANTIGRAVITY_ID, "plan", json!({"sessionId": "s2",
            "models": {"currentModelId": "gemini-4-neon-high", "availableModels": [{"modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)"}]},
            "modes": {"currentModeId": "default"},
            "configOptions": [
                {"id": "model", "currentValue": "gemini-4-neon", "options": [{"value": "gemini-4-neon", "name": "Gemini 4 Neon"}, {"value": "gemini-4-carbon", "name": "Gemini 4 Carbon"}]},
                {"id": "thought_level", "currentValue": "low", "options": [{"value": "low"}, {"value": "high"}]},
                {"id": "mode", "currentValue": "default", "options": [{"value": "default"}, {"value": "plan"}]}]}));
        // Los modelos, sin repetirlos con cada nivel de razonamiento.
        assert_eq!(a.acp.models.len(), 2);
        assert_eq!(a.model_seen, "gemini-4-neon");
        // El plan se le pide, y hasta que lo confirme no se toca el ajuste.
        assert_eq!(a.acp.expect, Some(("plan".into(), "off".into())));
        let up = |m: &str| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s2", "update": {"sessionUpdate": "current_mode_update", "currentModeId": m}}});
        a.handle_acp(&up("plan"));
        assert_eq!(a.mode_live, None);
        a.handle_acp(&up("default"));
        assert_eq!(a.mode_live.as_deref(), Some("default"));
        // Si ya está en el que toca, no se le dice nada.
        let a = abierta(ANTIGRAVITY_ID, "acceptEdits", json!({"sessionId": "s2", "modes": {"currentModeId": "default"}}));
        assert_eq!(a.acp.expect, None);
    }

    #[test]
    fn gemini_ordenes_planes_y_herramientas() {
        let mut a = abierta(GEMINI_ID, "default", json!({"sessionId": "s2", "models": {"currentModelId": "auto", "availableModels": [{"modelId": "auto", "name": "Auto"}]}, "modes": {"currentModeId": "default"}}));
        assert_eq!((a.acp.models.len(), a.model_seen.as_str()), (1, "auto"));
        let opts = json!([{"optionId": "proceed_always", "kind": "allow_always"}, {"optionId": "proceed_once", "kind": "allow_once"}, {"optionId": "cancel", "kind": "reject_once"}]);
        let req = |tc: Value| json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission", "params": {"sessionId": "s2", "toolCall": tc, "options": opts}});
        // La orden es el título.
        a.handle_acp(&req(json!({"toolCallId": "1", "kind": "execute", "title": "rm -r build", "content": []})));
        let ask = a.ask.take().unwrap();
        assert_eq!((ask.cmd.as_deref(), ask.detail.as_str(), ask.plain), (Some("rm -r build"), "rm -r build", true));
        // El cambio llega con el fichero entero: se ve solo lo que cambia.
        a.handle_acp(&req(json!({"toolCallId": "2", "kind": "edit", "title": "a.c", "locations": [{"path": "/x/a.c"}], "content": [{"type": "diff", "path": "/x/a.c", "oldText": "uno\ndos\ntres\n", "newText": "uno\n2\ntres\n"}]})));
        assert_eq!(a.ask.take().unwrap().detail, "-dos\n+2");
        // Las herramientas de Cid, por su nombre.
        a.handle_acp(&req(json!({"toolCallId": "3", "kind": "other", "title": "lo que sea", "_meta": {"gemini-cli": {"mcp": {"server_name": "cid-editor", "tool_name": "run_tests"}}}})));
        assert_eq!(a.ask.take().unwrap().title, "Pasar las pruebas");
        // El plan, para aprobarlo; al hacerlo, deja de estar en ese modo.
        let f = std::env::temp_dir().join(format!("cid-plan-{}.md", std::process::id()));
        std::fs::write(&f, "# El plan\n").unwrap();
        a.acp.mode = "plan".into();
        a.handle_acp(&req(json!({"toolCallId": "4", "kind": "other", "title": format!("{GEMINI_PLAN}{}", f.display()), "content": []})));
        let _ = std::fs::remove_file(&f);
        let ask = a.ask.take().unwrap();
        assert_eq!((ask.tool.as_str(), ask.input["plan"].as_str()), ("ExitPlanMode", Some("# El plan\n")));
        a.acp_answer(ask, AskAct::Allow);
        assert_eq!(a.mode_live.as_deref(), Some("default"));
    }

    #[test]
    fn sin_sesion_dice_como_entrar() {
        for (who, err, hint) in [(ANTIGRAVITY_ID, "Authentication required", "agy login"), (GEMINI_ID, "Gemini API key is missing or not configured.", "«gemini»")] {
            let mut a = state();
            a.acp.who = Who::of(who);
            a.acp.open_id = Some(2);
            a.handle_acp(&json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32000, "message": err}}));
            let m = a.msgs.last().unwrap();
            assert!(m.role == Role::Error && m.text.contains(hint), "{}", m.text);
        }
    }

    #[test]
    fn el_error_sin_su_json() {
        let google = json!({"error": {"code": 400, "message": "API key not valid.", "status": "INVALID_ARGUMENT"}}).to_string();
        assert_eq!(plain_error(&json!({"error": {"message": google, "code": 400}}).to_string()), "API key not valid.");
        assert_eq!(plain_error("Authentication required"), "Authentication required");
        assert_eq!(plain_error("{\"otra\": 1}"), "{\"otra\": 1}");
        assert_eq!(plain_error("429"), "429");
    }

    #[test]
    fn historial_de_gemini() {
        let base = std::env::temp_dir().join(format!("cid-gemini-{}", std::process::id()));
        let root = base.join("proyecto");
        let chats = base.join("tmp").join("p").join("chats");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&chats).unwrap();
        std::fs::write(base.join("projects.json"), json!({"projects": {root.to_string_lossy(): "p", "/otro": "q"}}).to_string()).unwrap();
        let user = |t: &str| json!({"type": "user", "content": [{"text": t}]}).to_string();
        let head = |id: &str| json!({"sessionId": id, "kind": "main"}).to_string();
        std::fs::write(chats.join("a.jsonl"), [head("uno"), user("<session_context>\nx"), user("Arregla el fallo\ny más")].join("\n")).unwrap();
        // Sin nada pedido no sale.
        std::fs::write(chats.join("b.jsonl"), [head("dos"), user("<session_context>\nx")].join("\n")).unwrap();
        let l = gemini_history_in(&base, &root);
        let otra = gemini_history_in(&base, &base);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(l.iter().map(|c| (c.id.as_str(), c.title.as_str())).collect::<Vec<_>>(), [("uno", "Arregla el fallo")]);
        assert!(otra.is_empty());
    }

    #[test]
    fn modelos_de_la_cli_de_opencode() {
        let ms = models_from_list("opencode-go/gpt-6-luna\nopencode/deepseek-v4.1-flash-free\n\nopencode-go/gpt-6-luna\nmodelo-raro\n");
        assert_eq!(ms.len(), 3);
        assert_eq!(ms[0].0, "opencode-go/gpt-6-luna");
        assert_eq!(ms[0].1, "gpt-6-luna");
        assert_eq!(ms[0].2, "OpenCode Go");
        assert_eq!(ms[1].2, "OpenCode API");
        assert_eq!(ms[2].0, "modelo-raro");
        assert_eq!(ms[2].2, "");
    }

    #[test]
    fn historial_de_copilot() {
        assert_eq!(unquote("\"a \\\"b\\\"\""), "a \"b\"");
        assert_eq!(unquote("'it''s'"), "it's");
        assert_eq!(unquote("sin"), "sin");
    }
}
