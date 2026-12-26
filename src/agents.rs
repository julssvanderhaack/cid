//! Los otros agentes del panel, además de Claude: los de `agentes.json`, en
//! la carpeta de los ajustes (`%APPDATA%\cid\` en Windows, `~/.config/cid/`
//! en Linux). Ese fichero no va en el repositorio: lleva los códigos de
//! acceso. Así no hay nada de ningún agente escrito en el código:
//!
//! ```json
//! {
//!   "agentes": [
//!     {
//!       "id": "documental",
//!       "nombre": "Agente documental",
//!       "descripcion": "La documentación técnica del proyecto",
//!       "url": "https://…/mcp",
//!       "codigo": "XXXX-XXXX-XXXX-XXXX"
//!     }
//!   ]
//! }
//! ```
//!
//! Se les habla por MCP (HTTP, JSON-RPC): cada pregunta es una llamada a su
//! herramienta (`herramienta`, o la primera que ofrezca) con la pregunta, lo
//! hablado antes y lo que lleva gastado la conversación, si la herramienta
//! los admite. El código va en la cabecera `Authorization: Bearer`. Las
//! llamadas las hace `curl`, que está en Windows 10 y 11 y en Linux, y la
//! orden y el código le llegan por su entrada: no se ven en la lista de
//! procesos. Las conversaciones se guardan en `cid/agentes/<id>/` de la
//! carpeta de datos, cada una con la carpeta del proyecto en que se tuvo.

use crate::agent::{Conv, Msg, Role};
use egui::Color32;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// El color de los agentes que no dicen el suyo.
pub const DEFAULT_COLOR: Color32 = Color32::from_rgb(0x3b, 0x82, 0xd6);

/// La petición en marcha, para poder pararla desde el panel.
pub type Slot = Arc<Mutex<Option<Child>>>;

/// Un agente de `agentes.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentDef {
    pub id: String,
    pub nombre: String,
    pub descripcion: String,
    pub url: String,
    /// Va en la cabecera `Authorization: Bearer <codigo>`.
    pub codigo: String,
    /// La herramienta a la que se pregunta (vacía: la primera que ofrezca).
    pub herramienta: String,
    pub color: Color32,
}

/// Dónde está `agentes.json`.
pub fn path() -> Option<PathBuf> {
    Some(crate::sys::config_base()?.join("cid").join("agentes.json"))
}

/// Los agentes de `agentes.json` y, si algo no se entiende, el porqué. Sin
/// fichero no hay ninguno (y no es un error).
pub fn load() -> (Vec<AgentDef>, Option<String>) {
    let Some(p) = path() else { return (vec![], None) };
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (vec![], None),
        Err(e) => (vec![], Some(format!("{}: {e}", p.display()))),
    }
}

/// Lee los agentes: `{"agentes": [...]}` o directamente la lista.
pub fn parse(text: &str) -> (Vec<AgentDef>, Option<String>) {
    let v: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(v) => v,
        Err(e) => return (vec![], Some(format!("agentes.json: {e}"))),
    };
    let list = match &v {
        Value::Array(a) => a.as_slice(),
        _ => v["agentes"].as_array().map(Vec::as_slice).unwrap_or(&[]),
    };
    let mut out: Vec<AgentDef> = Vec::new();
    let mut err = None;
    for a in list {
        let s = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
        let tipo = s("tipo");
        if !tipo.is_empty() && !tipo.eq_ignore_ascii_case("mcp") {
            err = Some(format!("agentes.json: tipo «{tipo}» desconocido (de momento solo «mcp»)"));
            continue;
        }
        let url = s("url");
        if url.is_empty() {
            err = Some("agentes.json: hay un agente sin «url»".to_string());
            continue;
        }
        let nombre = s("nombre");
        let mut id = s("id");
        if id.is_empty() {
            id = slug(if nombre.is_empty() { &url } else { &nombre });
        }
        // «» y «claude» son de Claude, y «copilot», «opencode», «gemini»…, de esos agentes.
        if id.is_empty() || id.eq_ignore_ascii_case("claude") || crate::agent::CLIS.iter().any(|c| id.eq_ignore_ascii_case(c.0)) || out.iter().any(|d| d.id == id) {
            err = Some(format!("agentes.json: el id «{id}» no vale o está repetido"));
            continue;
        }
        out.push(AgentDef {
            nombre: if nombre.is_empty() { id.clone() } else { nombre },
            id,
            descripcion: s("descripcion"),
            url,
            codigo: s("codigo"),
            herramienta: s("herramienta"),
            color: color(&s("color")).unwrap_or(DEFAULT_COLOR),
        });
    }
    (out, err)
}

