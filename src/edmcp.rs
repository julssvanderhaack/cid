//! Lo que sabe el editor, para el agente de IA del panel: los errores del
//! analizador, dónde se usa un símbolo y dónde se define, renombrarlo en todo
//! el proyecto, las pruebas y abrir un fichero. Sin esto el agente lo busca
//! con grep o compilando, más despacio y con menos tino.
//!
//! Son dos mitades. El agente lanza `cid --mcp-editor <fichero>`, un servidor
//! MCP por la entrada y la salida, sin ventana, que le pasa cada petición a
//! la ventana de Cid por un puerto de esta máquina (127.0.0.1). El puerto y
//! una clave van en ese fichero, que solo puede leer el usuario (como hace
//! `instance.rs`): la clave no se ve en la lista de procesos. La ventana lo
//! hace en `editor_mcp_tick`, y solo con lo que hay dentro del proyecto.

use crate::app::App;
use crate::code::Wait;
use crate::lsp::{Location, TextEdit};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Lo que se espera a que la ventana coja la petición: una que no se ve (en
/// otro escritorio, minimizada) no se dibuja y no la lee.
const PICK: Duration = Duration::from_secs(12);
/// Lo más que se espera a unas pruebas.
const TESTS: Duration = Duration::from_secs(14 * 60);
/// Y al servidor de lenguaje.
const LSP: Duration = Duration::from_secs(30);

/// Las que solo miran: se le permiten a Claude sin preguntar.
pub const READ_ONLY: &[&str] = &["diagnostics", "references", "definition", "symbols", "open_file"];

// ---- la mitad del agente ----

/// `cid --mcp-editor <fichero>`: no vuelve hasta que el agente cierra la entrada.
pub fn run(args: &[String]) -> i32 {
    let Some(file) = args.first() else { return 2 };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(m) => serve(&m, |tool, args| ask_window(Path::new(file), tool, args)),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}})),
        };
        if let Some(r) = reply {
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    0
}

fn serve(msg: &Value, call: impl Fn(&str, &Value) -> Result<String, String>) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cid-editor", "title": "Cid · editor", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Lo que sabe el editor Cid del proyecto abierto. Prefiérelas a grep y a compilar: `references` y `definition` entienden el código (no el texto), `rename` cambia un símbolo en todo el proyecto de una vez, `diagnostics` da los errores del analizador tras editar un fichero, y `run_tests` pasa las pruebas y las deja en el panel del usuario. Para ver lo que haces: `run_app` ejecuta el programa y `screenshot` te enseña su ventana. Las líneas se cuentan desde 1."
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            let (text, bad) = match call(msg.pointer("/params/name").and_then(Value::as_str).unwrap_or(""), &args) {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            let name = msg.pointer("/params/name").and_then(Value::as_str);
            // De una captura llega la ruta: al agente va la imagen.
            match (!bad && name == Some("screenshot")).then(|| crate::shot::read(Path::new(&text))).flatten() {
                Some(png) => json!({"content": [{"type": "image", "mimeType": "image/png", "data": crate::agent::b64(&png)}], "isError": false}),
                None => json!({"content": [{"type": "text", "text": text}], "isError": bad}),
            }
        }
        m => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no existe el método {m}")}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn tools() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let path = s("El fichero, relativo a la carpeta del proyecto (o absoluto, dentro de ella)");
    let line = json!({"type": "integer", "description": "La línea donde está el símbolo, desde 1 (si no, la primera vez que sale en el fichero)"});
    let sym = s("El nombre, tal como está escrito en esa línea");
    let tool = |name: &str, title: &str, desc: &str, props: Value, req: &[&str]| {
        let look = READ_ONLY.contains(&name);
        json!({"name": name, "title": title, "description": desc, "inputSchema": {"type": "object", "properties": props, "required": req, "additionalProperties": false},
            "annotations": {"title": title, "readOnlyHint": look, "destructiveHint": false, "openWorldHint": false}})
    };
    json!([
        tool("diagnostics", "Errores y avisos", "Los errores y avisos del analizador (clangd, rust-analyzer…) en un fichero, con lo que hay ahora en el disco; sin `path`, los que ya se conocen de todo el proyecto. Úsala después de editar, en vez de compilar.", json!({"path": path}), &[]),
        tool("references", "Dónde se usa", "Todos los sitios del proyecto donde se usa un símbolo (función, tipo, variable…), con su línea.", json!({"path": path, "line": line, "symbol": sym}), &["path", "symbol"]),
        tool("definition", "Dónde se define", "Dónde se define un símbolo.", json!({"path": path, "line": line, "symbol": sym}), &["path", "symbol"]),
        tool("symbols", "Buscar símbolos", "Las funciones, tipos… del proyecto cuyo nombre empieza así, con su fichero y su línea.", json!({"query": s("El principio del nombre")}), &["query"]),
        tool("rename", "Renombrar", "Cambia el nombre de un símbolo en todo el proyecto y guarda los ficheros. No toca lo que solo se llama igual.", json!({"path": path, "line": line, "symbol": sym, "new_name": s("El nombre nuevo")}), &["path", "symbol", "new_name"]),
        tool("run_tests", "Pasar las pruebas", "Pasa las pruebas del proyecto, las de un fichero o una sola, y dice cuáles fallan y qué ha salido.", json!({"path": path, "name": s("El nombre de una prueba")}), &[]),
        tool("run_app", "Ejecutar el programa", "Ejecuta el programa del proyecto en una terminal a la vista del usuario, espera unos segundos y devuelve lo que ha escrito y si ha acabado (y con qué código) o sigue en marcha. Para lo que tiene ventana, sigue con `screenshot`.", json!({"seconds": {"type": "integer", "description": "Cuánto esperar, de 1 a 60 (5 si no se dice)"}}), &[]),
        tool("screenshot", "Ver el programa", "Una imagen de la ventana del programa lanzado con `run_app`. Úsala para comprobar cómo queda lo que has cambiado en una interfaz.", json!({}), &[]),
        tool("stop_app", "Parar el programa", "Para el programa lanzado con `run_app`.", json!({}), &[]),
        tool("open_file", "Enseñar un fichero", "Abre un fichero en el editor del usuario, en esa línea. Solo si pide verlo.", json!({"path": path, "line": {"type": "integer", "description": "La línea, desde 1"}}), &["path"]),
    ])
}

