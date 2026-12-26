//! Codex (la CLI de OpenAI) en la barra del agente, igual que Claude: su
//! `codex app-server` se queda abierto y se le habla en JSON-RPC (una línea
//! por mensaje, sin el campo `jsonrpc`), el mismo protocolo que usa su
//! extensión de VS Code. Lo que cuenta va a la misma conversación que la de
//! Claude, y lo que pide (permiso para una orden o para cambiar ficheros,
//! o unas preguntas) se contesta con los mismos botones.
//!
//! El protocolo, tal como lo habla:
//! - `initialize`, la notificación `initialized` y, después, `thread/start`
//!   o `thread/resume` (retomar una conversación; para enseñarla, sus
//!   mensajes se piden con `thread/items/list`). `model/list`, los modelos.
//! - `turn/start` con el mensaje (y los permisos de ese turno); mientras
//!   trabaja cuenta `item/started` e `item/completed` (mensajes,
//!   razonamiento, órdenes, cambios de ficheros…), el texto trozo a trozo
//!   (`item/agentMessage/delta`), el plan (`turn/plan/updated`) y el
//!   contexto usado (`thread/tokenUsage/updated`); pide permiso con
//!   `item/commandExecution/requestApproval` e
//!   `item/fileChange/requestApproval`; al acabar, `turn/completed`.
//!
//! Los modos de Cid son permisos de Codex (se le dicen en cada turno):
//! «Solo mirar» y «Preguntar siempre», sin escribir y preguntando antes de
//! cada orden; «Puede editar», escribiendo en la carpeta del proyecto; y
//! «Todo, sin preguntar», sin caja y sin preguntar. En «Solo mirar» se le
//! pide además que solo proponga un plan.

use super::acp::{cut, kind_label, oneshot};
use super::*;
use std::collections::{HashSet, VecDeque};

/// Cómo va la conversación con Codex.
#[derive(Default)]
pub(crate) struct Codex {
    /// El número de la próxima petición nuestra.
    next: u64,
    /// La carpeta del proyecto.
    cwd: PathBuf,
    init_id: Option<u64>,
    open_id: Option<u64>,
    models_id: Option<u64>,
    /// Pidiendo los mensajes de una conversación retomada (para enseñarla).
    items_id: Option<u64>,
    /// Se está retomando una conversación (`thread/resume`).
    loading: bool,
    /// Al abrirla del historial, se enseña lo que ya se habló.
    pub(crate) show_replay: bool,
    /// La conversación ya está abierta.
    ready: bool,
    /// El turno en marcha: pedido (`turn/start`) y empezado (su id).
    starting: Option<u64>,
    turn: Option<String>,
    /// El primer mensaje, mientras se abre la conversación.
    first: Option<Vec<Value>>,
    /// Lo escrito mientras trabaja: va en cuanto acabe el turno.
    queue: VecDeque<(String, Vec<Value>)>,
    /// Cómo estaban los ficheros que va a cambiar cada cambio.
    snaps: HashMap<String, Vec<(PathBuf, Option<String>)>>,
    /// Lo que ha empezado en este turno (para saber qué pide al pedir permiso).
    items: HashMap<String, Value>,
    /// Los mensajes que han llegado trozo a trozo (los demás, al acabar).
    streamed: HashSet<String>,
    /// Los modelos que ofrece la cuenta: (id, nombre, descripción).
    pub(crate) models: Vec<(String, String, String)>,
    /// El modo de permisos de Cid, el modelo y el esfuerzo de Ajustes.
    mode: String,
    model: String,
    effort: String,
}

impl Codex {
    /// Para una CLI nueva (los modelos se recuerdan).
    pub(crate) fn reset(&mut self) {
        let models = std::mem::take(&mut self.models);
        *self = Codex { models, ..Default::default() };
    }
}

/// Los permisos de Codex para un modo de Cid: cuándo pregunta, la caja al
/// abrir la conversación y la de cada turno.
fn policy(mode: &str) -> (&'static str, &'static str, Value) {
    match mode {
        "acceptEdits" => ("untrusted", "workspace-write", json!({"type": "workspaceWrite"})),
        "bypassPermissions" => ("never", "danger-full-access", json!({"type": "dangerFullAccess"})),
        _ => ("untrusted", "read-only", json!({"type": "readOnly"})),
    }
}

/// La orden que se ve: sin el `bash -lc '…'` con que la envuelve.
fn command_line(item: &Value) -> String {
    let acts: Vec<&str> = item["commandActions"].as_array().into_iter().flatten().filter_map(|a| a["command"].as_str()).collect();
    if !acts.is_empty() {
        return acts.join(" && ");
    }
    let c = item["command"].as_str().unwrap_or("");
    match c.split_once(" -lc ").or_else(|| c.split_once(" -c ")) {
        Some((_, rest)) => {
            let r = rest.trim();
            r.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')).or_else(|| r.strip_prefix('"').and_then(|r| r.strip_suffix('"'))).unwrap_or(r).to_string()
        }
        None => c.to_string(),
    }
}