/// «Agente documental» → «agente-documental».
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// «#rrggbb».
fn color(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// Lo que se escribe en `agentes.json` si no existe (para rellenarlo).
pub const TEMPLATE: &str = r#"{
  "agentes": [
    {
      "id": "documental",
      "nombre": "Agente documental",
      "descripcion": "La documentación técnica del proyecto",
      "url": "https://servidor/mcp",
      "codigo": "XXXX-XXXX-XXXX-XXXX"
    }
  ]
}
"#;

// ---- MCP por HTTP, con curl ----

/// Entre comillas para la configuración de curl (`-K`).
fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// El JSON solo con ASCII (lo demás, `\uXXXX`): así no importa en qué
/// codificación lea curl lo que le llega.
fn ascii_json(v: &Value) -> String {
    let s = v.to_string();
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            o.push(c);
        } else {
            let mut buf = [0u16; 2];
            for u in c.encode_utf16(&mut buf) {
                o.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    o
}

/// Lo que se le da a curl por su entrada: la dirección, las cabeceras (con
/// el código) y el cuerpo.
fn curl_config(def: &AgentDef, body: &Value) -> String {
    let mut c = format!("url = {}\n", quote(&def.url));
    if !def.codigo.is_empty() {
        c.push_str(&format!("header = {}\n", quote(&format!("Authorization: Bearer {}", def.codigo))));
    }
    c.push_str("header = \"Content-Type: application/json\"\n");
    c.push_str("header = \"Accept: application/json, text/event-stream\"\n");
    c.push_str(&format!("data-binary = {}\n", quote(&ascii_json(body))));
    // Al final, en su propia línea, el código HTTP.
    c.push_str("write-out = \"\\n%{http_code}\"\n");
    c
}

/// Lo que contesta el servidor a una petición JSON-RPC: el JSON tal cual o,
/// si contesta como eventos (`text/event-stream`), el de su respuesta.
fn parse_body(body: &str) -> Option<Value> {
    let body = body.trim();
    if body.starts_with('{') || body.starts_with('[') {
        return serde_json::from_str(body).ok();
    }
    let mut found = None;
    for line in body.lines() {
        if let Some(d) = line.strip_prefix("data:") {
            if let Ok(v) = serde_json::from_str::<Value>(d.trim()) {
                if v.get("result").is_some() || v.get("error").is_some() {
                    found = Some(v);
                }
            }
        }
    }
    found
}

/// Una petición JSON-RPC al agente: su `result`, o por qué no ha ido.
fn post(def: &AgentDef, body: &Value, slot: &Slot) -> Result<Value, String> {
    let mut child = crate::sys::command("curl")
        .args(["-sS", "--proto", "=https,http", "--connect-timeout", "20", "--max-time", "300", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("No se pudo lanzar curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(curl_config(def, body).as_bytes());
    }
    let out = child.stdout.take();
    let err = child.stderr.take();
    // Desde aquí, «Parar» lo puede cortar.
    *slot.lock().unwrap() = Some(child);
    let mut raw = Vec::new();
    if let Some(mut o) = out {
        let _ = o.read_to_end(&mut raw);
    }
    let mut stderr = String::new();
    if let Some(mut e) = err {
        let _ = e.read_to_string(&mut stderr);
    }
    if let Some(mut c) = slot.lock().unwrap().take() {
        let _ = c.wait();
    }
    answer_of(&String::from_utf8_lossy(&raw), &stderr)
}

/// Lo que ha sacado curl (el cuerpo y, en la última línea, el código HTTP).
fn answer_of(out: &str, stderr: &str) -> Result<Value, String> {
    let (body, code) = out.rsplit_once('\n').unwrap_or(("", out));
    let code: u16 = code.trim().parse().unwrap_or(0);
    match code {
        0 => {
            let e = stderr.trim().lines().last().unwrap_or("").trim_start_matches("curl: ").to_string();
            return Err(if e.is_empty() { "No se pudo conectar con el agente".to_string() } else { format!("No se pudo conectar con el agente: {e}") });
        }
        401 | 403 => return Err(format!("El agente no acepta el código (HTTP {code}): revisa «codigo» en agentes.json")),
        404 => return Err("No hay ningún agente en esa dirección (HTTP 404): revisa «url» en agentes.json".to_string()),
        _ => {}
    }
    let v = parse_body(body);
    if let Some(e) = v.as_ref().and_then(|v| v.get("error")).filter(|e| !e.is_null()) {
        let msg = e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string());
        return Err(format!("El agente contesta con un error: {msg}"));
    }
    if !(200..300).contains(&code) {
        let first: String = body.trim().chars().take(200).collect();
        return Err(format!("El agente contesta HTTP {code}{}", if first.is_empty() { String::new() } else { format!(": {first}") }));
    }
    match v {
        Some(v) => Ok(v["result"].clone()),
        None => Err("El agente contesta algo que no es JSON-RPC".to_string()),
    }
}

/// La herramienta de un agente, y qué de lo que sabe mandarle admite.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    /// Dónde va la pregunta («question»…).
    question: String,
    /// Admite lo hablado antes (`history`) y lo gastado (`conversation_cost_eur`).
    history: bool,
    cost: bool,
}

/// La herramienta de `tools/list` que toca: la de `herramienta` o la primera.
fn pick_tool(list: &Value, want: &str) -> Result<Tool, String> {
    let tools = list["tools"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let t = if want.is_empty() { tools.first() } else { tools.iter().find(|t| t["name"] == want) };
    let Some(t) = t else {
        return Err(if want.is_empty() { "El agente no ofrece ninguna herramienta".to_string() } else { format!("El agente no tiene la herramienta «{want}»") });
    };
    let props = &t["inputSchema"]["properties"];
    let has = |k: &str| props.get(k).is_some();
    // La pregunta: con uno de los nombres de siempre o, si no, el primer texto obligatorio.
    let question = ["question", "pregunta", "query", "prompt", "input", "q"]
        .iter()
        .find(|k| has(k))
        .map(|k| k.to_string())
        .or_else(|| t["inputSchema"]["required"].as_array()?.iter().filter_map(|r| r.as_str()).find(|r| props[*r]["type"] == "string").map(str::to_string))
        .unwrap_or_else(|| "question".to_string());
    Ok(Tool { name: t["name"].as_str().unwrap_or("").to_string(), question, history: has("history"), cost: has("conversation_cost_eur") })
}

/// La herramienta de cada agente, preguntada una vez por sesión.
fn tool_of(def: &AgentDef, slot: &Slot) -> Result<Tool, String> {
    static TOOLS: Mutex<Vec<(String, String, Tool)>> = Mutex::new(Vec::new());
    if let Some(t) = TOOLS.lock().unwrap().iter().find(|(u, h, _)| *u == def.url && *h == def.herramienta) {
        return Ok(t.2.clone());
    }
    let list = post(def, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), slot)?;
    let t = pick_tool(&list, &def.herramienta)?;
    TOOLS.lock().unwrap().push((def.url.clone(), def.herramienta.clone(), t.clone()));
    Ok(t)
}

/// Lo que contesta el agente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// Para enseñar (Markdown): la respuesta y los documentos de los que sale.
    pub text: String,
    /// La respuesta sola: es lo que se le vuelve a dar como lo hablado antes.
    pub answer: String,
    /// Lo que ha costado esta pregunta y lo que lleva la conversación (euros, estimado).
    pub turn_eur: Option<f64>,
    pub conv_eur: Option<f64>,
}