/// Le pasa la petición a la ventana y espera lo que contesta.
fn ask_window(file: &Path, tool: &str, args: &Value) -> Result<String, String> {
    let gone = || "Cid ya no está abierto (o se ha apagado esta herramienta): sigue sin ella.".to_string();
    let v: Value = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or_else(gone)?;
    let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else { return Err(gone()) };
    let addr = SocketAddr::from(([127, 0, 0, 1], port as u16));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|_| gone())?;
    let _ = s.set_read_timeout(Some(TESTS + Duration::from_secs(60)));
    writeln!(s, "{}", json!({"token": token, "tool": tool, "args": args})).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    let r: Value = serde_json::from_str(&line).map_err(|_| gone())?;
    let text = |k: &str| r[k].as_str().map(str::to_string);
    text("ok").ok_or_else(|| text("err").unwrap_or_else(gone))
}

// ---- la mitad de la ventana ----

struct Call {
    tool: String,
    args: Value,
    reply: Sender<Result<String, String>>,
    /// La ventana la ha cogido (o el hilo se ha cansado de esperar).
    taken: Arc<AtomicBool>,
}

/// Lo que ha contestado el servidor de lenguaje.
pub(crate) enum Got {
    Places(Vec<Location>),
    Edits(Vec<(PathBuf, Vec<TextEdit>)>),
    Failed,
}

/// Un símbolo en su sitio, para volver a preguntar.
#[derive(Clone)]
struct At {
    path: PathBuf,
    symbol: String,
    line: usize,
    c16: usize,
    key: String,
}

enum Step {
    Diags { path: PathBuf, since: Instant },
    Places { what: &'static str, at: At, id: Option<i64>, again: Instant },
    Rename { at: At, new: String, id: i64 },
    /// Buscando las pruebas; luego se lanzan.
    Scan { path: Option<PathBuf>, name: Option<String> },
    Tests { which: Vec<(PathBuf, String)> },
    /// El programa del proyecto, en marcha, hasta entonces.
    App { until: Instant },
    Shot { rx: Receiver<Result<PathBuf, String>> },
}

struct Work {
    step: Step,
    reply: Sender<Result<String, String>>,
    end: Instant,
}

/// Lo que escucha la ventana para su agente.
#[derive(Default)]
pub struct EdMcp {
    file: Option<PathBuf>,
    port: u16,
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<Call>>,
    work: Vec<Work>,
    pub(crate) got: HashMap<i64, Got>,
    /// Desde cuándo se usa cada servidor: recién arrancado aún no lo sabe todo.
    since: HashMap<String, Instant>,
}

impl Drop for EdMcp {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            let _ = std::fs::remove_file(f);
            self.stop.store(true, Ordering::Relaxed);
            // Para que el hilo que escucha se entere y acabe.
            let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(200));
        }
    }
}