/// Los ficheros de un cambio (absolutos).
fn change_paths(item: &Value, cwd: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for c in item["changes"].as_array().into_iter().flatten() {
        for p in [c["path"].as_str(), c["kind"]["move_path"].as_str()].into_iter().flatten() {
            let p = PathBuf::from(p);
            let p = if p.is_absolute() { p } else { cwd.join(p) };
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// «servidor/herramienta».
fn mcp_name(item: &Value) -> String {
    format!("{}/{}", item["server"].as_str().unwrap_or(""), item["tool"].as_str().unwrap_or(""))
}

/// Lo que se ve de lo que hace: «Orden  cargo build», «Editar  src/main.rs»…
/// (None: no se enseña).
fn item_line(item: &Value) -> Option<String> {
    let with = |kind: &str, arg: String| {
        let arg: String = arg.lines().next().unwrap_or("").chars().take(120).collect();
        let label = kind_label(kind);
        if arg.is_empty() {
            label
        } else {
            format!("{label}  {arg}")
        }
    };
    Some(match item["type"].as_str()? {
        "commandExecution" => with("execute", command_line(item)),
        "fileChange" => {
            let names: Vec<String> = item["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).map(crate::chrome::short_path).collect();
            with("edit", names.join(", "))
        }
        "mcpToolCall" => own_line(&mcp_name(item), &item["arguments"]).unwrap_or_else(|| with("", mcp_name(item))),
        "dynamicToolCall" => with("", item["tool"].as_str().unwrap_or("").to_string()),
        "webSearch" => with("fetch", item["query"].as_str().unwrap_or("").to_string()),
        "imageView" => with("read", item["path"].as_str().map(crate::chrome::short_path).unwrap_or_default()),
        _ => return None,
    })
}

/// El texto de un mensaje del usuario (sin el contexto de Cid).
fn user_text(item: &Value) -> String {
    item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).filter(|t| !t.starts_with("[Cid] ")).collect::<Vec<_>>().join("\n")
}

/// Las conversaciones de Codex en esta carpeta: se le preguntan a él
/// (`thread/list`), de la más nueva a la más vieja.
pub(crate) fn list_history(cli: &str, root: &Path) -> Vec<Conv> {
    let Some(cli) = find_agent_cli(CODEX_ID, cli) else { return vec![] };
    let mut cmd = crate::sys::command(&cli);
    cmd.arg("app-server").current_dir(root);
    let mut cwds = vec![root.to_string_lossy().into_owned()];
    if let Ok(c) = std::fs::canonicalize(root) {
        let c = c.to_string_lossy().into_owned();
        if !cwds.contains(&c) {
            cwds.push(c);
        }
    }
    let init = json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "cid", "title": "Cid", "version": env!("CARGO_PKG_VERSION")}}});
    let mut out: Vec<Conv> = Vec::new();
    oneshot(cmd, vec![init], |v| {
        if v["id"] == 1 {
            return Some(vec![json!({"method": "initialized"}), json!({"id": 2, "method": "thread/list", "params": {"cwd": cwds, "limit": 100}})]);
        }
        for t in v["result"]["data"].as_array().into_iter().flatten() {
            let Some(id) = t["id"].as_str() else { continue };
            let name = t["name"].as_str().filter(|n| !n.trim().is_empty()).or_else(|| t["preview"].as_str()).unwrap_or("");
            let title: String = name.lines().find(|l| !l.trim().is_empty() && !l.starts_with("[Cid] ")).unwrap_or("").chars().take(120).collect();
            if title.trim().is_empty() {
                continue;
            }
            let secs = t["updatedAt"].as_i64().or_else(|| t["createdAt"].as_i64()).unwrap_or(0);
            out.push(Conv { id: id.to_string(), title, when: UNIX_EPOCH + Duration::from_secs(secs.max(0) as u64) });
        }
        None
    });
    out.sort_by_key(|c| std::cmp::Reverse(c.when));
    out
}

impl AgentState {
    /// Una petición a Codex: devuelve su número (None si no se pudo escribir).
    fn cx_send(&mut self, method: &str, params: Value) -> Option<u64> {
        self.codex.next += 1;
        let id = self.codex.next;
        self.write_line(&json!({"id": id, "method": method, "params": params})).then_some(id)
    }

    /// Contesta a lo que ha pedido Codex.
    fn cx_result(&mut self, id: &Value, result: Value) {
        self.write_line(&json!({"id": id, "result": result}));
    }

    /// Recién lanzado: se presenta (lo demás sigue al contestar).
    pub(crate) fn codex_begin(&mut self, cwd: PathBuf, key: &Key) {
        let show = self.codex.show_replay;
        self.codex.reset();
        self.codex.show_replay = show;
        self.codex.cwd = cwd;
        self.codex.model = key.0.clone();
        self.codex.mode = key.1.clone();
        self.codex.effort = key.3.clone();
        self.codex.init_id = self.cx_send("initialize", json!({"clientInfo": {"name": "cid", "title": "Cid", "version": env!("CARGO_PKG_VERSION")}}));
    }

    /// Quita de la cola un mensaje que aún no se le ha mandado.
    pub(crate) fn codex_unqueue(&mut self, uuid: &str) -> bool {
        let n = self.codex.queue.len();
        self.codex.queue.retain(|q| q.0 != uuid);
        self.codex.queue.len() != n
    }