/// Los argumentos de la herramienta: la pregunta y, si los admite, las
/// últimas seis intervenciones y lo gastado.
fn arguments(tool: &Tool, question: &str, turns: &[(String, String)], cost: f64) -> Value {
    let mut args = serde_json::Map::new();
    args.insert(tool.question.clone(), json!(question));
    if tool.history && !turns.is_empty() {
        let all: Vec<Value> = turns.iter().flat_map(|(q, a)| [json!({"role": "user", "content": q}), json!({"role": "assistant", "content": a})]).collect();
        args.insert("history".into(), Value::Array(all[all.len().saturating_sub(6)..].to_vec()));
    }
    if tool.cost && cost > 0.0 {
        args.insert("conversation_cost_eur".into(), json!(cost));
    }
    Value::Object(args)
}

/// Un enlace de Markdown que aguanta espacios y paréntesis en la dirección.
fn md_link(text: &str, url: &str) -> String {
    let text = text.replace('[', "\\[").replace(']', "\\]");
    if url.contains([' ', '(', ')', '<', '>']) {
        format!("[{text}](<{}>)", url.replace('<', "%3C").replace('>', "%3E"))
    } else {
        format!("[{text}]({url})")
    }
}

/// La respuesta de `tools/call`: con `structuredContent.answer` (y sus
/// documentos y su coste) si lo trae; si no, sus textos.
fn reply_of(r: &Value) -> Result<Reply, String> {
    let plain = r["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n\n").trim().to_string();
    if r["isError"] == true {
        return Err(if plain.is_empty() { "El agente no ha podido contestar".to_string() } else { plain });
    }
    let sc = &r["structuredContent"];
    let Some(answer) = sc["answer"].as_str() else {
        return Ok(Reply { text: plain.clone(), answer: plain, turn_eur: None, conv_eur: None });
    };
    let answer = answer.trim().to_string();
    let mut text = answer.clone();
    let docs: Vec<String> = sc["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = d["doc_id"].as_str().or(d["title"].as_str())?;
            Some(match d["url"].as_str().filter(|u| !u.is_empty()) {
                Some(u) => format!("- {}", md_link(name, u)),
                None => format!("- {name}"),
            })
        })
        .collect();
    if !docs.is_empty() {
        text.push_str("\n\n**Documentos**\n\n");
        text.push_str(&docs.join("\n"));
    }
    let cost = &sc["cost"];
    Ok(Reply { text, answer, turn_eur: cost["turn_eur"].as_f64().or(sc["estimated_cost_eur"].as_f64()), conv_eur: cost["conversation_eur"].as_f64() })
}

