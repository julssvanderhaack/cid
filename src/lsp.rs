//! Un cliente LSP mínimo para el autocompletado: arranca el servidor del
//! lenguaje si está instalado (rust-analyzer, clangd, pyright, gopls, ada_language_server...), le
//! cuenta el texto abierto y le pide qué se puede escribir en el cursor.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};

/// El servidor de cada lenguaje (por el nombre de su gramática): sus órdenes
/// posibles y el identificador que LSP le da al lenguaje.
pub fn server_for(syntax: &str) -> Option<(&'static [&'static [&'static str]], &'static str)> {
    Some(match syntax {
        "Rust" => (&[&["rust-analyzer"]], "rust"),
        "C" => (&[&["clangd"]], "c"),
        "C++" => (&[&["clangd"]], "cpp"),
        "Objective-C" => (&[&["clangd"]], "objective-c"),
        "Python" => (&[&["pyright-langserver", "--stdio"], &["basedpyright-langserver", "--stdio"], &["pylsp"], &["jedi-language-server"]], "python"),
        "JavaScript" | "JavaScript (Babel)" => (&[&["typescript-language-server", "--stdio"]], "javascript"),
        "TypeScript" => (&[&["typescript-language-server", "--stdio"]], "typescript"),
        "TypeScriptReact" => (&[&["typescript-language-server", "--stdio"]], "typescriptreact"),
        "Go" => (&[&["gopls"]], "go"),
        "Lua" => (&[&["lua-language-server"]], "lua"),
        "Bourne Again Shell (bash)" => (&[&["bash-language-server", "start"]], "shellscript"),
        "JSON" => (&[&["vscode-json-language-server", "--stdio"]], "json"),
        "HTML" => (&[&["vscode-html-language-server", "--stdio"]], "html"),
        "CSS" => (&[&["vscode-css-language-server", "--stdio"]], "css"),
        "Java" => (&[&["jdtls"]], "java"),
        "Zig" => (&[&["zls"]], "zig"),
        "TOML" => (&[&["taplo", "lsp", "stdio"]], "toml"),
        "YAML" => (&[&["yaml-language-server", "--stdio"]], "yaml"),
        "C#" => (&[&["csharp-ls"]], "csharp"),
        "Kotlin" => (&[&["kotlin-language-server"]], "kotlin"),
        "PHP" => (&[&["intelephense", "--stdio"]], "php"),
        "Ruby" => (&[&["ruby-lsp"], &["solargraph", "stdio"]], "ruby"),
        "Ada" => (&[&["ada_language_server"]], "ada"),
        "LaTeX" | "TeX" | "BibTeX" => (&[&["texlab"]], "latex"),
        _ => return None,
    })
}

pub fn in_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
        .unwrap_or(false)
}

pub struct Completion {
    pub label: String,
    pub insert: String,
    pub detail: String,
    pub kind: u64,
}

/// Un sitio de un fichero: línea y columna (en UTF-16, como lo cuenta LSP).
#[derive(Clone, Debug)]
pub struct Location {
    pub path: PathBuf,
    pub line: usize,
    pub col16: usize,
}

/// Un aviso o un error del servidor sobre el texto.
#[derive(Clone, Debug)]
pub struct Diag {
    pub line: usize,
    pub col16: usize,
    pub end_line: usize,
    pub end_col16: usize,
    pub severity: u8, // 1 error, 2 aviso, 3 información, 4 pista
    pub message: String,
    /// Tal como vino: se devuelve al pedir los arreglos de esa línea.
    pub raw: Value,
}

/// Un arreglo o una refactorización que ofrece el servidor.
#[derive(Clone, Debug)]
pub struct CodeAction {
    pub title: String,
    pub kind: String,
    pub preferred: bool,
    /// Los cambios, si ya vienen; si no, se piden (`resolve`) o hay que ejecutar `command`.
    pub edit: Option<Vec<(PathBuf, Vec<TextEdit>)>>,
    pub command: Option<Value>,
    pub raw: Value,
}

/// Una pista en línea: (línea, columna UTF-16, texto, 1 tipo · 2 parámetro).
pub type Hint = (usize, usize, String, u8);

/// Un cambio de texto que pide el servidor (al renombrar).
#[derive(Clone, Debug)]
pub struct TextEdit {
    pub line: usize,
    pub col16: usize,
    pub end_line: usize,
    pub end_col16: usize,
    pub text: String,
}