impl EdMcp {
    /// El fichero para `cid --mcp-editor` (empieza a escuchar la primera vez).
    pub fn file(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        if self.file.is_none() {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let token = crate::instance::token();
            let dir = crate::sys::state_base()?.join("cid");
            std::fs::create_dir_all(&dir).ok()?;
            let f = dir.join(format!("editor-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            crate::instance::write_private(&f, &json!({"port": port, "token": token}).to_string()).ok()?;
            let (tx, rx) = channel();
            let (ctx, stop) = (ctx.clone(), self.stop.clone());
            std::thread::spawn(move || {
                for s in listener.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(s) = s else { continue };
                    let (tx, token, ctx) = (tx.clone(), token.clone(), ctx.clone());
                    std::thread::spawn(move || attend(s, &token, tx, &ctx));
                }
            });
            (self.file, self.port, self.rx) = (Some(f), port, Some(rx));
        }
        self.file.clone()
    }
}

/// Una petición: se comprueba la clave y se espera a la ventana.
fn attend(s: TcpStream, token: &str, tx: Sender<Call>, ctx: &egui::Context) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(mut out) = s.try_clone() else { return };
    let mut line = String::new();
    if BufReader::new(s).take(1 << 20).read_line(&mut line).is_err() {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(&line) else { return };
    if v["token"].as_str() != Some(token) {
        return;
    }
    let (reply, rx) = channel();
    let taken = Arc::new(AtomicBool::new(false));
    let call = Call { tool: v["tool"].as_str().unwrap_or("").to_string(), args: v["args"].clone(), reply, taken: taken.clone() };
    let r = if tx.send(call).is_err() {
        Err("Cid se está cerrando".to_string())
    } else {
        ctx.request_repaint();
        match rx.recv_timeout(PICK) {
            Ok(r) => r,
            Err(_) if !taken.swap(true, Ordering::AcqRel) => {
                Err("La ventana de Cid no está a la vista (está minimizada o en otro escritorio) y así no puede contestar: hazlo sin esta herramienta.".to_string())
            }
            Err(_) => rx.recv_timeout(TESTS + Duration::from_secs(30)).unwrap_or_else(|_| Err("Cid no ha contestado a tiempo".to_string())),
        }
    };
    let v = match r {
        Ok(t) => json!({"ok": t}),
        Err(e) => json!({"err": e}),
    };
    let _ = writeln!(out, "{v}");
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    // Que no se confunda con el número de versión de un documento abierto.
    h.finish() | 1 << 63
}

/// Los bytes de un fichero de texto, sin BOM.
fn read_text(path: &Path) -> Result<String, String> {
    let t = String::from_utf8(std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|_| format!("{} no es texto UTF-8", path.display()))?;
    Ok(t.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(t))
}

/// Dónde está `symbol` en el texto: en esa línea (desde 0) o, si no, en la
/// más cercana de alrededor; sin línea, la primera vez que sale entero.
fn find_symbol(text: &str, symbol: &str, line: Option<usize>) -> Result<(usize, usize), String> {
    // De «Cosa::nueva» o «a.b», el último trozo es el que se pregunta.
    let name = symbol.rsplit(['.', ':', '>']).next().unwrap_or(symbol).trim();
    if name.is_empty() {
        return Err("falta el símbolo".into());
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let at = |l: &str| {
        // Si está el nombre completo, el trozo de dentro de él.
        let skip = l.find(symbol).map_or(0, |b| b + symbol.len() - name.len());
        [skip, 0].into_iter().find_map(|from| {
            l[from..].match_indices(name).map(|(b, _)| from + b).find(|b| !l[..*b].chars().next_back().is_some_and(word) && !l[b + name.len()..].chars().next().is_some_and(word)).map(|b| l[..b].encode_utf16().count())
        })
    };
    let lines: Vec<&str> = text.lines().collect();
    let found = match line {
        Some(n) => (0..=5usize).flat_map(|d| [n.checked_sub(d), Some(n + d)]).flatten().find_map(|i| Some((i, at(lines.get(i)?)?))),
        None => lines.iter().enumerate().find_map(|(i, l)| Some((i, at(l)?))),
    };
    found.ok_or_else(|| match line {
        Some(n) => format!("«{name}» no está en la línea {} ni cerca", n + 1),
        None => format!("«{name}» no está en el fichero"),
    })
}

/// Aplica los cambios al texto, comprobando que cada uno cae sobre el
/// símbolo: si el servidor tuviera un texto viejo, caería en otro sitio.
fn edit_text(text: &str, edits: &[TextEdit], symbol: &str) -> Result<String, String> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let at = |line: usize, c16: usize| -> Option<usize> {
        let a = *starts.get(line)?;
        let mut n = 0;
        for (b, c) in text[a..].char_indices() {
            if n >= c16 || c == '\n' {
                return Some(a + b);
            }
            n += c.len_utf16();
        }
        Some(text.len())
    };
    let mut list = Vec::new();
    for e in edits {
        let (Some(a), Some(b)) = (at(e.line, e.col16), at(e.end_line, e.end_col16)) else { return Err("el servidor de lenguaje tiene un texto viejo".into()) };
        if a > b || (a < b && !text[a..b].contains(symbol)) {
            return Err("el servidor de lenguaje tiene un texto viejo".into());
        }
        list.push((a, b, e.text.as_str()));
    }
    list.sort_by_key(|e| (e.0, e.1));
    list.dedup();
    if list.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err("el servidor de lenguaje ha dado cambios que se pisan".into());
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (a, b, t) in list {
        out.push_str(&text[last..a]);
        out.push_str(t);
        last = b;
    }
    out.push_str(&text[last..]);
    Ok(out)
}

impl App {
    fn mcp_path(&self, args: &Value) -> Result<PathBuf, String> {
        let p = args["path"].as_str().filter(|p| !p.is_empty()).ok_or("falta «path»")?;
        let real = std::fs::canonicalize(self.root.join(p)).map_err(|e| format!("{p}: {e}"))?;
        let root = std::fs::canonicalize(&self.root).map_err(|e| e.to_string())?;
        // Con la raíz tal como la conoce Cid: así coincide con sus documentos.
        real.strip_prefix(&root).map(|r| self.root.join(r)).map_err(|_| format!("{p} está fuera del proyecto"))
    }

    fn mcp_rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().replace('\\', "/")
    }