/// Le pregunta al agente (tarda: va en su propio hilo).
pub fn ask(def: &AgentDef, question: &str, turns: &[(String, String)], cost: f64, slot: &Slot) -> Result<Reply, String> {
    let tool = tool_of(def, slot)?;
    let body = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool.name, "arguments": arguments(&tool, question, turns, cost)}});
    reply_of(&post(def, &body, slot)?)
}

// ---- las conversaciones guardadas ----

fn conv_dir(agent: &str) -> Option<PathBuf> {
    Some(crate::sys::data_base()?.join("cid").join("agentes").join(agent))
}

/// Un nombre nuevo para una conversación.
pub fn new_id() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}-{:03}", d.as_secs(), d.subsec_millis())
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
        Role::Info => "info",
        Role::Error => "error",
        Role::Thinking => "thinking",
    }
}

fn role_of(s: &str) -> Role {
    match s {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        "error" => Role::Error,
        "thinking" => Role::Thinking,
        _ => Role::Info,
    }
}

/// Lo que se guarda de una conversación.
#[derive(Default, Debug, PartialEq)]
pub struct Saved {
    pub msgs: Vec<Msg>,
    pub turns: Vec<(String, String)>,
    pub cost: f64,
}

fn to_json(root: &Path, s: &Saved) -> Value {
    let title: String = s.msgs.iter().find(|m| m.role == Role::User).map(|m| m.text.lines().next().unwrap_or("").chars().take(90).collect()).unwrap_or_default();
    json!({
        "carpeta": root.to_string_lossy(),
        "titulo": title,
        "coste_eur": s.cost,
        "mensajes": s.msgs.iter().map(|m| json!({"rol": role_name(m.role), "texto": m.text})).collect::<Vec<_>>(),
        "turnos": s.turns.iter().map(|(q, a)| json!([q, a])).collect::<Vec<_>>(),
    })
}

fn from_json(v: &Value) -> Saved {
    Saved {
        msgs: v["mensajes"].as_array().into_iter().flatten().map(|m| Msg { role: role_of(m["rol"].as_str().unwrap_or("")), text: m["texto"].as_str().unwrap_or("").to_string(), streaming: false }).collect(),
        turns: v["turnos"].as_array().into_iter().flatten().filter_map(|t| Some((t[0].as_str()?.to_string(), t[1].as_str()?.to_string()))).collect(),
        cost: v["coste_eur"].as_f64().unwrap_or(0.0),
    }
}