pub enum Event {
    Completion(i64, Vec<Completion>),
    Locations(i64, Vec<Location>),
    Hover(i64, String),
    Signature(i64, String),
    Rename(i64, Vec<(PathBuf, Vec<TextEdit>)>),
    Actions(i64, Vec<CodeAction>),
    Resolved(i64, CodeAction),
    /// El servidor pide que se apliquen unos cambios (tras ejecutar una orden).
    ApplyEdit(Vec<(PathBuf, Vec<TextEdit>)>),
    Hints(i64, Vec<Hint>),
    /// Las funciones que hay en un sitio (para la jerarquía de llamadas), tal cual.
    CallItems(i64, Vec<Value>),
    /// Quién llama a una función, o a quién llama.
    Calls(i64, Vec<Call>),
    Diagnostics(PathBuf, Vec<Diag>),
    Failed(i64),
}

#[derive(Clone, Copy)]
enum Req {
    Complete,
    Locations,
    Hover,
    Signature,
    Rename,
    Actions,
    Resolve,
    Exec,
    Hints,
    Prepare,
    /// true: quién llama; false: a quién llama.
    Calls(bool),
}

/// Una llamada de la jerarquía: la otra función y dónde ir.
#[derive(Clone, Debug)]
pub struct Call {
    pub name: String,
    pub path: PathBuf,
    pub line: usize,
    pub col16: usize,
    /// Cuántas veces.
    pub times: usize,
}

pub struct Lsp {
    pub name: String,
    child: Child,
    /// Lo que se manda va a un hilo que lo escribe: un fichero grande entero
    /// en cada cambio no debe frenar la interfaz.
    out: std::sync::mpsc::Sender<Value>,
    rx: Receiver<Value>,
    next_id: i64,
    ready: bool,
    /// Se ha cerrado solo (y ya se ha apuntado).
    gone: bool,
    /// Quiere que se le avise al guardar, y si además quiere el texto.
    on_save: Option<bool>,
    queue: Vec<Value>,
    open: HashMap<PathBuf, (i64, u64)>, // la versión mandada y la del texto
    pending: HashMap<i64, Req>,
}

fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..(i + 3).min(bytes.len())]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(crate::sys::url_path(&String::from_utf8_lossy(&out)))
}

fn pos(v: &Value) -> (usize, usize) {
    (v["line"].as_u64().unwrap_or(0) as usize, v["character"].as_u64().unwrap_or(0) as usize)
}

fn edits_of(v: &Value) -> Vec<TextEdit> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    let (line, col16) = pos(&e["range"]["start"]);
                    let (end_line, end_col16) = pos(&e["range"]["end"]);
                    TextEdit { line, col16, end_line, end_col16, text: e["newText"].as_str().unwrap_or("").to_string() }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// El texto de un `hover`: una cadena, un {value} o una lista de ellos.