    /// El texto de ahora de un fichero, y su versión: el del editor si tiene
    /// algo sin guardar; si no, el del disco (el agente puede haberlo
    /// cambiado hace nada y el editor aún no haberlo leído).
    fn mcp_text(&self, path: &Path) -> Result<(String, u64), String> {
        let doc = self.docs.iter().find(|d| d.path.as_deref() == Some(path) && !d.is_media());
        if let Some(d) = doc.filter(|d| d.buf.dirty()) {
            return Ok((d.buf.text(), d.buf.version()));
        }
        let t = read_text(path)?;
        let t = if t.contains('\r') { t.replace("\r\n", "\n") } else { t };
        Ok(match doc.filter(|d| d.buf.text() == t) {
            Some(d) => (t, d.buf.version()),
            None => {
                let h = hash(&t);
                (t, h)
            }
        })
    }

    /// El servidor de lenguaje de un fichero, al día con él y con los demás
    /// que tiene abiertos. Devuelve cuál es, el texto y si ya lo tenía así.
    fn mcp_lsp(&mut self, path: &Path) -> Result<(String, String, bool), String> {
        let (text, version) = self.mcp_text(path)?;
        if text.len() > 4_000_000 {
            return Err("el fichero es demasiado grande para el analizador".into());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let syntax = self.syn.set.syntaxes()[self.syn.detect(&name, text.lines().next().unwrap_or(""))].name.clone();
        let ctx = self.ctx.clone();
        let (key, lang) = self.lsp_key(&syntax, &ctx).ok_or_else(|| format!("no hay servidor de lenguaje para {syntax} (o el usuario no ha dado confianza a la carpeta)"))?;
        self.edmcp.since.entry(key.clone()).or_insert_with(Instant::now);
        let open = self.lsps.get(&key).map(|l| l.open_files()).unwrap_or_default();
        for (p, v) in open.iter().filter(|(p, _)| p != path) {
            match self.mcp_text(p) {
                Ok((t, now)) if now != *v => {
                    if let Some(l) = self.lsps.get_mut(&key) {
                        l.sync(p, "", now, || t);
                    }
                }
                Ok(_) => {}
                // Ya no existe.
                Err(_) => {
                    if let Some(l) = self.lsps.get_mut(&key) {
                        l.close(p);
                    }
                }
            }
        }
        let same = open.iter().any(|(p, v)| p == path && *v == version);
        let l = self.lsps.get_mut(&key).ok_or("el servidor de lenguaje no está")?;
        l.sync(path, lang, version, || text.clone());
        Ok((key, text, same))
    }

    fn mcp_symbol(&mut self, args: &Value) -> Result<At, String> {
        let path = self.mcp_path(args)?;
        let symbol = args["symbol"].as_str().unwrap_or("").to_string();
        let line = args["line"].as_u64().map(|l| (l as usize).saturating_sub(1));
        let (key, text, _) = self.mcp_lsp(&path)?;
        let (line, c16) = find_symbol(&text, &symbol, line)?;
        let name = symbol.rsplit(['.', ':', '>']).next().unwrap_or(&symbol).trim().to_string();
        Ok(At { path, symbol: name, line, c16, key })
    }

    fn mcp_ask(&mut self, what: &str, at: &At) -> Option<i64> {
        let id = self.lsps.get_mut(&at.key)?.locations(what, &at.path, at.line, at.c16);
        self.code.wait.insert(id, Wait::Mcp);
        Some(id)
    }

    /// Los sitios, cada uno con el texto de su línea.
    fn mcp_places(&self, list: Vec<(PathBuf, usize)>) -> String {
        const MAX: usize = 200;
        let n = list.len();
        let mut cache = HashMap::new();
        let mut out: Vec<String> = list
            .iter()
            .take(MAX)
            .map(|(p, l)| format!("{}:{}: {}", self.mcp_rel(p), l + 1, self.line_of_file(p, *l, &mut cache).trim().chars().take(200).collect::<String>()))
            .collect();
        if n > MAX {
            out.push(format!("… y {} más", n - MAX));
        }
        out.join("\n")
    }

    /// Sin servidor de lenguaje: el índice de Cid o el texto, diciéndolo.
    fn mcp_by_text(&self, what: &str, symbol: &str, why: &str) -> Result<String, String> {
        let list: Vec<(PathBuf, usize)> = if what == "references" {
            crate::code::rg_word(&self.root, symbol).into_iter().map(|(p, l, _)| (p, l)).collect()
        } else {
            let Some(ix) = &self.code.index else { return Err(why.to_string()) };
            ix.find(symbol).iter().map(|s| (ix.path(s).to_path_buf(), s.line as usize)).collect()
        };
        if list.is_empty() {
            return Err(format!("No se ha encontrado «{symbol}» ({why})"));
        }
        Ok(format!("(Buscado por el nombre, no por el significado: {why})\n{}", self.mcp_places(list)))
    }

    fn mcp_diags(&self, only: Option<&Path>) -> String {
        let mut files: Vec<_> = self.code.diags.iter().filter(|(p, _)| only.map_or(p.starts_with(&self.root), |o| *p == o)).collect();
        files.sort_by_key(|f| f.0);
        let mut out = Vec::new();
        for (p, list) in files {
            let mut list: Vec<_> = list.iter().filter(|d| d.severity <= 2).collect();
            list.sort_by_key(|d| (d.severity, d.line));
            out.extend(list.iter().map(|d| format!("{}:{}: {}: {}", self.mcp_rel(p), d.line + 1, if d.severity == 1 { "error" } else { "aviso" }, d.message.trim())));
        }
        let n = out.len();
        out.truncate(100);
        if n > 100 {
            out.push(format!("… y {} más", n - 100));
        }
        if out.is_empty() { "Sin errores ni avisos.".into() } else { out.join("\n") }
    }

    /// Lo que se puede contestar ya, o lo que hay que ir haciendo.
    fn mcp_start(&mut self, tool: &str, a: &Value, ctx: &egui::Context) -> Result<Result<String, Step>, String> {
        let now = Instant::now();
        match tool {
            "diagnostics" => {
                if a["path"].as_str().is_none_or(str::is_empty) {
                    return Ok(Ok(self.mcp_diags(None)));
                }
                let path = self.mcp_path(a)?;
                let (_, _, same) = self.mcp_lsp(&path)?;
                if same && self.code.diag_at.contains_key(&path) {
                    return Ok(Ok(self.mcp_diags(Some(&path))));
                }
                Ok(Err(Step::Diags { path, since: now }))
            }
            "references" | "definition" => {
                let what = if tool == "references" { "references" } else { "definition" };
                match self.mcp_symbol(a) {
                    Ok(at) => {
                        let id = self.mcp_ask(what, &at);
                        Ok(Err(Step::Places { what, at, id, again: now }))
                    }
                    Err(e) => {
                        self.mcp_path(a)?;
                        let s = a["symbol"].as_str().unwrap_or("");
                        let name = s.rsplit(['.', ':', '>']).next().unwrap_or(s).trim();
                        if name.is_empty() { Err(e) } else { self.mcp_by_text(what, name, &e).map(Ok) }
                    }
                }
            }
            "symbols" => {
                let q = a["query"].as_str().unwrap_or("").trim();
                let Some(ix) = self.code.index.as_ref().filter(|_| !q.is_empty()) else { return Err("el índice del proyecto aún no está (o falta «query»)".into()) };
                let names: Vec<String> = ix.starting(q, 60).iter().map(|s| s.name.clone()).collect();
                let list: Vec<(PathBuf, usize)> = names.iter().flat_map(|n| ix.find(n)).map(|s| (ix.path(s).to_path_buf(), s.line as usize)).collect();
                Ok(Ok(if list.is_empty() { format!("Nada empieza por «{q}»") } else { self.mcp_places(list) }))
            }
            "rename" => {
                let new = a["new_name"].as_str().unwrap_or("").trim().to_string();
                if new.is_empty() || new.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err("«new_name» no es un nombre".into());
                }
                let at = self.mcp_symbol(a)?;
                let id = self.lsps.get_mut(&at.key).ok_or("el servidor de lenguaje no está")?.rename(&at.path, at.line, at.c16, &new);
                self.code.wait.insert(id, Wait::Mcp);
                Ok(Err(Step::Rename { at, new, id }))
            }
            "run_tests" => {
                if !self.trusted() {
                    return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
                }
                if self.output.running {
                    return Err(format!("Ya hay una tarea en marcha ({}): espera a que acabe", self.output.title));
                }
                let path = if a["path"].as_str().is_some_and(|p| !p.is_empty()) { Some(self.mcp_path(a)?) } else { None };
                self.rescan_tests(ctx);
                Ok(Err(Step::Scan { path, name: a["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string) }))
            }
            "run_app" => {
                if !self.trusted() {
                    return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
                }
                // Que no le quite el teclado a quien está escribiendo.
                let (focus, id) = (self.focus, ctx.memory(|m| m.focused()));
                self.runner_start(ctx)?;
                self.focus = focus;
                if let Some(id) = id {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
                let secs = a["seconds"].as_u64().unwrap_or(5).clamp(1, 60);
                Ok(Err(Step::App { until: now + Duration::from_secs(secs) }))
            }
            "stop_app" => {
                self.runner_stop();
                Ok(Ok("Parado.".into()))
            }
            "screenshot" => {
                let pid = self.runner.pid.filter(|_| self.runner.code.is_none()).ok_or("No hay ningún programa en marcha: lánzalo con run_app")?;
                static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let to = crate::sys::state_base().ok_or("no hay dónde guardarla")?.join("cid").join(format!("captura-{}-{}.png", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
                Ok(Err(Step::Shot { rx: crate::shot::for_agent(pid, to, ctx) }))
            }
            "open_file" => {
                let path = self.mcp_path(a)?;
                let line = (a["line"].as_u64().unwrap_or(1) as usize).saturating_sub(1);
                self.actions.push(crate::app::Action::OpenAt(path, line, 0));
                Ok(Ok("Abierto en el editor.".into()))
            }
            _ => Err(format!("no existe la herramienta {tool}")),
        }
    }

    /// Un paso más: lo que hay que contestar, o nada todavía.
    fn mcp_step(&mut self, step: &mut Step, late: bool, ctx: &egui::Context) -> Option<Result<String, String>> {
        let now = Instant::now();
        match step {
            Step::Diags { path, since } => {
                // Los errores llegan en tandas: un momento después de la última.
                let ready = self.code.diag_at.get(path).is_some_and(|t| *t > *since && t.elapsed() > Duration::from_millis(500));
                if ready {
                    return Some(Ok(self.mcp_diags(Some(path))));
                }
                late.then(|| Err("El analizador no ha contestado a tiempo (puede estar arrancando): vuelve a pedirlo en un rato o compila".into()))
            }
            Step::Places { what, at, id, again } => {
                if let Some(got) = id.and_then(|i| self.edmcp.got.remove(&i)) {
                    let list: Vec<(PathBuf, usize)> = match got {
                        Got::Places(l) => l.into_iter().map(|l| (l.path, l.line)).collect(),
                        _ => vec![],
                    };
                    // Un servidor recién arrancado contesta que nada.
                    let fresh = self.edmcp.since.get(&at.key).is_some_and(|t| t.elapsed() < Duration::from_secs(90));
                    if list.is_empty() && fresh && !late {
                        *id = None;
                        *again = now + Duration::from_millis(1500);
                        return None;
                    }
                    let mut list = list;
                    list.sort();
                    list.dedup();
                    return Some(if list.is_empty() { self.mcp_by_text(what, &at.symbol, "el analizador no lo encuentra") } else { Ok(self.mcp_places(list)) });
                }
                if late {
                    return Some(self.mcp_by_text(what, &at.symbol, "el analizador no ha contestado a tiempo"));
                }
                if id.is_none() && now >= *again {
                    let (what, at) = (*what, at.clone());
                    *id = self.mcp_ask(what, &at);
                    if id.is_none() {
                        return Some(self.mcp_by_text(what, &at.symbol, "el analizador se ha cerrado"));
                    }
                }
                None
            }
            Step::Rename { at, new, id } => match self.edmcp.got.remove(id) {
                Some(Got::Edits(files)) => Some(self.mcp_rename(files, &at.symbol, new)),
                Some(_) => Some(Err(format!("El analizador no puede renombrar «{}» ahí", at.symbol))),
                None => late.then(|| Err("El analizador no ha contestado a tiempo".into())),
            },
            Step::Scan { path, name } => {
                self.poll_test_scan();
                if self.tests.scan_rx.is_some() && !late {
                    return None;
                }
                let has = |t: &str| name.as_ref().is_none_or(|n| t == n || t.ends_with(&format!("::{n}")));
                let which: Vec<(PathBuf, String)> = self
                    .tests
                    .project
                    .iter()
                    .filter(|f| path.as_ref().is_none_or(|p| f.path == *p))
                    .flat_map(|f| f.items.iter().filter(|t| has(&t.name)).map(|t| (f.path.clone(), t.name.clone())))
                    .collect();
                if which.is_empty() {
                    return Some(Err("No se han encontrado esas pruebas".into()));
                }
                match (&path, &name) {
                    (_, Some(_)) => {
                        let (p, n) = which[0].clone();
                        self.run_test_in(p, Some(n), ctx);
                    }
                    (Some(p), None) => self.run_test_in(p.clone(), None, ctx),
                    (None, None) => self.run_all_tests(ctx),
                }
                let which = if name.is_some() { which[..1].to_vec() } else { which };
                if self.tests.running.is_none() {
                    return Some(Err("No se han podido lanzar las pruebas".into()));
                }
                *step = Step::Tests { which };
                None
            }
            Step::App { until } => {
                if self.runner.code.is_none() && self.runner.since.is_some() && now < *until {
                    return None;
                }
                let end = match self.runner.code {
                    Some(c) => format!("Ha acabado con el código {c}."),
                    None if self.runner.since.is_none() => "El usuario ha cerrado su terminal.".to_string(),
                    None => "Sigue en marcha (párala con stop_app cuando termines).".to_string(),
                };
                Some(Ok(format!("{end} Lo que ha escrito:\n{}", crate::aiact::tail(&self.runner.out, 200))))
            }
            Step::Shot { rx } => match rx.try_recv() {
                Ok(r) => Some(r.map(|p| p.to_string_lossy().into_owned())),
                Err(_) => late.then(|| Err("La captura no ha llegado a tiempo".into())),
            },
            Step::Tests { which } => {
                if self.output.running || self.tests.running.is_some() {
                    return late.then(|| Err("Las pruebas siguen en marcha después de mucho rato; el usuario las tiene en el panel Salida".into()));
                }
                let result = |ok: bool| which.iter().filter(|w| self.tests.results.get(*w) == Some(&Some(ok))).map(|w| w.1.clone()).collect::<Vec<_>>();
                let (good, bad) = (result(true), result(false));
                let end = match self.output.code {
                    Some(Some(0)) => "Han pasado todas".to_string(),
                    Some(Some(c)) => format!("La orden ha acabado con error ({c})"),
                    _ => "El usuario las ha parado".to_string(),
                };
                let mut out = format!("{end}. De {} pruebas: {} bien, {} mal.", which.len(), good.len(), bad.len());
                if !bad.is_empty() {
                    out.push_str(&format!("\nFallan: {}", bad.join(", ")));
                }
                if self.output.code != Some(Some(0)) {
                    out.push_str(&format!("\n\nLo último que ha salido:\n{}", crate::aiact::tail(&self.output.lines, 150)));
                }
                Some(Ok(out))
            }
        }
    }

    /// Aplica el cambio de nombre a los ficheros del disco (los abiertos se
    /// vuelven a leer solos). O todo o nada, y se puede deshacer desde el
    /// panel como cualquier cambio del agente.
    fn mcp_rename(&mut self, files: Vec<(PathBuf, Vec<TextEdit>)>, old: &str, new: &str) -> Result<String, String> {
        let root = std::fs::canonicalize(&self.root).map_err(|e| e.to_string())?;
        let mut all: Vec<(PathBuf, String, String)> = Vec::new();
        let mut n = 0;
        for (path, edits) in files.into_iter().filter(|f| !f.1.is_empty()) {
            let real = std::fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if !real.starts_with(&root) {
                return Err(format!("«{old}» también está fuera del proyecto ({}): no se ha tocado nada", path.display()));
            }
            if self.docs.iter().any(|d| d.path.as_ref() == Some(&path) && d.buf.dirty()) {
                return Err(format!("El usuario tiene {} sin guardar: no se ha tocado nada", self.mcp_rel(&path)));
            }
            let raw = String::from_utf8(std::fs::read(&path).map_err(|e| e.to_string())?).map_err(|_| format!("{} no es texto UTF-8: no se ha tocado nada", self.mcp_rel(&path)))?;
            let (bom, text) = raw.strip_prefix('\u{feff}').map_or(("", raw.as_str()), |t| ("\u{feff}", t));
            let out = edit_text(text, &edits, old).map_err(|e| format!("{e}: no se ha tocado nada. Vuelve a intentarlo"))?;
            n += edits.len();
            all.push((path, format!("{bom}{out}"), raw));
        }
        if all.is_empty() {
            return Err(format!("El analizador no encuentra nada que cambiar de «{old}»"));
        }
        let turn = self.agent.msgs.iter().rposition(|m| m.role == crate::agent::Role::User).unwrap_or(0);
        for k in 0..all.len() {
            let (path, text, _) = &all[k];
            if let Err(e) = crate::fsutil::write_atomic(path, text.as_bytes()) {
                for (p, _, before) in &all[..k] {
                    let _ = crate::fsutil::write_atomic(p, before.as_bytes());
                }
                return Err(format!("{}: {e} (los demás se han dejado como estaban)", self.mcp_rel(path)));
            }
        }
        let names: Vec<String> = all.iter().map(|f| self.mcp_rel(&f.0)).collect();
        for (path, _, before) in all {
            self.index_changed(&path);
            self.agent.changes.push(crate::agent::Change { turn, path, before: Some(before) });
        }
        self.agent.touched = true;
        Ok(format!("«{old}» → «{new}»: {n} cambios en {} ficheros (guardados):\n{}", names.len(), names.join("\n")))
    }

    /// Cada fotograma: coge lo que pide el agente y lo va haciendo.
    pub fn editor_mcp_tick(&mut self, ctx: &egui::Context) {
        let calls: Vec<Call> = self.edmcp.rx.as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for c in calls {
            // El otro lado ya se ha cansado de esperar.
            if c.taken.swap(true, Ordering::AcqRel) {
                continue;
            }
            match self.mcp_start(&c.tool, &c.args, ctx) {
                Ok(Ok(t)) => drop(c.reply.send(Ok(t))),
                Ok(Err(step)) => {
                    let wait = if matches!(step, Step::Scan { .. } | Step::App { .. }) { TESTS } else { LSP };
                    self.edmcp.work.push(Work { step, reply: c.reply, end: Instant::now() + wait });
                }
                Err(e) => drop(c.reply.send(Err(e))),
            }
        }
        if self.edmcp.work.is_empty() {
            self.edmcp.got.clear();
            return;
        }
        for mut w in std::mem::take(&mut self.edmcp.work) {
            let late = Instant::now() >= w.end;
            match self.mcp_step(&mut w.step, late, ctx) {
                Some(r) => drop(w.reply.send(r)),
                None => self.edmcp.work.push(w),
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encuentra_el_simbolo() {
        let t = "int suma(int a);\nint sumando = 1;\nx = sumando + suma(ñ, suma);\nCosa::nueva(a.b);\n";
        assert_eq!(find_symbol(t, "suma", None), Ok((0, 4)));
        assert_eq!(find_symbol(t, "suma", Some(2)), Ok((2, 14)));
        // Una línea de más o de menos no importa.
        assert_eq!(find_symbol(t, "sumando", Some(3)), Ok((2, 4)));
        assert_eq!(find_symbol(t, "Cosa::nueva", Some(3)), Ok((3, 6)));
        assert_eq!(find_symbol(t, "a.b", Some(3)), Ok((3, 14)));
        assert!(find_symbol(t, "resta", Some(0)).is_err());
        assert!(find_symbol(t, "", None).is_err());
    }

    fn ed(line: usize, a: usize, b: usize, t: &str) -> TextEdit {
        TextEdit { line, col16: a, end_line: line, end_col16: b, text: t.into() }
    }

    #[test]
    fn aplica_o_no_toca() {
        let t = "f(ñ);\r\ng = f;\r\n";
        assert_eq!(edit_text(t, &[ed(1, 4, 5, "h"), ed(0, 0, 1, "h")], "f").unwrap(), "h(ñ);\r\ng = h;\r\n");
        // Cae en otro sitio: el servidor tenía un texto viejo.
        assert!(edit_text(t, &[ed(0, 1, 2, "h")], "f").is_err());
        assert!(edit_text(t, &[ed(9, 0, 1, "h")], "f").is_err());
    }

    #[test]
    fn el_protocolo() {
        let call = |_: &str, a: &Value| if a["x"] == 1 { Ok("bien".to_string()) } else { Err("mal".to_string()) };
        assert!(serve(&json!({"method": "notifications/initialized"}), call).is_none());
        let l = serve(&json!({"id": 1, "method": "tools/list"}), call).unwrap();
        let names: Vec<&str> = l["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(READ_ONLY.iter().all(|r| names.contains(r)));
        let ask = |x: i32| serve(&json!({"id": 2, "method": "tools/call", "params": {"name": "symbols", "arguments": {"x": x}}}), call).unwrap();
        assert_eq!((ask(1)["result"]["isError"].clone(), ask(2)["result"]["content"][0]["text"].clone()), (json!(false), json!("mal")));
    }

    /// De verdad: con su puerto, su clave y una ventana que contesta. Si está
    /// clangd, también sus usos, sus errores y renombrar.
    #[test]
    fn el_agente_pregunta_a_la_ventana() {
        let dir = std::env::temp_dir().join(format!("cid-edmcp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("a.c"), "int suma(int a, int b) { return a + b; }\nint main(void) { return suma(1, 2) + nada; }\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        let Some(file) = app.edmcp.file(&ctx) else { return };
        let ask = |app: &mut App, tool: &str, args: Value| {
            let (f, t) = (file.clone(), tool.to_string());
            let h = std::thread::spawn(move || ask_window(&f, &t, &args));
            let start = Instant::now();
            while !h.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(50));
                app.poll_lsp();
                app.editor_mcp_tick(&ctx);
                std::thread::sleep(Duration::from_millis(10));
            }
            h.join().unwrap()
        };
        assert!(ask(&mut app, "diagnostics", json!({"path": "../fuera.c"})).is_err());
        assert!(ask(&mut app, "definition", json!({"path": "/etc/passwd", "symbol": "root"})).is_err());
        assert!(ask(&mut app, "otra", json!({})).unwrap_err().contains("no existe"));
        // Con otra clave no se contesta.
        let bad = dir.join("mala.json");
        let port = serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap()["port"].clone();
        std::fs::write(&bad, json!({"port": port, "token": "x"}).to_string()).unwrap();
        assert!(ask_window(&bad, "symbols", &json!({"query": "s"})).is_err());
        if crate::lsp::in_path("clangd") {
            app.settings.ask_trust = false;
            let d = ask(&mut app, "diagnostics", json!({"path": "a.c"})).unwrap();
            assert!(d.contains("a.c:2: error") && d.contains("nada"), "{d}");
            let r = ask(&mut app, "references", json!({"path": "a.c", "line": 2, "symbol": "suma"})).unwrap();
            assert!(r.contains("a.c:1:") && r.contains("a.c:2:"), "{r}");
            // El agente lo cambia en el disco: se pregunta por lo de ahora.
            std::fs::write(dir.join("a.c"), "// otra línea\nint suma(int a, int b) { return a + b; }\nint main(void) { return suma(1, 2); }\n").unwrap();
            let r = ask(&mut app, "rename", json!({"path": "a.c", "line": 2, "symbol": "suma", "new_name": "total"})).unwrap();
            assert!(r.contains("2 cambios"), "{r}");
            assert_eq!(std::fs::read_to_string(dir.join("a.c")).unwrap(), "// otra línea\nint total(int a, int b) { return a + b; }\nint main(void) { return total(1, 2); }\n");
            assert_eq!(app.agent.changes.len(), 1);
            assert_eq!(ask(&mut app, "diagnostics", json!({"path": "a.c"})).unwrap(), "Sin errores ni avisos.");
        }
        drop(app);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Las pruebas del proyecto, sin tener su panel a la vista.
    #[test]
    fn el_agente_lanza_las_pruebas() {
        if !crate::lsp::in_path("cargo") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("cid-edmcp-t-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n").unwrap();
        std::fs::write(dir.join("src/lib.rs"), "#[test]\nfn buena() {}\n\n#[test]\nfn mala() {\n    assert_eq!(1, 2);\n}\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.ask_trust = false;
        let Some(file) = app.edmcp.file(&ctx) else { return };
        let ask = |app: &mut App, args: Value| {
            let f = file.clone();
            let h = std::thread::spawn(move || ask_window(&f, "run_tests", &args));
            let start = Instant::now();
            while !h.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(100));
                app.output_tick();
                app.editor_mcp_tick(&ctx);
                std::thread::sleep(Duration::from_millis(10));
            }
            h.join().unwrap()
        };
        let r = ask(&mut app, json!({})).unwrap();
        assert!(r.contains("1 bien, 1 mal") && r.contains("Fallan: mala"), "{r}");
        let r = ask(&mut app, json!({"path": "src/lib.rs", "name": "buena"})).unwrap();
        assert!(r.contains("Han pasado todas") && r.contains("1 bien, 0 mal"), "{r}");
        assert!(ask(&mut app, json!({"name": "otra"})).is_err());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