    /// Un mensaje para Codex: se manda ya o, si aún se abre la conversación
    /// o está trabajando, en cuanto pueda. False si no lo coge.
    pub(crate) fn codex_prompt(&mut self, uuid: String, input: Vec<Value>) -> bool {
        if !self.codex.ready {
            if self.codex.first.is_none() && self.codex.queue.is_empty() && !self.queued.iter().any(|q| q.0 == uuid) {
                self.codex.first = Some(input);
            } else {
                self.codex.queue.push_back((uuid, input));
            }
            return true;
        }
        if self.codex.starting.is_some() || self.codex.turn.is_some() {
            self.codex.queue.push_back((uuid, input));
            return true;
        }
        self.cx_send_turn(input)
    }

    fn cx_send_turn(&mut self, mut input: Vec<Value>) -> bool {
        let Some(t) = self.session.clone() else { return false };
        let mode = self.codex.mode.clone();
        if mode == "plan" {
            let note = "[Cid] Modo plan: no cambies ficheros ni ejecutes órdenes que cambien nada; investiga y propón un plan para que el usuario lo apruebe.";
            input.insert(0, json!({"type": "text", "text": note}));
        }
        let (approval, _, sandbox) = policy(&mode);
        let mut p = json!({"threadId": t, "input": input, "approvalPolicy": approval, "sandboxPolicy": sandbox});
        if !self.codex.effort.is_empty() {
            p["effort"] = json!(self.codex.effort);
        }
        self.codex.starting = self.cx_send("turn/start", p);
        self.codex.items.clear();
        self.got_delta = false;
        self.codex.starting.is_some()
    }

    /// El modo de permisos: vale desde el próximo turno.
    pub(crate) fn codex_set_mode(&mut self, mode: &str) {
        self.codex.mode = mode.to_string();
    }