fn hover_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(hover_text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n"),
        Value::Object(o) => o.get("value").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

fn uri(path: &Path) -> String {
    let mut s = String::from("file://");
    // En Windows, `C:\a\b` es `file:///C:/a/b`.
    let p = path.to_string_lossy().replace('\\', "/");
    if !p.starts_with('/') {
        s.push('/');
    }
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) || (cfg!(windows) && b == b':') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

impl Lsp {
    /// Ha contestado al saludo: ya se le puede preguntar.
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn start(cmd: &[&str], root: &Path, ctx: &egui::Context) -> Option<Self> {
        let mut server = crate::sys::command(cmd[0]);
        server.args(&cmd[1..]).current_dir(root);
        let mut child = crate::apart::with(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdin = child.stdin.take()?;
        let (out, out_rx) = channel::<Value>();
        std::thread::Builder::new()
            .name("cid-lsp-out".into())
            .spawn(move || {
                for v in out_rx {
                    let body = v.to_string();
                    if write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).and_then(|_| stdin.flush()).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        let stdout = child.stdout.take()?;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    match r.read_line(&mut line) {
                        Ok(0) | Err(_) => return,
                        _ => {}
                    }
                    let line = line.trim();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; len];
                if r.read_exact(&mut body).is_err() {
                    return;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                    if tx.send(v).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
        let mut lsp = Self {
            name: cmd[0].to_string(),
            child,
            out,
            rx,
            next_id: 1,
            ready: false,
            gone: false,
            on_save: None,
            queue: vec![],
            open: HashMap::new(),
            pending: HashMap::new(),
        };
        let root_uri = uri(root);
        lsp.write(json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": [{"uri": root_uri, "name": root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()}],
                "capabilities": {
                    "textDocument": {
                        "synchronization": {"didSave": true},
                        "completion": {"completionItem": {"snippetSupport": false, "documentationFormat": ["plaintext"]}},
                        "hover": {"contentFormat": ["plaintext", "markdown"]},
                        "signatureHelp": {"signatureInformation": {"documentationFormat": ["plaintext"]}},
                        "definition": {"linkSupport": false},
                        "declaration": {"linkSupport": false},
                        "implementation": {"linkSupport": false},
                        "references": {},
                        "rename": {"prepareSupport": false},
                        "codeAction": {
                            "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["", "quickfix", "refactor", "refactor.extract", "refactor.inline", "refactor.rewrite", "source", "source.organizeImports", "source.fixAll"]}},
                            "isPreferredSupport": true,
                            "dataSupport": true,
                            "resolveSupport": {"properties": ["edit"]}
                        },
                        "inlayHint": {},
                        "callHierarchy": {},
                        "publishDiagnostics": {"relatedInformation": false}
                    },
                    "workspace": {"applyEdit": true, "workspaceEdit": {"documentChanges": true}, "configuration": true}
                },
                "clientInfo": {"name": "Cid Text Editor"}
            }
        }));
        Some(lsp)
    }

    fn write(&mut self, v: Value) {
        let _ = self.out.send(v);
    }

    fn send(&mut self, v: Value) {
        if self.ready {
            self.write(v);
        } else {
            // Mientras arranca, de cada fichero solo hace falta el último texto
            // (si no, un servidor que no acaba de arrancar llenaba la memoria
            // con una copia entera del fichero por cada tecla).
            if v["method"] == "textDocument/didChange" {
                let u = v["params"]["textDocument"]["uri"].clone();
                self.queue.retain(|q| !(q["method"] == "textDocument/didChange" && q["params"]["textDocument"]["uri"] == u));
            }
            self.queue.push(v);
        }
    }

    /// Cuenta al servidor el texto del fichero si ha cambiado.
    pub fn sync(&mut self, path: &Path, lang: &str, version: u64, text: impl FnOnce() -> String) {
        let u = uri(path);
        match self.open.get_mut(path) {
            None => {
                self.open.insert(path.to_path_buf(), (1, version));
                self.send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {"uri": u, "languageId": lang, "version": 1, "text": text()}}}));
            }
            Some((sent, v)) if *v != version => {
                *sent += 1;
                *v = version;
                let n = *sent;
                self.send(json!({"jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": {"textDocument": {"uri": u, "version": n}, "contentChanges": [{"text": text()}]}}));
            }
            _ => {}
        }
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.open.contains_key(path)
    }

    /// Lo que tiene de ese fichero ya está en el disco. Muchos servidores
    /// (rust-analyzer con `cargo check`, clangd con las cabeceras) no vuelven
    /// a comprobar hasta que se les dice. Si aún está arrancando no hace falta.
    pub fn saved(&mut self, path: &Path, text: &str) {
        let Some(with_text) = self.on_save.filter(|_| self.is_open(path)) else { return };
        let mut params = json!({"textDocument": {"uri": uri(path)}});
        if with_text {
            params["text"] = json!(text);
        }
        self.send(json!({"jsonrpc": "2.0", "method": "textDocument/didSave", "params": params}));
    }

    /// Ficheros del proyecto que han cambiado en el disco, abiertos o no.
    pub fn disk_changed(&mut self, changes: &[(PathBuf, crate::disk::Change)]) {
        if self.ready {
            let list: Vec<Value> = changes.iter().map(|(p, c)| json!({"uri": uri(p), "type": *c as u8})).collect();
            self.write(json!({"jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles", "params": {"changes": list}}));
        }
    }

    /// Los ficheros que tiene abiertos, con la versión que conoce de cada uno.
    pub fn open_files(&self) -> Vec<(PathBuf, u64)> {
        self.open.iter().map(|(p, v)| (p.clone(), v.1)).collect()
    }

    pub fn close(&mut self, path: &Path) {
        if self.open.remove(path).is_some() {
            self.send(json!({"jsonrpc": "2.0", "method": "textDocument/didClose", "params": {"textDocument": {"uri": uri(path)}}}));
        }
    }

    fn ask(&mut self, req: Req, method: &str, path: &Path, line: usize, col16: usize, extra: Option<(&str, Value)>) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        let mut params = json!({"textDocument": {"uri": uri(path)}, "position": {"line": line, "character": col16}});
        if let Some((k, v)) = extra {
            params[k] = v;
        }
        self.pending.insert(id, req);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    /// Pide el autocompletado en (línea, columna UTF-16); devuelve el número de la petición.
    pub fn complete(&mut self, path: &Path, line: usize, col16: usize) -> i64 {
        self.ask(Req::Complete, "textDocument/completion", path, line, col16, None)
    }

    /// `what`: definition, declaration, implementation, typeDefinition o references.
    pub fn locations(&mut self, what: &str, path: &Path, line: usize, col16: usize) -> i64 {
        let extra = (what == "references").then(|| ("context", json!({"includeDeclaration": true})));
        self.ask(Req::Locations, &format!("textDocument/{what}"), path, line, col16, extra)
    }

    pub fn hover(&mut self, path: &Path, line: usize, col16: usize) -> i64 {
        self.ask(Req::Hover, "textDocument/hover", path, line, col16, None)
    }

    pub fn signature(&mut self, path: &Path, line: usize, col16: usize) -> i64 {
        self.ask(Req::Signature, "textDocument/signatureHelp", path, line, col16, None)
    }

    fn request(&mut self, req: Req, method: &str, params: Value) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        self.pending.insert(id, req);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    /// Los arreglos y refactorizaciones para un trozo, con los errores que lo tocan.
    pub fn code_actions(&mut self, path: &Path, from: (usize, usize), to: (usize, usize), diags: Vec<Value>) -> i64 {
        self.request(
            Req::Actions,
            "textDocument/codeAction",
            json!({"textDocument": {"uri": uri(path)},
                   "range": {"start": {"line": from.0, "character": from.1}, "end": {"line": to.0, "character": to.1}},
                   "context": {"diagnostics": diags, "triggerKind": 1}}),
        )
    }

    /// Pide los cambios de un arreglo que vino sin ellos.
    pub fn resolve(&mut self, action: &CodeAction) -> i64 {
        self.request(Req::Resolve, "codeAction/resolve", action.raw.clone())
    }

    /// Ejecuta una orden del servidor (que luego pedirá aplicar cambios).
    pub fn execute(&mut self, command: &Value) -> i64 {
        self.request(Req::Exec, "workspace/executeCommand", json!({"command": command["command"], "arguments": command.get("arguments").cloned().unwrap_or(json!([]))}))
    }

    /// Las pistas en línea (tipos, nombres de parámetros) de unas líneas.
    pub fn inlay_hints(&mut self, path: &Path, first: usize, last: usize) -> i64 {
        self.request(
            Req::Hints,
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": uri(path)}, "range": {"start": {"line": first, "character": 0}, "end": {"line": last + 1, "character": 0}}}),
        )
    }

    /// La función que hay en un sitio, para luego pedir sus llamadas.
    pub fn prepare_calls(&mut self, path: &Path, line: usize, col16: usize) -> i64 {
        self.ask(Req::Prepare, "textDocument/prepareCallHierarchy", path, line, col16, None)
    }

    /// Quién llama a `item` (incoming) o a quién llama (outgoing).
    pub fn calls(&mut self, item: &Value, incoming: bool) -> i64 {
        let method = if incoming { "callHierarchy/incomingCalls" } else { "callHierarchy/outgoingCalls" };
        self.request(Req::Calls(incoming), method, json!({"item": item}))
    }

    pub fn rename(&mut self, path: &Path, line: usize, col16: usize, new_name: &str) -> i64 {
        self.ask(Req::Rename, "textDocument/rename", path, line, col16, Some(("newName", json!(new_name))))
    }

    /// Lo que ha llegado del servidor.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        loop {
            let msg = match self.rx.try_recv() {
                Ok(m) => m,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !std::mem::replace(&mut self.gone, true) {
                        crate::diag::note(crate::diag::Area::Code, crate::diag::Level::Warn, "Se ha cerrado un servidor de lenguaje", &[]);
                    }
                    break;
                }
                Err(_) => break,
            };
            let id = msg.get("id").cloned();
            if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
                if method == "textDocument/publishDiagnostics" {
                    let p = &msg["params"];
                    if let Some(path) = p["uri"].as_str().and_then(path_of) {
                        let list = p["diagnostics"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .take(500)
                                    .map(|d| {
                                        let (line, col16) = pos(&d["range"]["start"]);
                                        let (end_line, end_col16) = pos(&d["range"]["end"]);
                                        Diag {
                                            line,
                                            col16,
                                            end_line,
                                            end_col16,
                                            severity: d["severity"].as_u64().unwrap_or(1) as u8,
                                            message: d["message"].as_str().unwrap_or("").to_string(),
                                            raw: d.clone(),
                                        }
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        out.push(Event::Diagnostics(path, list));
                    }
                    continue;
                }
                // Una petición del servidor: aplicar cambios se hace; lo demás, nada.
                if method == "workspace/applyEdit" {
                    out.push(Event::ApplyEdit(workspace_edit(&msg["params"]["edit"])));
                }
                if let Some(id) = id {
                    let result = if method == "workspace/applyEdit" {
                        json!({"applied": true})
                    } else if method == "workspace/configuration" {
                        let n = msg["params"]["items"].as_array().map(|a| a.len()).unwrap_or(0);
                        Value::Array(vec![Value::Null; n])
                    } else {
                        Value::Null
                    };
                    self.write(json!({"jsonrpc": "2.0", "id": id, "result": result}));
                }
                continue;
            }
            let Some(id) = id.and_then(|i| i.as_i64()) else { continue };
            if id == 0 {
                self.ready = true;
                self.on_save = wants_save(&msg["result"]["capabilities"]["textDocumentSync"]);
                self.write(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
                for v in std::mem::take(&mut self.queue) {
                    self.write(v);
                }
                continue;
            }
            let Some(req) = self.pending.remove(&id) else { continue };
            let result = &msg["result"];
            if msg.get("error").is_some() && !matches!(req, Req::Complete) {
                out.push(Event::Failed(id));
                continue;
            }
            match req {
                Req::Complete => {
                    let items = result.as_array().or_else(|| result["items"].as_array());
                    let list = items
                        .map(|items| {
                            items
                                .iter()
                                .take(400)
                                .filter_map(|it| {
                                    let label = it["label"].as_str()?.trim().to_string();
                                    let insert = it["textEdit"]["newText"]
                                        .as_str()
                                        .or_else(|| it["insertText"].as_str())
                                        .unwrap_or(&label)
                                        .to_string();
                                    let detail = it["detail"].as_str().unwrap_or("").lines().next().unwrap_or("").to_string();
                                    Some(Completion { label, insert, detail, kind: it["kind"].as_u64().unwrap_or(0) })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(Event::Completion(id, list));
                }
                Req::Locations => {
                    let one = [result.clone()];
                    let arr: &[Value] = match result {
                        Value::Array(a) => a,
                        Value::Object(_) => &one,
                        _ => &[],
                    };
                    let list = arr
                        .iter()
                        .filter_map(|l| {
                            // Location o LocationLink.
                            let (u, range) = match l.get("uri") {
                                Some(u) => (u, &l["range"]),
                                None => (&l["targetUri"], &l["targetSelectionRange"]),
                            };
                            let (line, col16) = pos(&range["start"]);
                            Some(Location { path: path_of(u.as_str()?)?, line, col16 })
                        })
                        .collect();
                    out.push(Event::Locations(id, list));
                }
                Req::Hover => out.push(Event::Hover(id, hover_text(&result["contents"]).trim().to_string())),
                Req::Signature => {
                    let active = result["activeSignature"].as_u64().unwrap_or(0) as usize;
                    let label = result["signatures"][active]["label"].as_str().or_else(|| result["signatures"][0]["label"].as_str());
                    out.push(Event::Signature(id, label.unwrap_or("").to_string()));
                }
                Req::Rename => out.push(Event::Rename(id, workspace_edit(result))),
                Req::Actions => {
                    let list = result.as_array().map(|a| a.iter().filter_map(code_action).collect()).unwrap_or_default();
                    out.push(Event::Actions(id, list));
                }
                Req::Resolve => {
                    if let Some(a) = code_action(result) {
                        out.push(Event::Resolved(id, a));
                    }
                }
                Req::Exec => {}
                Req::Prepare => out.push(Event::CallItems(id, result.as_array().cloned().unwrap_or_default())),
                Req::Calls(incoming) => {
                    let list = result
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|c| {
                                    let item = if incoming { &c["from"] } else { &c["to"] };
                                    let ranges = c["fromRanges"].as_array().map(|r| r.len()).unwrap_or(0);
                                    // Quien llama: al sitio de la llamada; a quien se llama: a su definición.
                                    let (u, at) = match c["fromRanges"].get(0) {
                                        Some(r) if incoming => (item["uri"].as_str()?, pos(&r["start"])),
                                        _ => (item["uri"].as_str()?, pos(&item["selectionRange"]["start"])),
                                    };
                                    Some(Call {
                                        name: item["name"].as_str().unwrap_or("").to_string(),
                                        path: path_of(u)?,
                                        line: at.0,
                                        col16: at.1,
                                        times: ranges.max(1),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(Event::Calls(id, list));
                }
                Req::Hints => {
                    let list = result
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .take(5000)
                                .map(|h| {
                                    let (line, col16) = pos(&h["position"]);
                                    let label = match &h["label"] {
                                        Value::String(s) => s.clone(),
                                        Value::Array(parts) => parts.iter().filter_map(|p| p["value"].as_str()).collect(),
                                        _ => String::new(),
                                    };
                                    (line, col16, label.trim().to_string(), h["kind"].as_u64().unwrap_or(0) as u8)
                                })
                                .filter(|h| !h.2.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(Event::Hints(id, list));
                }
            }
        }
        out
    }
}

/// Si el servidor quiere saber que se ha guardado (y si quiere el texto), según
/// su `textDocumentSync`. Los que solo dan un número lo quieren sin el texto.
fn wants_save(sync: &Value) -> Option<bool> {
    match &sync["save"] {
        Value::Bool(true) => Some(false),
        Value::Object(o) => Some(o.get("includeText").and_then(|v| v.as_bool()).unwrap_or(false)),
        _ => sync.as_u64().filter(|n| *n > 0).map(|_| false),
    }
}

#[test]
fn quien_quiere_saber_que_se_ha_guardado() {
    assert_eq!(wants_save(&json!({"openClose": true, "change": 2, "save": true})), Some(false));
    assert_eq!(wants_save(&json!({"save": {"includeText": true}})), Some(true));
    assert_eq!(wants_save(&json!({"save": {}})), Some(false));
    assert_eq!(wants_save(&json!(2)), Some(false));
    for no in [json!({"openClose": true}), json!({"save": false}), json!(0), Value::Null] {
        assert_eq!(wants_save(&no), None, "{no}");
    }
}

/// Los cambios de un WorkspaceEdit, por fichero.
fn workspace_edit(v: &Value) -> Vec<(PathBuf, Vec<TextEdit>)> {
    let mut files: Vec<(PathBuf, Vec<TextEdit>)> = Vec::new();
    if let Some(changes) = v["changes"].as_object() {
        for (u, e) in changes {
            if let Some(p) = path_of(u) {
                files.push((p, edits_of(e)));
            }
        }
    }
    if let Some(docs) = v["documentChanges"].as_array() {
        for d in docs {
            // Crear o renombrar ficheros no se hace; solo los cambios de texto.
            if let Some(p) = d["textDocument"]["uri"].as_str().and_then(path_of) {
                files.push((p, edits_of(&d["edits"])));
            }
        }
    }
    files
}

/// Un CodeAction o un Command suelto.
fn code_action(v: &Value) -> Option<CodeAction> {
    let title = v["title"].as_str()?.to_string();
    if v["command"].is_string() {
        // Un Command: el título y la orden con sus argumentos.
        return Some(CodeAction { title, kind: String::new(), preferred: false, edit: None, command: Some(v.clone()), raw: v.clone() });
    }
    if v.get("disabled").is_some() {
        return None;
    }
    Some(CodeAction {
        title,
        kind: v["kind"].as_str().unwrap_or("").to_string(),
        preferred: v["isPreferred"].as_bool().unwrap_or(false),
        edit: v.get("edit").filter(|e| e.is_object()).map(workspace_edit),
        command: v.get("command").filter(|c| c.is_object()).cloned(),
        raw: v.clone(),
    })
}

impl Drop for Lsp {
    fn drop(&mut self) {
        self.write(json!({"jsonrpc": "2.0", "id": 999_999, "method": "shutdown"}));
        self.write(json!({"jsonrpc": "2.0", "method": "exit"}));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