pub fn save(agent: &str, id: &str, root: &Path, s: &Saved) {
    let Some(dir) = conv_dir(agent) else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(t) = serde_json::to_string_pretty(&to_json(root, s)) {
        let _ = crate::fsutil::write_atomic(&dir.join(format!("{id}.json")), t.as_bytes());
    }
}

pub fn load_conv(agent: &str, id: &str) -> Option<Saved> {
    let text = std::fs::read_to_string(conv_dir(agent)?.join(format!("{id}.json"))).ok()?;
    Some(from_json(&serde_json::from_str(&text).ok()?))
}

/// Las conversaciones con el agente en esta carpeta, la última primero.
pub fn list(agent: &str, root: &Path) -> Vec<Conv> {
    let Some(dir) = conv_dir(agent) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let root = root.to_string_lossy();
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(v) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { continue };
        if v["carpeta"].as_str() != Some(root.as_ref()) {
            continue;
        }
        let title = v["titulo"].as_str().unwrap_or("").to_string();
        if title.is_empty() {
            continue;
        }
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        out.push(Conv { id: p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), title, when });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_agentes() {
        let (defs, err) = parse(
            r##"{"agentes": [
                {"nombre": "Agente documental", "url": "https://x/mcp", "codigo": "AB-CD", "color": "#102030"},
                {"id": "claude", "url": "https://y"},
                {"nombre": "Sin dirección"},
                {"id": "otro", "nombre": "Otro", "tipo": "MCP", "url": "https://z/mcp", "herramienta": "preguntar"}
            ]}"##,
        );
        assert_eq!(defs.len(), 2);
        assert_eq!((defs[0].id.as_str(), defs[0].codigo.as_str()), ("agente-documental", "AB-CD"));
        assert_eq!(defs[0].color, Color32::from_rgb(0x10, 0x20, 0x30));
        assert_eq!((defs[1].nombre.as_str(), defs[1].herramienta.as_str(), defs[1].color), ("Otro", "preguntar", DEFAULT_COLOR));
        assert!(err.is_some());
        // También la lista sola; y un fichero roto se dice.
        assert_eq!(parse(r#"[{"id": "a", "url": "https://a"}]"#).0.len(), 1);
        assert!(parse("{ no").1.is_some());
        assert!(parse(TEMPLATE).1.is_none());
    }

    #[test]
    fn configuracion_de_curl() {
        let def = AgentDef { url: "https://x/mcp".into(), codigo: "AB-CD".into(), ..Default::default() };
        let c = curl_config(&def, &json!({"q": "¿Qué dice \"ASP-1\"?\n"}));
        assert!(c.contains("url = \"https://x/mcp\"\n"));
        assert!(c.contains("header = \"Authorization: Bearer AB-CD\"\n"));
        // Solo ASCII; las comillas y las barras, escapadas para curl.
        assert!(c.is_ascii());
        assert!(c.contains(r#"data-binary = "{\"q\":\"\\u00bfQu\\u00e9 dice \\\"ASP-1\\\"?\\n\"}""#), "{c}");
        assert_eq!(ascii_json(&json!("😀")), r#""\ud83d\ude00""#);
    }

    #[test]
    fn respuestas() {
        let ok = "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"x\":1}}\n200";
        assert_eq!(answer_of(ok, "").unwrap()["x"], 1);
        assert!(answer_of("\n401", "").unwrap_err().contains("codigo"));
        assert!(answer_of("000", "curl: (6) Could not resolve host: x").unwrap_err().contains("Could not resolve host"));
        assert!(answer_of("{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32700,\"message\":\"JSON no válido.\"}}\n400", "").unwrap_err().contains("JSON no válido."));
        // Como eventos.
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"y\":2}}\n\n200";
        assert_eq!(answer_of(sse, "").unwrap()["y"], 2);
    }

    #[test]
    fn herramienta_y_argumentos() {
        let list = json!({"tools": [{"name": "ask_atm_documentation", "inputSchema": {"type": "object",
            "properties": {"question": {"type": "string"}, "history": {"type": "array"}, "conversation_cost_eur": {"type": "number"}}, "required": ["question"]}}]});
        let t = pick_tool(&list, "").unwrap();
        assert_eq!(t, Tool { name: "ask_atm_documentation".into(), question: "question".into(), history: true, cost: true });
        assert!(pick_tool(&list, "otra").is_err());
        let raro = json!({"tools": [{"name": "buscar", "inputSchema": {"properties": {"texto": {"type": "string"}}, "required": ["texto"]}}]});
        assert_eq!(pick_tool(&raro, "buscar").unwrap().question, "texto");
        // Las últimas seis intervenciones y lo gastado.
        let turns: Vec<(String, String)> = (1..=4).map(|i| (format!("p{i}"), format!("r{i}"))).collect();
        let a = arguments(&t, "¿y ese?", &turns, 0.5);
        assert_eq!(a["question"], "¿y ese?");
        assert_eq!(a["history"].as_array().unwrap().len(), 6);
        assert_eq!(a["history"][0], json!({"role": "user", "content": "p2"}));
        assert_eq!(a["conversation_cost_eur"], 0.5);
        let primera = arguments(&t, "hola", &[], 0.0);
        assert!(primera.get("history").is_none() && primera.get("conversation_cost_eur").is_none());
    }

    #[test]
    fn respuesta_con_documentos() {
        let r = json!({"content": [{"type": "text", "text": "todo junto"}], "isError": false, "structuredContent": {
            "answer": "Es **ASP-1**.", "documents": [{"doc_id": "SRD (VERSION 2.)", "url": "https://s/a?id=%2Fx%28y%29"}, {"doc_id": "Sin enlace"}],
            "estimated_cost_eur": 0.01, "cost": {"turn_eur": 0.01, "conversation_eur": 0.03}}});
        let rep = reply_of(&r).unwrap();
        assert_eq!(rep.answer, "Es **ASP-1**.");
        assert_eq!(rep.text, "Es **ASP-1**.\n\n**Documentos**\n\n- [SRD (VERSION 2.)](https://s/a?id=%2Fx%28y%29)\n- Sin enlace");
        assert_eq!((rep.turn_eur, rep.conv_eur), (Some(0.01), Some(0.03)));
        // Sin `structuredContent`, el texto; con error, el error.
        assert_eq!(reply_of(&json!({"content": [{"type": "text", "text": "hola"}]})).unwrap().text, "hola");
        assert_eq!(reply_of(&json!({"content": [{"type": "text", "text": "mal"}], "isError": true})).unwrap_err(), "mal");
        assert_eq!(md_link("a", "https://x/a b(1)"), "[a](<https://x/a b(1)>)");
    }

    /// Contra el agente de verdad, el primero de agentes.json (tarda y
    /// cuesta unos céntimos): `cargo test -- --ignored consulta_real --nocapture`.
    #[test]
    #[ignore]
    fn consulta_real() {
        let (defs, err) = load();
        assert!(err.is_none(), "{err:?}");
        let def = defs.first().expect("no hay agentes en agentes.json");
        let slot: Slot = Arc::new(Mutex::new(None));
        // Con un código que no es, lo dice.
        let bad = AgentDef { codigo: "MAL".into(), ..def.clone() };
        let e = post(&bad, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &slot).unwrap_err();
        assert!(e.contains("codigo"), "{e}");
        // Con acentos y signos de abrir, que no se estropean por el camino.
        let r = ask(def, "¿Qué significa «SRD» en la documentación? Contesta en una sola frase.", &[], 0.0, &slot).unwrap();
        println!("{}\n\nesta consulta: {:?} €, conversación: {:?} €", r.text, r.turn_eur, r.conv_eur);
        assert!(!r.answer.is_empty());
        assert!(slot.lock().unwrap().is_none());
    }

    #[test]
    fn guardar_y_leer() {
        let root = Path::new("/proyecto");
        let s = Saved {
            msgs: vec![Msg { role: Role::User, text: "¿Qué es ASP-1?\nmás".into(), streaming: false }, Msg { role: Role::Assistant, text: "Un requisito.".into(), streaming: false }],
            turns: vec![("¿Qué es ASP-1?".into(), "Un requisito.".into())],
            cost: 0.25,
        };
        let v = to_json(root, &s);
        assert_eq!(v["titulo"], "¿Qué es ASP-1?");
        assert_eq!(from_json(&v), s);
    }
}