    /// Contesta a lo que pide con lo elegido.
    pub(super) fn codex_answer(&mut self, mut ask: Ask, act: AskAct) {
        let id: Value = serde_json::from_str(&ask.id).unwrap_or(Value::Null);
        let what = ask.input["codex"].as_str().unwrap_or("").to_string();
        let deny = matches!(act, AskAct::Deny);
        let result = match (what.as_str(), act) {
            ("input", AskAct::Answer(i, label)) => {
                if let Some(q) = ask.questions.get_mut(i) {
                    q.answer = Some(label);
                }
                if !ask.questions.iter().all(|q| q.answer.is_some()) {
                    self.ask = Some(ask);
                    return;
                }
                let ids: Vec<String> = ask.input["ids"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(str::to_string).collect();
                let mut answers = serde_json::Map::new();
                for (q, qid) in ask.questions.iter().zip(&ids) {
                    let a = q.answer.clone().unwrap_or_default();
                    self.msgs.push(Msg { role: Role::Info, text: format!("{} → {a}", q.text), streaming: false });
                    answers.insert(qid.clone(), json!({"answers": [a]}));
                }
                json!({"answers": answers})
            }
            ("input", _) => json!({"answers": {}}),
            ("permissions", AskAct::Allow | AskAct::Always) => json!({"permissions": ask.input["permissions"]}),
            ("permissions", _) => json!({"permissions": {}}),
            ("command", AskAct::Always) => {
                // Para la sesión o, si no lo ofrece, la regla que propone.
                let decisions = ask.input["decisions"].as_array().cloned().unwrap_or_default();
                let d = if decisions.iter().any(|d| d == "acceptForSession") {
                    json!("acceptForSession")
                } else {
                    decisions.into_iter().find(|d| d.get("acceptWithExecpolicyAmendment").is_some()).unwrap_or(json!("accept"))
                };
                json!({"decision": d})
            }
            (_, AskAct::Always) => json!({"decision": "acceptForSession"}),
            (_, AskAct::Allow) => json!({"decision": "accept"}),
            _ => json!({"decision": "decline"}),
        };
        self.cx_result(&id, result);
        if deny && what != "input" {
            self.msgs.push(Msg { role: Role::Info, text: format!("{} {}", tr("No permitido:"), ask.title), streaming: false });
        }
    }

    /// No al plan, con lo que hay que cambiar: va en el próximo mensaje.
    pub(super) fn codex_plan_answer(&mut self, ask: Ask, text: &str) {
        self.codex_answer(ask, AskAct::Deny);
        let shown = format!("{} {text}", tr("Cambios en el plan:"));
        let uuid = new_uuid();
        self.queued.push((uuid.clone(), shown));
        self.codex_prompt(uuid, vec![json!({"type": "text", "text": format!("El usuario quiere cambios en el plan antes de empezar: {text}")})]);
    }

    /// Un mensaje de Codex.
    pub(crate) fn handle_codex(&mut self, v: &Value) {
        if let Some(m) = v["method"].as_str() {
            if v.get("id").is_some_and(|i| !i.is_null()) {
                self.cx_request(m, v);
            } else {
                self.cx_event(m, &v["params"]);
            }
            return;
        }
        let Some(id) = v["id"].as_u64() else { return };
        let err = v.get("error").filter(|e| !e.is_null()).map(|e| e["message"].as_str().unwrap_or("error").to_string());
        let r = &v["result"];
        if Some(id) == self.codex.init_id {
            self.codex.init_id = None;
            match err {
                Some(e) => self.cx_failed(e),
                None => {
                    self.write_line(&json!({"method": "initialized"}));
                    self.codex.models_id = self.cx_send("model/list", json!({}));
                    self.cx_open();
                }
            }
        } else if Some(id) == self.codex.open_id {
            self.codex.open_id = None;
            match err {
                // La conversación no se puede retomar: una nueva.
                Some(_) if self.codex.loading => {
                    self.codex.loading = false;
                    self.codex.show_replay = false;
                    self.session = None;
                    self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
                    self.msgs.push(Msg { role: Role::Info, text: tr("No se ha podido retomar esa conversación: empiezo una nueva.").into_owned(), streaming: false });
                    self.cx_open();
                }
                Some(e) => self.cx_failed(e),
                None => self.cx_opened(r),
            }
        } else if Some(id) == self.codex.models_id {
            self.codex.models_id = None;
            let models: Vec<(String, String, String)> = r["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["hidden"] != true)
                .filter_map(|m| Some((m["id"].as_str()?.to_string(), m["displayName"].as_str().unwrap_or("").to_string(), m["description"].as_str().unwrap_or("").to_string())))
                .collect();
            if !models.is_empty() {
                self.codex.models = models;
            }
        } else if Some(id) == self.codex.items_id {
            self.codex.items_id = None;
            self.cx_replay(r);
        } else if Some(id) == self.codex.starting {
            self.codex.starting = None;
            match err {
                Some(e) => {
                    self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
                    self.cx_turn_end();
                }
                None => self.codex.turn = r["turn"]["id"].as_str().map(str::to_string),
            }
        } else if let Some(e) = err {
            self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
        }
    }

    /// Abre la conversación: retoma la de ahora o empieza una.
    fn cx_open(&mut self) {
        let cwd = self.codex.cwd.to_string_lossy().into_owned();
        let (approval, sandbox, _) = policy(&self.codex.mode);
        let mut p = json!({"cwd": cwd, "approvalPolicy": approval, "sandbox": sandbox});
        if !self.codex.model.is_empty() {
            p["model"] = json!(self.codex.model);
        }
        self.codex.open_id = match self.session.clone() {
            Some(t) => {
                self.codex.loading = true;
                p["threadId"] = json!(t);
                p["excludeTurns"] = json!(true);
                self.cx_send("thread/resume", p)
            }
            None => self.cx_send("thread/start", p),
        };
    }

    /// La conversación está abierta: lo ya hablado (si se ha abierto del
    /// historial) y lo que esperaba.
    fn cx_opened(&mut self, r: &Value) {
        if let Some(t) = r["thread"]["id"].as_str() {
            self.session = Some(t.to_string());
        }
        if let Some(m) = r["model"].as_str() {
            self.model_seen = m.to_string();
        }
        self.codex.ready = true;
        self.codex.loading = false;
        if std::mem::take(&mut self.codex.show_replay) {
            let t = self.session.clone().unwrap_or_default();
            self.codex.items_id = self.cx_send("thread/items/list", json!({"threadId": t, "limit": 1000}));
            if self.codex.items_id.is_some() {
                return;
            }
        }
        self.cx_after_open();
    }

    fn cx_after_open(&mut self) {
        match self.codex.first.take() {
            Some(input) => {
                if !self.cx_send_turn(input) {
                    let e = tr("No se pudo hablar con Codex").into_owned();
                    self.cx_failed(e);
                }
            }
            None => self.cx_turn_end(),
        }
    }

    /// Lo ya hablado en una conversación retomada (una página: si hay más,
    /// se pide la siguiente).
    fn cx_replay(&mut self, r: &Value) {
        self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
        for e in r["data"].as_array().into_iter().flatten() {
            let item = &e["item"];
            let (role, text) = match item["type"].as_str() {
                Some("userMessage") => (Role::User, user_text(item)),
                Some("agentMessage") => (Role::Assistant, item["text"].as_str().unwrap_or("").to_string()),
                Some("reasoning") => (Role::Thinking, item["summary"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).collect::<Vec<_>>().join("\n\n")),
                _ => match item_line(item) {
                    Some(l) => (Role::Tool, l),
                    None => continue,
                },
            };
            if !text.trim().is_empty() {
                self.msgs.push(Msg { role, text, streaming: false });
            }
        }
        if let Some(c) = r["nextCursor"].as_str() {
            let t = self.session.clone().unwrap_or_default();
            self.codex.items_id = self.cx_send("thread/items/list", json!({"threadId": t, "limit": 1000, "cursor": c}));
            if self.codex.items_id.is_some() {
                return;
            }
        }
        self.cx_after_open();
    }

    /// No arranca (sin sesión iniciada, sin red…): se dice y se para.
    fn cx_failed(&mut self, e: String) {
        let low = e.to_lowercase();
        let text = if low.contains("auth") || low.contains("login") || low.contains("sign in") || low.contains("api key") {
            format!("{e}\n{}", tr("Inicia sesión en Codex: ejecuta «codex login» en la terminal."))
        } else {
            e
        };
        self.msgs.retain(|m| !(m.role == Role::Info && m.text == tr("Cargando la conversación…")));
        self.msgs.push(Msg { role: Role::Error, text, streaming: false });
        self.codex.first = None;
        self.codex.queue.clear();
        self.turn_done = true;
    }

    /// Ha acabado el turno: lo siguiente de la cola o esperar.
    fn cx_turn_end(&mut self) {
        for m in &mut self.msgs {
            m.streaming = false;
        }
        self.codex.turn = None;
        self.codex.starting = None;
        self.activity.clear();
        self.ask = None;
        self.ask_queue.clear();
        self.touched = true;
        while let Some((uuid, input)) = self.codex.queue.pop_front() {
            self.drafts.remove(&uuid);
            if let Some(k) = self.queued.iter().position(|q| q.0 == uuid) {
                let (_, text) = self.queued.remove(k);
                self.msgs.push(Msg { role: Role::User, text, streaming: false });
            }
            if self.cx_send_turn(input) {
                return;
            }
        }
        self.turn_done = true;
    }

    /// Lo que pide Codex.
    fn cx_request(&mut self, method: &str, v: &Value) {
        let p = &v["params"];
        let mode = self.codex.mode.clone();
        let (title, detail, input, always) = match method {
            "item/commandExecution/requestApproval" => {
                if mode == "bypassPermissions" {
                    return self.cx_result(&v["id"], json!({"decision": "accept"}));
                }
                let cmd = command_line(p);
                let mut detail = cut(&cmd);
                if let Some(r) = p["reason"].as_str().filter(|r| !r.is_empty()) {
                    detail = format!("{detail}\n({r})");
                }
                let decisions = p["availableDecisions"].clone();
                let always = decisions.as_array().is_none_or(|d| d.iter().any(|d| d == "acceptForSession" || d.get("acceptWithExecpolicyAmendment").is_some()));
                (format!("{}  {}", kind_label("execute"), cmd.lines().next().unwrap_or("").chars().take(120).collect::<String>()), detail, json!({"codex": "command", "decisions": decisions}), always)
            }
            "item/fileChange/requestApproval" => {
                if mode == "bypassPermissions" || mode == "acceptEdits" {
                    return self.cx_result(&v["id"], json!({"decision": "accept"}));
                }
                let item = p["itemId"].as_str().and_then(|i| self.codex.items.get(i)).cloned().unwrap_or(Value::Null);
                let title = item_line(&item).unwrap_or_else(|| kind_label("edit"));
                let diff: Vec<String> = item["changes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let d = c["diff"].as_str().unwrap_or("");
                        let body: Vec<&str> = d.lines().filter(|l| !(l.starts_with("diff --git") || l.starts_with("index ") || l.starts_with("--- ") || l.starts_with("+++ "))).collect();
                        body.join("\n")
                    })
                    .collect();
                let mut detail = cut(&diff.join("\n"));
                if let Some(r) = p["reason"].as_str().filter(|r| !r.is_empty()) {
                    detail = format!("{detail}\n({r})");
                }
                (title, detail, json!({"codex": "file"}), true)
            }
            "item/permissions/requestApproval" => {
                if mode == "bypassPermissions" {
                    return self.cx_result(&v["id"], json!({"permissions": p["permissions"]}));
                }
                let detail = cut(&format!("{}{}", p["reason"].as_str().map(|r| format!("{r}\n")).unwrap_or_default(), serde_json::to_string_pretty(&p["permissions"]).unwrap_or_default()));
                (tr("Más permisos").into_owned(), detail, json!({"codex": "permissions", "permissions": p["permissions"]}), false)
            }
            "item/tool/requestUserInput" => {
                let qs = p["questions"].as_array().cloned().unwrap_or_default();
                let questions: Vec<Question> = qs
                    .iter()
                    .map(|q| Question {
                        draft: String::new(),
                        text: q["question"].as_str().unwrap_or("").to_string(),
                        options: q["options"].as_array().into_iter().flatten().map(|o| (o["label"].as_str().unwrap_or("").to_string(), o["description"].as_str().unwrap_or("").to_string())).collect(),
                        answer: None,
                    })
                    .collect();
                let ids: Vec<Value> = qs.iter().map(|q| q["id"].clone()).collect();
                for m in &mut self.msgs {
                    m.streaming = false;
                }
                let ask = Ask { form: None, id: v["id"].to_string(), tool: "AskUserQuestion".into(), title: String::new(), detail: String::new(), input: json!({"codex": "input", "ids": ids}), reviewed: false, suggestions: Value::Null, questions, cmd: None, plain: false };
                self.push_ask(ask);
                return;
            }
            // Un servidor MCP que pide datos: no se sabe contestar.
            "mcpServer/elicitation/request" => return self.cx_result(&v["id"], json!({"action": "decline"})),
            _ => {
                self.write_line(&json!({"id": v["id"], "error": {"code": -32601, "message": "Cid no sabe hacer esto"}}));
                return;
            }
        };
        for m in &mut self.msgs {
            m.streaming = false;
        }
        let tool = if input["codex"] == "file" { kind_label("edit") } else if input["codex"] == "command" { kind_label("execute") } else { title.clone() };
        // Para saber si solo mira vale la orden de verdad, no el resumen que
        // hace Codex de ella; y sin red ni permisos de más.
        let cmd = (method == "item/commandExecution/requestApproval").then(|| {
            let raw = p["command"].as_str().unwrap_or("");
            crate::agentsafe::unwrap_shell(raw).unwrap_or_else(|| raw.to_string())
        });
        let more = ["networkApprovalContext", "additionalPermissions"].iter().any(|k| !p[*k].is_null());
        let plain = cmd.is_some() && !more && p["cwd"].as_str().is_some_and(|d| self.auto_read.as_deref() == Some(Path::new(d)));
        let ask = Ask { form: None, cmd, plain, id: v["id"].to_string(), tool, title, detail, input, reviewed: false, suggestions: if always { json!(["always"]) } else { Value::Null }, questions: vec![] };
        self.push_ask(ask);
    }

    /// Lo que cuenta mientras trabaja.
    fn cx_event(&mut self, method: &str, p: &Value) {
        // Al volver a lanzarlo en mitad de una conversación no repite nada.
        match method {
            "item/agentMessage/delta" => {
                let t = p["delta"].as_str().unwrap_or("");
                if let Some(i) = p["itemId"].as_str() {
                    self.codex.streamed.insert(i.to_string());
                }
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
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => self.cx_thinking(p["delta"].as_str().unwrap_or("")),
            "item/reasoning/summaryPartAdded" => {
                if let Some(m) = self.msgs.last_mut().filter(|m| m.role == Role::Thinking && m.streaming && !m.text.is_empty()) {
                    m.text.push_str("\n\n");
                }
            }
            "item/started" => self.cx_item_started(&p["item"]),
            "item/completed" => self.cx_item_completed(&p["item"]),
            "turn/plan/updated" => {
                self.todos = p["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| {
                        let status = match e["status"].as_str().unwrap_or("pending") {
                            "inProgress" => "in_progress",
                            s => s,
                        };
                        Todo { text: e["step"].as_str().unwrap_or("").to_string(), status: status.to_string(), active: String::new() }
                    })
                    .filter(|t| !t.text.is_empty())
                    .collect();
                self.todos_open = !self.todos.is_empty();
            }
            "thread/tokenUsage/updated" => {
                let u = &p["tokenUsage"];
                self.ctx_used = u["last"]["totalTokens"].as_u64().unwrap_or(self.ctx_used);
                self.ctx_max = u["modelContextWindow"].as_u64().unwrap_or(self.ctx_max);
                self.ctx_pct = if self.ctx_max > 0 { self.ctx_used as f64 * 100.0 / self.ctx_max as f64 } else { 0.0 };
            }
            "turn/completed" => {
                let turn = &p["turn"];
                if turn["status"] == "failed" {
                    let e = turn["error"]["message"].as_str().unwrap_or("error").to_string();
                    if !self.msgs.last().is_some_and(|m| m.role == Role::Error && m.text == e) {
                        self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
                    }
                }
                self.cx_turn_end();
            }
            "error" if p["willRetry"] != true => {
                let e = p["error"]["message"].as_str().unwrap_or("error").to_string();
                self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
            }
            "model/rerouted" => {
                if let Some(m) = p["toModel"].as_str() {
                    self.model_seen = m.to_string();
                }
            }
            "thread/compacted" => self.msgs.push(Msg { role: Role::Info, text: tr("Conversación resumida para liberar contexto.").into_owned(), streaming: false }),
            _ => {}
        }
    }

    /// Un trozo de lo que razona.
    fn cx_thinking(&mut self, t: &str) {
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

    fn cx_item_started(&mut self, item: &Value) {
        let Some(id) = item["id"].as_str() else { return };
        self.codex.items.insert(id.to_string(), item.clone());
        match item["type"].as_str() {
            // Cada mensaje, en su sitio (no pegado al de antes).
            Some("agentMessage") => {
                for m in &mut self.msgs {
                    m.streaming = false;
                }
            }
            Some("fileChange") => {
                // Cómo están los ficheros antes de cambiarlos (para deshacerlo).
                let paths = change_paths(item, &self.codex.cwd);
                let list = self.codex.snaps.entry(id.to_string()).or_default();
                for p in paths {
                    if !list.iter().any(|(q, _)| *q == p) {
                        let before = std::fs::read_to_string(&p).ok();
                        list.push((p, before));
                    }
                }
                self.cx_tool_line(item);
            }
            _ => self.cx_tool_line(item),
        }
    }

    fn cx_tool_line(&mut self, item: &Value) {
        let Some(line) = item_line(item) else { return };
        for m in &mut self.msgs {
            m.streaming = false;
        }
        self.msgs.push(Msg { role: Role::Tool, text: line.clone(), streaming: false });
        self.activity = line;
        match (item["type"].as_str(), item["command"].as_str()) {
            (Some("webSearch" | "imageView"), _) => {}
            (Some("mcpToolCall"), _) if crate::agentsafe::looks(&mcp_name(item)) => {}
            (Some("commandExecution"), Some(c)) => self.ran.push(crate::agentsafe::unwrap_shell(c).unwrap_or_else(|| c.to_string())),
            _ => self.acted = true,
        }
    }

    fn cx_item_completed(&mut self, item: &Value) {
        let id = item["id"].as_str().unwrap_or("");
        let status = item["status"].as_str().unwrap_or("");
        match item["type"].as_str() {
            // Sin trozos (los mensajes cortos llegan enteros al acabar).
            Some("agentMessage") if !self.codex.streamed.contains(id) => {
                let t = item["text"].as_str().unwrap_or("");
                if !t.is_empty() {
                    for m in &mut self.msgs {
                        m.streaming = false;
                    }
                    self.msgs.push(Msg { role: Role::Assistant, text: t.to_string(), streaming: false });
                    self.got_delta = true;
                }
            }
            Some("reasoning") => {
                if let Some(m) = self.msgs.last_mut().filter(|m| m.role == Role::Thinking) {
                    m.streaming = false;
                }
            }
            Some("commandExecution") if status == "failed" => {
                let out = item["aggregatedOutput"].as_str().unwrap_or("");
                let first: String = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect();
                let code = item["exitCode"].as_i64().map(|c| format!(" ({c})")).unwrap_or_default();
                self.msgs.push(Msg { role: Role::Error, text: format!("{}{code}", if first.is_empty() { tr("La orden ha fallado").into_owned() } else { first }), streaming: false });
                self.touched = true;
            }
            Some("commandExecution") => self.touched = true,
            Some("fileChange") => {
                let snaps = self.codex.snaps.remove(id).unwrap_or_default();
                self.touched = true;
                if status == "failed" {
                    self.msgs.push(Msg { role: Role::Error, text: tr("No se ha podido cambiar el fichero").into_owned(), streaming: false });
                    return;
                }
                let turn = self.msgs.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
                for (path, before) in snaps {
                    if std::fs::read_to_string(&path).ok() != before {
                        self.changes.push(Change { turn, path, before });
                    }
                }
            }
            Some("mcpToolCall") if item["error"].is_object() => {
                let e = item["error"]["message"].as_str().unwrap_or("error").to_string();
                self.msgs.push(Msg { role: Role::Error, text: e, streaming: false });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_herramientas_de_otros() {
        let line = |server: &str, tool: &str| item_line(&json!({"type": "mcpToolCall", "server": server, "tool": tool, "arguments": {"path": "a.c"}})).unwrap();
        assert_eq!(line("cid-editor", "run_tests"), "Pasar las pruebas  a.c");
        assert_eq!(line("otro", "cosa"), "Herramienta  otro/cosa");
    }

    fn state() -> AgentState {
        let mut a = AgentState { cur: CODEX_ID.into(), ..Default::default() };
        a.codex.ready = true;
        a.codex.mode = "default".into();
        a.session = Some("t".into());
        a
    }

    fn ev(method: &str, params: Value) -> Value {
        json!({"method": method, "params": params})
    }

    #[test]
    fn texto_razonamiento_y_ordenes() {
        let mut a = state();
        a.handle_codex(&ev("item/reasoning/summaryTextDelta", json!({"itemId": "r", "delta": "Pienso"})));
        a.handle_codex(&ev("item/reasoning/summaryTextDelta", json!({"itemId": "r", "delta": " más"})));
        a.handle_codex(&ev("item/started", json!({"item": {"type": "agentMessage", "id": "m1", "text": ""}})));
        a.handle_codex(&ev("item/agentMessage/delta", json!({"itemId": "m1", "delta": "Hola"})));
        a.handle_codex(&ev("item/agentMessage/delta", json!({"itemId": "m1", "delta": " mundo"})));
        a.handle_codex(&ev("item/completed", json!({"item": {"type": "agentMessage", "id": "m1", "text": "Hola mundo"}})));
        a.handle_codex(&ev("item/started", json!({"item": {"type": "commandExecution", "id": "c1", "command": "/usr/bin/bash -lc 'ls -la'", "commandActions": [], "status": "inProgress"}})));
        a.handle_codex(&ev("item/completed", json!({"item": {"type": "commandExecution", "id": "c1", "command": "/usr/bin/bash -lc 'ls -la'", "commandActions": [], "status": "failed", "exitCode": 2, "aggregatedOutput": "ls: no existe\n"}})));
        // Un mensaje que llega entero, sin trozos.
        a.handle_codex(&ev("item/started", json!({"item": {"type": "agentMessage", "id": "m2", "text": ""}})));
        a.handle_codex(&ev("item/completed", json!({"item": {"type": "agentMessage", "id": "m2", "text": "Listo"}})));
        a.handle_codex(&ev("turn/plan/updated", json!({"plan": [{"step": "Uno", "status": "completed"}, {"step": "Dos", "status": "inProgress"}]})));
        a.handle_codex(&ev("thread/tokenUsage/updated", json!({"tokenUsage": {"last": {"totalTokens": 500}, "total": {"totalTokens": 900}, "modelContextWindow": 1000}})));
        let roles: Vec<Role> = a.msgs.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::Thinking, Role::Assistant, Role::Tool, Role::Error, Role::Assistant]);
        assert_eq!(a.msgs[0].text, "Pienso más");
        assert_eq!(a.msgs[1].text, "Hola mundo");
        assert!(a.msgs[2].text.ends_with("ls -la"));
        assert_eq!(a.msgs[3].text, "ls: no existe (2)");
        assert_eq!(a.msgs[4].text, "Listo");
        assert_eq!(a.todos[1].status, "in_progress");
        assert_eq!(a.ctx_pct.round() as u64, 50);
    }

    #[test]
    fn permisos_y_preguntas() {
        let mut a = state();
        a.handle_codex(&ev("item/started", json!({"item": {"type": "fileChange", "id": "f1", "status": "inProgress", "changes": [{"path": "/tmp/no-existe-cid/a.txt", "kind": {"type": "add"}, "diff": "hola\n"}]}})));
        a.handle_codex(&json!({"id": 0, "method": "item/fileChange/requestApproval", "params": {"itemId": "f1", "threadId": "t", "turnId": "u"}}));
        a.handle_codex(&json!({"id": 1, "method": "item/commandExecution/requestApproval", "params": {"itemId": "c", "command": "/usr/bin/bash -lc 'make'", "availableDecisions": ["accept", "cancel"]}}));
        let ask = a.ask.take().unwrap();
        assert_eq!(ask.id, "0");
        assert!(ask.title.ends_with("a.txt"));
        assert_eq!(ask.detail, "hola");
        assert!(ask.suggestions.is_array());
        assert_eq!(a.ask_queue.len(), 1);
        let cmd = a.ask_queue.pop_front().unwrap();
        assert_eq!(cmd.detail, "make");
        assert!(cmd.suggestions.is_null());
        // Sin CLI no se escribe nada, pero se apunta el «no».
        a.codex_answer(ask, AskAct::Deny);
        assert_eq!(a.msgs.last().unwrap().role, Role::Info);
        // Las preguntas: se contestan una a una.
        a.handle_codex(&json!({"id": 2, "method": "item/tool/requestUserInput", "params": {"itemId": "q", "isBlocking": true, "threadId": "t", "turnId": "u", "questions": [{"id": "a", "header": "A", "question": "¿Uno?", "options": [{"label": "Sí", "description": ""}]}, {"id": "b", "header": "B", "question": "¿Dos?"}]}}));
        let ask = a.ask.take().unwrap();
        assert_eq!(ask.questions.len(), 2);
        a.codex_answer(ask, AskAct::Answer(0, "Sí".into()));
        assert_eq!(a.ask.as_ref().unwrap().questions[0].answer.as_deref(), Some("Sí"));
        // Con «Todo, sin preguntar» no se pregunta.
        a.codex.mode = "bypassPermissions".into();
        a.ask = None;
        a.handle_codex(&json!({"id": 3, "method": "item/commandExecution/requestApproval", "params": {"itemId": "c", "command": "make"}}));
        assert!(a.ask.is_none());
    }

    #[test]
    fn deshacer_lo_que_cambia() {
        let dir = std::env::temp_dir().join(format!("cid-codex-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("a.txt");
        std::fs::write(&f, "antes\n").unwrap();
        let mut a = state();
        a.codex.cwd = dir.clone();
        a.msgs.push(Msg { role: Role::User, text: "cámbialo".into(), streaming: false });
        let item = json!({"type": "fileChange", "id": "f1", "status": "inProgress", "changes": [{"path": "a.txt", "kind": {"type": "update"}, "diff": "-antes\n+después\n"}, {"path": "nuevo.txt", "kind": {"type": "add"}, "diff": "x\n"}]});
        a.handle_codex(&ev("item/started", json!({"item": item})));
        std::fs::write(&f, "después\n").unwrap();
        std::fs::write(dir.join("nuevo.txt"), "x\n").unwrap();
        let mut done = item.clone();
        done["status"] = json!("completed");
        a.handle_codex(&ev("item/completed", json!({"item": done})));
        assert_eq!(a.changes.len(), 2);
        assert_eq!(a.changes[0].before.as_deref(), Some("antes\n"));
        assert_eq!(a.changes[1].before, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conversacion_retomada() {
        let mut a = state();
        a.msgs.push(Msg { role: Role::Info, text: tr("Cargando la conversación…").into_owned(), streaming: false });
        a.cx_replay(&json!({"data": [
            {"item": {"type": "userMessage", "id": "u", "content": [{"type": "text", "text": "[Cid] Fichero abierto: a.rs"}, {"type": "text", "text": "Hola"}]}},
            {"item": {"type": "reasoning", "id": "r", "summary": ["Pienso"]}},
            {"item": {"type": "commandExecution", "id": "c", "command": "bash -lc 'ls'", "commandActions": [{"type": "listFiles", "command": "ls"}]}},
            {"item": {"type": "agentMessage", "id": "m", "text": "Adiós"}}
        ], "nextCursor": null}));
        let got: Vec<(Role, &str)> = a.msgs.iter().map(|m| (m.role, m.text.as_str())).collect();
        assert_eq!(got[0], (Role::User, "Hola"));
        assert_eq!(got[1], (Role::Thinking, "Pienso"));
        assert_eq!(got[2].0, Role::Tool);
        assert_eq!(got[3], (Role::Assistant, "Adiós"));
    }

    #[test]
    fn ordenes_sin_envoltorio() {
        assert_eq!(command_line(&json!({"command": "/usr/bin/bash -lc 'cat a.txt'"})), "cat a.txt");
        assert_eq!(command_line(&json!({"command": "make", "commandActions": []})), "make");
        assert_eq!(command_line(&json!({"command": "x", "commandActions": [{"command": "rg foo"}]})), "rg foo");
    }
}
