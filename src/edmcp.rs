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
/// Y a que el agente use el programa: escribir mucho lleva un rato.
const DRIVE: Duration = Duration::from_secs(150);

/// Las que solo miran: se le permiten a Claude sin preguntar.
pub const READ_ONLY: &[&str] = &["diagnostics", "references", "definition", "symbols", "open_file"];
/// Las que usan el programa como lo haría una persona (se apagan en Ajustes).
const HANDS: &[&str] = &["click", "type_text", "send_input"];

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
            Ok(m) => serve(&m, || off(Path::new(file)), |tool, args| ask_window(Path::new(file), tool, args)),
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

/// Lo que se contesta: un texto y, si acaso, una imagen (la ruta: la lee y la
/// borra la mitad del agente).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Answer {
    pub text: String,
    pub png: Option<PathBuf>,
}

impl From<String> for Answer {
    fn from(text: String) -> Self {
        Self { text, png: None }
    }
}

/// Las herramientas que aquí no están (apagadas en Ajustes, o que no se puede).
fn off(file: &Path) -> Vec<String> {
    let v: Value = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    v["off"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect()
}

fn serve(msg: &Value, off: impl Fn() -> Vec<String>, call: impl Fn(&str, &Value) -> Result<Answer, String>) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cid-editor", "title": "Cid · editor", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Lo que sabe el editor Cid del proyecto abierto. Prefiérelas a grep y a compilar: `references` y `definition` entienden el código (no el texto), `rename` cambia un símbolo en todo el proyecto de una vez, `diagnostics` da los errores del analizador tras editar un fichero, `run_tests` pasa las pruebas y las deja en el panel del usuario, y `coverage` dice qué código nuevo no recorre ninguna. Para probar lo que haces: `run_app` ejecuta el programa; `screenshot` te enseña su ventana y `click` y `type_text` la usan; `send_input` le escribe si es de terminal; `debug` lo para donde falla y enseña los valores. `project_ready` dice si el proyecto está bien configurado y `check_goals` marca los objetivos cumplidos del plan. Las líneas se cuentan desde 1."
        }),
        "ping" => json!({}),
        "tools/list" => {
            let (mut all, off) = (tools(), off());
            if let Some(a) = all.as_array_mut() {
                a.retain(|t| !off.iter().any(|o| t["name"] == o.as_str()));
            }
            json!({ "tools": all })
        }
        "tools/call" => {
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            let (a, bad) = match call(msg.pointer("/params/name").and_then(Value::as_str).unwrap_or(""), &args) {
                Ok(a) => (a, false),
                Err(e) => (e.into(), true),
            };
            let mut content = vec![];
            if let Some(png) = a.png.and_then(|p| crate::shot::read(&p)) {
                content.push(json!({"type": "image", "mimeType": "image/png", "data": crate::agent::b64(&png)}));
            }
            if !a.text.is_empty() || content.is_empty() {
                content.insert(0, json!({"type": "text", "text": a.text}));
            }
            json!({"content": content, "isError": bad})
        }
        m => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no existe el método {m}")}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// El nombre de una de estas, sin lo que le pone delante cada agente.
pub fn own(tool: &str) -> Option<&str> {
    Some(tool.strip_prefix("mcp__").unwrap_or(tool).strip_prefix("cid-editor")?.trim_start_matches(['_', '-', '/']))
}

/// Lo que hace, dicho para el usuario: qué (ya traducido) y con qué.
pub fn plain(tool: &str, a: &Value) -> Option<(String, String)> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let list = |k: &str| {
        let v = a[k].as_array().map(Vec::as_slice).unwrap_or_default();
        v.iter().map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).collect::<Vec<_>>().join(", ")
    };
    let all = |v: &[String]| v.iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
    let at = |x: &str, y: &str| if a[x].is_null() { String::new() } else { format!("{}, {}", a[x], a[y]) };
    let name = own(tool)?;
    let verb = match name {
        "diagnostics" => "Ver los errores",
        "references" => "Buscar dónde se usa",
        "definition" => "Buscar dónde se define",
        "symbols" => "Buscar símbolos",
        "rename" => "Renombrar",
        "run_tests" => "Pasar las pruebas",
        "coverage" => "Ver qué no se prueba",
        "check_goals" => "Comprobar los objetivos del plan",
        "project_ready" => "Comprobar si el proyecto está listo",
        "run_app" if a["hidden"] == true => "Ejecutar el programa en una pantalla aparte",
        "run_app" => "Ejecutar el programa",
        "screenshot" => "Mirar el programa",
        "click" => "Pulsar en el programa",
        "type_text" | "send_input" => "Escribir en el programa",
        "debug" => match a["action"].as_str().unwrap_or("") {
            "continue" => "Depurar: seguir",
            "next" => "Depurar: línea siguiente",
            "step_in" => "Depurar: entrar en la función",
            "step_out" => "Depurar: salir de la función",
            "pause" => "Depurar: pausar",
            "eval" => "Depurar: mirar un valor",
            "stop" => "Depurar: acabar",
            _ => "Depurar",
        },
        "stop_app" => "Parar el programa",
        "open_file" => "Abrir en el editor",
        _ => return None,
    };
    let what = match name {
        "rename" => format!("{} → {}", s("symbol"), s("new_name")),
        "check_goals" => list("goals"),
        "click" => [at("x", "y"), at("to_x", "to_y")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" → "),
        "type_text" | "send_input" => all(&[s("text"), list("keys")]),
        "debug" => all(&[list("breakpoints"), list("expr"), s("program"), list("args")]),
        _ => ["symbol", "query", "name", "path"].iter().map(|k| s(k)).find(|t| !t.is_empty()).unwrap_or_default(),
    };
    Some((crate::i18n::tr(verb).into_owned(), what))
}

fn tools() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let path = s("El fichero, relativo a la carpeta del proyecto (o absoluto, dentro de ella)");
    let line = json!({"type": "integer", "description": "La línea donde está el símbolo, desde 1 (si no, la primera vez que sale en el fichero)"});
    let sym = s("El nombre, tal como está escrito en esa línea");
    let at = |d: &str| json!({"type": "integer", "description": d});
    let wait = json!({"type": "integer", "description": "Milisegundos hasta mirar cómo queda (400 si no se dice)"});
    let look = json!({"type": "boolean", "description": "false: sin imagen de cómo queda"});
    let keys = json!({"type": "array", "items": {"type": "string"}, "description": "Teclas, una detrás de otra: enter, tab, escape, up, f5, a, ctrl+s; a la vez, right+space"});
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
        tool("run_tests", "Pasar las pruebas", "Pasa las pruebas del proyecto, las de un fichero o una sola, y dice cuáles fallan y qué ha salido. Sin `path` ni `name`, con la orden de `.cid/proyecto.toml` si la hay.", json!({"path": path, "name": s("El nombre de una prueba")}), &[]),
        tool("coverage", "Lo que no prueba nadie", "Pasa las pruebas midiendo qué líneas recorren y dice cuáles de las que has escrito en este turno no las recorre ninguna. Úsala después de `run_tests`, para saber qué prueba falta. Vale para C y C++ (con CMake), Ada, Rust, Python, JavaScript y Go; la primera vez compila aparte y tarda más.", json!({"path": s("Un fichero entero, en vez de lo nuevo")}), &[]),
        tool("check_goals", "Objetivos del plan", "Pasa las pruebas de los objetivos de `.cid/plan.md` y marca los que las pasan; dice cuáles no y qué ha salido. Úsala al terminar cada uno: las casillas no se marcan a mano.", json!({"goals": {"type": "array", "items": {"type": "integer"}, "description": "Sus números, desde 1 (si no se dice, los que quedan)"}}), &[]),
        tool("project_ready", "¿Está listo para Cid?", "Comprueba de verdad si Cid compila, prueba, ejecuta y depura este proyecto, y dice qué falta y qué ha salido. Úsala al terminar de configurarlo.", json!({}), &[]),
        tool("run_app", "Ejecutar el programa", "Ejecuta el programa del proyecto en una terminal del panel del usuario, espera unos segundos y devuelve lo que ha escrito, si ha acabado (y con qué código) o sigue en marcha y, si tiene ventana, una imagen de ella. Si vas a usarla con `click` o `type_text`, pon `hidden`: sale en una pantalla aparte y no le quitas el ratón ni el teclado al usuario. Si te piden cambiar algo que se ve o lo que escribe, ejecútalo también antes de tocar nada: al acabar, el usuario ve el antes y el después.", json!({"seconds": {"type": "integer", "description": "Cuánto esperar, de 1 a 60 (5 si no se dice)"}, "hidden": {"type": "boolean", "description": "En una pantalla aparte que el usuario no ve (de 1280×800)"}}), &[]),
        tool("screenshot", "Ver el programa", "Una imagen de la ventana del programa lanzado con `run_app`. Úsala para comprobar cómo queda lo que has cambiado en una interfaz.", json!({}), &[]),
        tool("click", "Usar el programa: ratón", "Pulsa en la ventana del programa lanzado con `run_app`, arrastra (con `to_x` y `to_y`), mueve la rueda o solo pone el ratón encima, y devuelve cómo queda. El sitio, en los puntos de la última imagen que has visto de ella.", json!({"x": at("De izquierda a derecha"), "y": at("De arriba abajo"), "button": {"type": "string", "enum": ["left", "right", "middle", "wheel_up", "wheel_down", "none"], "description": "left si no se dice; none: solo poner el ratón encima"}, "times": {"type": "integer", "description": "2 para doble clic; con la rueda, cuántos dientes"}, "to_x": at("Arrastrar hasta aquí"), "to_y": at("Arrastrar hasta aquí"), "wait_ms": wait, "look": look}), &["x", "y"]),
        tool("type_text", "Usar el programa: teclado", "Escribe en la ventana del programa lanzado con `run_app` (`text`) y luego pulsa esas teclas (`keys`), y devuelve cómo queda. Sirve para los juegos: `hold_ms` es lo que se aguanta cada una.", json!({"text": s("Lo que se escribe, letra a letra (hasta 2000)"), "keys": keys, "hold_ms": {"type": "integer", "description": "Cuánto se aguanta pulsada cada tecla, hasta 10000"}, "wait_ms": wait, "look": look}), &[]),
        tool("send_input", "Usar el programa: terminal", "Le escribe al programa de terminal lanzado con `run_app` y devuelve lo que contesta: lo que va escribiendo o, si usa la pantalla entera (un menú, un juego), cómo queda, con lo resaltado entre ⟦ ⟧. Pon «enter» en `keys` para mandar la línea.", json!({"text": s("Lo que se escribe (hasta 2000 letras)"), "keys": keys, "seconds": {"type": "integer", "description": "Lo más que se espera a que conteste, de 1 a 60 (5 si no se dice)"}}), &[]),
        tool("debug", "Depurar", "Arranca el programa del proyecto en el depurador (C, C++, Ada, Rust, Python), compilándolo antes, y lo lleva paso a paso. Dice dónde se ha parado, con su código, las variables, la pila y lo que ha escrito. Úsala en vez de llenar el código de mensajes: se para sola donde se rompe (señal, panic, excepción sin recoger). El programa no tiene entrada: dale los datos con `args`.", json!({
            "action": {"type": "string", "enum": ["start", "continue", "next", "step_in", "step_out", "pause", "eval", "stop"], "description": "start: empezar; next: la línea siguiente; eval: mirar o cambiar valores con `expr`"},
            "breakpoints": {"type": "array", "items": {"type": "string"}, "description": "Dónde parar, en lugar de los de antes: «src/a.c:42», «src/a.c:42 if n > 3», una función («media») o, para apuntar valores sin pararse, «src/a.c:42 log n={n}»"},
            "expr": {"type": "array", "items": {"type": "string"}, "description": "Expresiones en el lenguaje del programa. En los compilados, también órdenes de gdb que miran: ptype, x/, info, watch"},
            "frame": at("El marco de la pila donde se mira `expr`"),
            "times": at("Repetirlo: 5 líneas, la tercera vez que pasa…"),
            "program": s("Otro programa compilado, como el de las pruebas"),
            "args": {"type": "array", "items": {"type": "string"}, "description": "Los argumentos del programa"},
            "exceptions": {"type": "boolean", "description": "Parar también en las excepciones que alguien recoge"},
            "hidden": {"type": "boolean", "description": "Si tiene ventana, en una pantalla aparte"},
            "seconds": at("Lo más que se espera a que se pare (20 si no se dice)")
        }), &["action"]),
        tool("stop_app", "Parar el programa", "Para el programa lanzado con `run_app`.", json!({}), &[]),
        tool("open_file", "Enseñar un fichero", "Abre un fichero en el editor del usuario, en esa línea. Solo si pide verlo.", json!({"path": path, "line": {"type": "integer", "description": "La línea, desde 1"}}), &["path"]),
    ])
}

/// Le pasa la petición a la ventana y espera lo que contesta.
fn ask_window(file: &Path, tool: &str, args: &Value) -> Result<Answer, String> {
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
    let png = r["png"].as_str().map(PathBuf::from);
    text("ok").map(|text| Answer { text, png }).ok_or_else(|| text("err").unwrap_or_else(gone))
}

// ---- la mitad de la ventana ----

struct Call {
    tool: String,
    args: Value,
    reply: Sender<Result<Answer, String>>,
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
    /// Poniendo la pantalla aparte; luego se lanza ahí el programa.
    Stage { job: crate::job::Job<Result<crate::drive::Stage, String>>, secs: u64 },
    /// El programa del proyecto, en marcha, hasta entonces.
    App { until: Instant, note: &'static str },
    /// Mirando la ventana del programa o usándola: lo que se dirá (si no hay
    /// nada que decir, el fallo no se cuenta), lo que llevaba escrito y desde
    /// cuándo no se la encuentra.
    Drive { job: Option<crate::job::Job<Result<Option<PathBuf>, String>>>, text: String, must: bool, before: Vec<String>, lost: Option<(Instant, String)> },
    /// Escribiéndole en su terminal, a trozos, y esperando a que conteste.
    Input { left: std::collections::VecDeque<Vec<u8>>, next: Instant, before: Vec<String>, last: Vec<String>, moved: Option<Instant>, until: Instant, wait: Duration },
    Stop { until: Instant },
    /// Mirando si el proyecto está listo para Cid.
    Ready,
    /// Pasando las pruebas de los objetivos del plan.
    Goals(crate::plan::Checking),
    /// Midiendo qué líneas recorren las pruebas.
    Cover(Box<crate::agentcover::Covering>),
    Debug(Box<crate::agentdebug::Debugging>),
}

struct Work {
    step: Step,
    reply: Sender<Result<Answer, String>>,
    end: Instant,
    /// La imagen que va con la respuesta.
    png: Option<PathBuf>,
}

/// Lo que escucha la ventana para su agente.
#[derive(Default)]
pub struct EdMcp {
    file: Option<PathBuf>,
    port: u16,
    token: String,
    /// Las herramientas que no se le ofrecen al agente.
    off: Vec<&'static str>,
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
    /// Con `hands`, el agente puede usar el programa que está haciendo.
    pub fn file(&mut self, hands: bool, plan: bool, ctx: &egui::Context) -> Option<PathBuf> {
        let here = |t: &&&str| !hands || (**t != "send_input" && !crate::drive::can());
        let mut off: Vec<&'static str> = HANDS.iter().filter(here).copied().collect();
        if !plan {
            off.push("check_goals");
        }
        if let Some(f) = self.file.as_ref().filter(|_| off != self.off) {
            crate::instance::write_private(f, &json!({"port": self.port, "token": self.token, "off": off}).to_string()).ok()?;
            self.off = off.clone();
        }
        if self.file.is_none() {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let token = crate::instance::token();
            let dir = crate::sys::state_base()?.join("cid");
            std::fs::create_dir_all(&dir).ok()?;
            let f = dir.join(format!("editor-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            crate::instance::write_private(&f, &json!({"port": port, "token": token, "off": off}).to_string()).ok()?;
            (self.off, self.token) = (off, token.clone());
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
        Ok(a) => json!({"ok": a.text, "png": a.png}),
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

/// Dónde dejar una captura para el agente.
fn shot_path() -> Result<PathBuf, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    Ok(crate::sys::state_base().ok_or("no hay dónde guardarla")?.join("cid").join(format!("captura-{}-{n}.png", std::process::id())))
}

/// Lo que hay de nuevo en `now` respecto a `old`: las dos son las últimas
/// líneas de lo mismo, y las primeras pueden haberse ido ya por arriba.
fn added<'a>(old: &[String], now: &'a [String]) -> &'a [String] {
    if old == now {
        return &[];
    }
    // La última puede estar a medias (una pregunta sin salto de línea).
    let old = &old[..old.len().saturating_sub(1)];
    let k = (0..=old.len()).find(|k| now.starts_with(&old[*k..])).unwrap_or(old.len());
    &now[old.len() - k..]
}

impl App {
    pub fn mcp_path(&self, args: &Value) -> Result<PathBuf, String> {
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
            "project_ready" => {
                if !self.trusted() {
                    return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
                }
                // Lo de antes de sus cambios ya no vale.
                if self.ready.as_ref().is_some_and(|r| r.done()) {
                    self.ready = None;
                }
                self.ready_start(false, ctx);
                Ok(Err(Step::Ready))
            }
            "coverage" => Ok(Err(Step::Cover(Box::new(self.cover_tool(a, ctx)?)))),
            "check_goals" => {
                if !self.trusted() {
                    return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
                }
                Ok(Err(Step::Goals(self.plan_tool(a, ctx)?)))
            }
            "debug" => Ok(self.debug_tool(a, ctx)?.map_err(|d| Step::Debug(Box::new(d)))),
            "run_app" => {
                if !self.trusted() {
                    return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
                }
                let secs = a["seconds"].as_u64().unwrap_or(5).clamp(1, 60);
                if a["hidden"] == true && !crate::screen::can_hide() {
                    self.mcp_launch(Default::default(), ctx)?;
                    let note = "(Aquí no se puede tener una pantalla aparte, hace falta sway: el programa sale en la del usuario.) ";
                    return Ok(Err(Step::App { until: now + Duration::from_secs(secs), note }));
                }
                if a["hidden"] == true && !self.runner.stage.place.alive() {
                    return Ok(Err(Step::Stage { job: crate::job::Job::start("pantalla aparte", ctx, |_| crate::drive::Stage::hidden()), secs }));
                }
                let stage = if a["hidden"] == true { self.runner.stage.clone() } else { Default::default() };
                self.mcp_launch(stage, ctx)?;
                Ok(Err(Step::App { until: now + Duration::from_secs(secs), note: "" }))
            }
            "stop_app" => {
                if !self.runner_live() {
                    return Ok(Ok("Ya estaba parado.".into()));
                }
                self.runner_stop();
                Ok(Err(Step::Stop { until: now + Duration::from_secs(3) }))
            }
            "screenshot" => {
                let pid = self.mcp_running()?;
                let (stage, to) = (self.runner.stage.clone(), shot_path()?);
                let job = crate::job::Job::start("captura", ctx, move |_| stage.look(pid, to).map(Some));
                Ok(Err(Step::Drive { job: Some(job), text: String::new(), must: true, before: self.runner.out.clone(), lost: None }))
            }
            "click" | "type_text" => {
                let pid = self.mcp_running()?;
                let act = if tool == "click" { crate::drive::Act::click(a)? } else { crate::drive::Act::typing(a)? };
                let stage = self.runner.stage.clone();
                let look = if a["look"] == false { None } else { Some(shot_path()?) };
                let wait = Duration::from_millis(a["wait_ms"].as_u64().unwrap_or(400).min(20_000));
                let job = crate::job::Job::start("usar el programa", ctx, move |_| stage.act(pid, &act, wait, look));
                Ok(Err(Step::Drive { job: Some(job), text: "Hecho.".into(), must: true, before: self.runner.out.clone(), lost: None }))
            }
            "send_input" => {
                self.mcp_running()?;
                if !self.runner.mine {
                    // Detrás de ese hay una shell: lo que se escriba podría acabar siendo una orden.
                    return Err("Ese programa lo ha lanzado el usuario: lánzalo tú con run_app y escríbele a ese".into());
                }
                let Some(t) = self.runner_term() else { return Err("Su terminal ya no está".into()) };
                let left = crate::drive::term_input(a, t.app_cursor())?.into();
                let now_out = self.mcp_term();
                let wait = Duration::from_secs(a["seconds"].as_u64().unwrap_or(5).clamp(1, 60));
                Ok(Err(Step::Input { left, next: now, before: now_out.clone(), last: now_out, moved: None, until: now + wait, wait }))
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

    /// El programa que ha lanzado, si sigue en marcha.
    fn mcp_running(&self) -> Result<u32, String> {
        self.runner.pid.filter(|_| self.runner_live()).ok_or_else(|| "No hay ningún programa en marcha: lánzalo con run_app".into())
    }

    /// Lanza el programa sin quitarle el teclado a quien está escribiendo.
    fn mcp_launch(&mut self, stage: crate::drive::Stage, ctx: &egui::Context) -> Result<(), String> {
        let (focus, id) = (self.focus, ctx.memory(|m| m.focused()));
        self.runner_launch(stage, true, ctx)?;
        self.focus = focus;
        if let Some(id) = id {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        Ok(())
    }

    /// Lo que se ve en la terminal del programa.
    fn mcp_term(&self) -> Vec<String> {
        self.runner_term().map(|t| t.screen().unwrap_or_else(|| t.recent(400))).unwrap_or_default()
    }

    /// Cómo está el programa y lo que ha escrito desde `before`.
    fn mcp_app_state(&self, before: &[String]) -> String {
        let end = match self.runner.code {
            Some(c) => format!("Ha acabado con el código {c}."),
            None if self.runner.since.is_none() => "Se ha cerrado su terminal.".to_string(),
            None => "Sigue en marcha (páralo con stop_app cuando termines).".to_string(),
        };
        if let Some(s) = self.runner_term().filter(|_| self.runner.code.is_none()).and_then(|t| t.screen()) {
            return format!("{end} Su pantalla:\n{}", s.join("\n"));
        }
        let new = added(before, &self.runner.out);
        if new.iter().all(|l| l.trim().is_empty()) { format!("{end} No ha escrito nada.") } else { format!("{end} Lo que ha escrito:\n{}", crate::aiact::tail(new, 200)) }
    }

    /// Un paso más: lo que hay que contestar, o nada todavía. La imagen que
    /// vaya con la respuesta, en `png`.
    fn mcp_step(&mut self, step: &mut Step, png: &mut Option<PathBuf>, late: bool, ctx: &egui::Context) -> Option<Result<String, String>> {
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
                if self.tests.scan.is_some() && !late {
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
                if path.is_none() && name.is_none() {
                    // La orden del proyecto, si la tiene o si aquí no se reconoce
                    // ninguna prueba (en Bash no se buscan una a una).
                    let own = self.project().check_cmd;
                    let cmd = Some(own.trim().to_string()).filter(|c| !c.is_empty()).or_else(|| crate::guide::own_check(&self.root));
                    let cmd = cmd.or_else(|| which.is_empty().then(|| crate::check::command(&self.root, &[])).flatten());
                    if let Some(cmd) = cmd {
                        self.start_tests(which.clone(), crate::i18n::tr("Comprobar el proyecto").into_owned(), cmd, ctx);
                        *step = Step::Tests { which };
                        return None;
                    }
                }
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
            Step::Stage { job, secs } => {
                let r = match job.poll() {
                    Some(r) => crate::job::flat(r),
                    None if late => Err("no ha arrancado a tiempo".to_string()),
                    None => return None,
                };
                let (stage, note) = match r {
                    Ok(s) => (s, ""),
                    Err(e) => {
                        crate::diag::note(crate::diag::Area::Agent, crate::diag::Level::Warn, "No arranca la pantalla aparte", &[]);
                        eprintln!("cid: pantalla aparte: {e}");
                        (Default::default(), "(La pantalla aparte no arranca: el programa sale en la del usuario.) ")
                    }
                };
                let until = now + Duration::from_secs(*secs);
                if let Err(e) = self.mcp_launch(stage, ctx) {
                    return Some(Err(e));
                }
                *step = Step::App { until, note };
                None
            }
            Step::App { until, note } => {
                if self.runner.code.is_none() && self.runner.since.is_some() && now < *until {
                    return None;
                }
                let text = format!("{note}{}", self.mcp_app_state(&[]));
                let live = self.runner.pid.filter(|_| self.runner.code.is_none() && self.runner.since.is_some());
                let (Some(pid), Ok(to), true) = (live, shot_path(), self.runner_term().is_some_and(|t| t.screen().is_none())) else { return Some(Ok(text)) };
                // Si tiene ventana, también cómo es.
                let stage = self.runner.stage.clone();
                let job = crate::job::Job::start("captura", ctx, move |_| stage.look(pid, to).map(Some));
                *step = Step::Drive { job: Some(job), text, must: false, before: vec![], lost: None };
                None
            }
            Step::Drive { job, text, must, before, lost } => {
                match job.as_ref().map(|j| j.poll()) {
                    Some(None) if late => return Some(Err("El programa no ha dejado hacerlo a tiempo".into())),
                    Some(None) => return None,
                    Some(Some(r)) => {
                        *job = None;
                        match crate::job::flat(r) {
                            Ok(p) => {
                                // (quien la pide la borra al leerla)
                                if let Some(b) = p.as_ref().and_then(|p| std::fs::read(p).ok()) {
                                    self.snaps_add(b);
                                }
                                *png = p;
                            }
                            Err(_) if !*must => {}
                            // ¿Porque se ha cerrado? Se sabe en cuanto se le mire la terminal.
                            Err(e) => *lost = Some((now, e)),
                        }
                    }
                    None => {}
                }
                if !*must {
                    return Some(Ok(std::mem::take(text)));
                }
                let over = !self.runner_live();
                if let Some((since, e)) = lost {
                    if !over && since.elapsed() < Duration::from_millis(700) {
                        return None;
                    }
                    if !over {
                        return Some(Err(std::mem::take(e)));
                    }
                }
                // (que su código y lo último que ha escrito estén ya leídos)
                if over && self.runner.code.is_none() && self.runner.since.is_some() && !late {
                    return None;
                }
                let new = added(before, &self.runner.out);
                if over {
                    return Some(Ok(format!("{text} {}", self.mcp_app_state(before)).trim().to_string()));
                }
                if !new.is_empty() {
                    text.push_str(&format!(" Ha escrito en la terminal:\n{}", crate::aiact::tail(new, 60)));
                }
                Some(Ok(std::mem::take(text)))
            }
            Step::Input { left, next, before, last, moved, until, wait } => {
                if !self.runner_live() {
                    // Que su código y lo último que ha escrito estén ya leídos.
                    if self.runner.code.is_none() && self.runner.since.is_some() && !late {
                        return None;
                    }
                    let unsent = if left.is_empty() { "" } else { "(Ha acabado antes de recibirlo todo.) " };
                    return Some(Ok(format!("{unsent}{}", self.mcp_app_state(before))));
                }
                if !left.is_empty() {
                    if now >= *next {
                        if let (Some(t), Some(b)) = (self.runner_term(), left.pop_front()) {
                            t.write(b);
                        }
                        // Escape y otra tecla seguidas parecerían Alt.
                        *next = now + Duration::from_millis(60);
                        (*until, *moved) = (now + *wait, None);
                    }
                    ctx.request_repaint_after(Duration::from_millis(30));
                    return None;
                }
                let shown = self.mcp_term();
                if shown != *last {
                    (*last, *moved) = (shown, Some(now));
                }
                // Contesta y se queda quieto, o se acaba el tiempo.
                if now < *until && moved.is_none_or(|m| m.elapsed() < Duration::from_millis(400)) {
                    return None;
                }
                if self.runner_term().is_some_and(|t| t.screen().is_some()) {
                    return Some(Ok(format!("Su pantalla ahora:\n{}", last.join("\n"))));
                }
                let new = added(before, last);
                Some(Ok(if new.is_empty() { "No ha contestado nada en ese tiempo. Sigue en marcha.".into() } else { format!("Sigue en marcha. Ha escrito:\n{}", crate::aiact::tail(new, 200)) }))
            }
            Step::Debug(d) => self.debug_tool_step(d, late, ctx),
            Step::Cover(c) => self.cover_tool_step(c, late, ctx),
            Step::Goals(job) => match job.poll() {
                Some(Ok(seen)) => {
                    self.plan_apply(&seen);
                    Some(Ok(self.plan_report(&seen)))
                }
                Some(Err(e)) => Some(Err(e.into())),
                None => late.then(|| Err("Las pruebas de los objetivos tardan demasiado: pide solo uno con `goals`".into())),
            },
            Step::Ready => match &self.ready {
                Some(r) if r.done() => Some(Ok(r.report())),
                Some(_) if !late => None,
                _ => Some(Err("Se ha dejado de mirar (lo ha cerrado el usuario, o tardaba demasiado)".into())),
            },
            Step::Stop { until } => {
                if !self.runner_live() {
                    return Some(Ok("Parado.".into()));
                }
                if now < *until {
                    return None;
                }
                self.runner_kill();
                Some(Ok("Parado (no hacía caso a Ctrl+C: se ha cerrado su terminal).".into()))
            }
            Step::Tests { which } => {
                if self.output.running || self.tests.running.is_some() {
                    return late.then(|| Err("Las pruebas siguen en marcha después de mucho rato; el usuario las tiene en el panel Salida".into()));
                }
                let result = |ok: bool| which.iter().filter(|w| self.tests.results.get(*w) == Some(&Some(ok))).map(|w| w.1.clone()).collect::<Vec<_>>();
                let (good, bad) = (result(true), result(false));
                let end = match self.output.code {
                    Some(Some(0)) if crate::check::none_ran(&self.output.lines) => {
                        return Some(Err(format!("No se ha ejecutado ninguna prueba: `$ {}` no encuentra {}", self.output.cmd, if which.len() == 1 { which[0].1.as_str() } else { "ninguna" })));
                    }
                    Some(Some(0)) if which.is_empty() => "La comprobación del proyecto ha acabado bien".to_string(),
                    Some(Some(0)) => "Han pasado todas".to_string(),
                    Some(Some(c)) => format!("La orden ha acabado con error ({c})"),
                    _ => "El usuario las ha parado".to_string(),
                };
                let mut out = if good.is_empty() && bad.is_empty() {
                    // Con la orden del proyecto: lo que diga su salida.
                    match crate::check::count(&self.output.lines) {
                        Some((ok, ko)) => format!("{end}. De {} pruebas: {ok} bien, {ko} mal.", ok + ko),
                        None => format!("{end}. La salida no dice cuántas pruebas han pasado: `$ {}`.", self.output.cmd),
                    }
                } else {
                    format!("{end}. De {} pruebas: {} bien, {} mal.", which.len(), good.len(), bad.len())
                };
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
            let gone = self.edmcp.off.contains(&c.tool.as_str());
            match if gone { Err("Esta herramienta está apagada".into()) } else { self.mcp_start(&c.tool, &c.args, ctx) } {
                Ok(Ok(t)) => drop(c.reply.send(Ok(t.into()))),
                Ok(Err(step)) => {
                    let wait = match step {
                        Step::Scan { .. } | Step::App { .. } | Step::Ready | Step::Goals(_) | Step::Cover(_) | Step::Debug(_) => TESTS,
                        Step::Drive { .. } | Step::Input { .. } | Step::Stage { .. } => DRIVE,
                        _ => LSP,
                    };
                    self.edmcp.work.push(Work { step, reply: c.reply, end: Instant::now() + wait, png: None });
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
            match self.mcp_step(&mut w.step, &mut w.png, late, ctx) {
                Some(r) => drop(w.reply.send(r.map(|text| Answer { text, png: w.png.take() }))),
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

    /// Lo que ve el usuario de cada una: ninguna sale con su nombre interno.
    #[test]
    fn dichas_para_el_usuario() {
        for t in tools().as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            assert!(plain(&format!("mcp__cid-editor__{name}"), &json!({})).is_some_and(|p| !p.0.contains('_')), "{name}");
        }
        let line = |tool: &str, a: Value| plain(tool, &a).map(|(verb, what)| format!("{verb}|{what}"));
        let start = json!({"action": "start", "breakpoints": ["a.c:9 if n > 3", "media"], "args": ["-v"]});
        assert_eq!(line("mcp__cid-editor__debug", start).as_deref(), Some("Depurar|a.c:9 if n > 3, media · -v"));
        assert_eq!(line("cid-editor-click", json!({"x": 10, "y": 20, "to_x": 30, "to_y": 40})).as_deref(), Some("Pulsar en el programa|10, 20 → 30, 40"));
        assert_eq!(line("cid-editor/type_text", json!({"text": "hola", "keys": ["enter"]})).as_deref(), Some("Escribir en el programa|hola · enter"));
        assert_eq!(line("cid-editor_check_goals", json!({"goals": [1, 3]})).as_deref(), Some("Comprobar los objetivos del plan|1, 3"));
        assert_eq!((line("mcp__cid-pdf__pdf_text", json!({})), line("Bash", json!({}))), (None, None));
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
        let png = std::env::temp_dir().join(format!("cid-edmcp-{}.png", std::process::id()));
        std::fs::write(&png, b"imagen").unwrap();
        let call = |_: &str, a: &Value| match a["x"].as_i64() {
            Some(1) => Ok("bien".to_string().into()),
            Some(3) => Ok(Answer { text: "Hecho.".into(), png: Some(png.clone()) }),
            _ => Err("mal".to_string()),
        };
        let all = Vec::new;
        assert!(serve(&json!({"method": "notifications/initialized"}), all, call).is_none());
        let names = |off: Vec<String>| {
            let l = serve(&json!({"id": 1, "method": "tools/list"}), || off.clone(), call).unwrap();
            l["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        let every = names(vec![]);
        assert!(READ_ONLY.iter().chain(HANDS).all(|r| every.iter().any(|n| n == r)));
        // Lo apagado, ni se nombra.
        let some = names(vec!["click".into()]);
        assert!(!some.contains(&"click".to_string()) && some.len() + 1 == every.len());
        let ask = |x: i32| serve(&json!({"id": 2, "method": "tools/call", "params": {"name": "symbols", "arguments": {"x": x}}}), all, call).unwrap();
        assert_eq!((ask(1)["result"]["isError"].clone(), ask(2)["result"]["content"][0]["text"].clone()), (json!(false), json!("mal")));
        // Con imagen: el texto, la imagen, y el fichero ya no está.
        let c = ask(3)["result"]["content"].clone();
        assert_eq!((c[0]["text"].as_str(), c[1]["type"].as_str(), png.exists()), (Some("Hecho."), Some("image"), false));
    }

    #[test]
    fn lo_nuevo_de_la_terminal() {
        let v = |t: &str| t.lines().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(added(&v("a\nb\n¿nombre? "), &v("a\nb\n¿nombre? Ana\nhola")), v("¿nombre? Ana\nhola"));
        assert_eq!(added(&v("a\nb\nc\nd"), &v("c\nd\ne")), v("d\ne"));
        assert!(added(&v("a\nb"), &v("a\nb")).is_empty());
        assert_eq!(added(&[], &v("a")), v("a"));
        assert_eq!(added(&v("x\ny"), &v("a\nb")), v("a\nb"));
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
        let Some(file) = app.edmcp.file(true, true, &ctx) else { return };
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
            h.join().unwrap().map(|a| a.text)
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

    /// Un proyecto con su ventana de Cid, y un agente que le pide cosas.
    #[cfg(target_os = "linux")]
    struct Desk {
        app: App,
        ctx: egui::Context,
        dir: PathBuf,
        file: PathBuf,
    }

    #[cfg(target_os = "linux")]
    impl Desk {
        fn new(tag: &str, run: &str) -> Option<Self> {
            let dir = std::env::temp_dir().join(format!("cid-edmcp-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(".cid")).unwrap();
            let dir = dir.canonicalize().unwrap();
            std::fs::write(dir.join(".cid/proyecto.toml"), format!("ejecutar = {}\n", json!(run))).unwrap();
            let ctx = egui::Context::default();
            let mut app = App::new_window(&ctx, dir.clone(), 1);
            app.settings.ask_trust = false;
            let file = app.edmcp.file(true, true, &ctx)?;
            Some(Self { app, ctx, dir, file })
        }

        fn ask(&mut self, tool: &str, args: Value) -> Result<Answer, String> {
            let (f, t) = (self.file.clone(), tool.to_string());
            let h = std::thread::spawn(move || ask_window(&f, &t, &args));
            let start = Instant::now();
            while !h.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(90), "{tool}: no contesta");
                self.app.turn_tick(&self.ctx);
                self.app.output_tick();
                self.app.ready_tick(&self.ctx);
                self.app.debug_tick();
                self.app.snaps_tick(&self.ctx);
                self.app.editor_mcp_tick(&self.ctx);
                std::thread::sleep(Duration::from_millis(10));
            }
            h.join().unwrap()
        }

        /// El usuario manda un mensaje: empieza un turno.
        fn turn(&mut self) {
            self.app.agent.msgs.push(crate::agent::Msg { role: crate::agent::Role::User, text: "haz algo".into(), streaming: false });
            self.app.checkpoint_take(&self.ctx);
            self.app.turn_begin();
            self.app.agent.running = true;
        }

        /// Hasta que el antes y el después de la tarjeta digan eso (vacío: que
        /// ya se sepa cómo era antes).
        fn snaps(&mut self, want: &str) {
            let start = Instant::now();
            while self.app.snaps.said() != want || !self.app.snaps.ready() {
                assert!(start.elapsed() < Duration::from_secs(40), "«{}» y no «{want}»", self.app.snaps.said());
                self.turn_ticks();
            }
        }

        fn turn_ticks(&mut self) {
            self.app.checkpoint_tick();
            self.app.turn_tick(&self.ctx);
            self.app.snaps_tick(&self.ctx);
            std::thread::sleep(Duration::from_millis(10));
        }

        /// El agente acaba, habiendo cambiado ese fichero.
        fn over(&mut self, file: &str) {
            let turn = self.app.agent.msgs.len() - 1;
            self.app.agent.changes.push(crate::agent::Change { turn, path: self.dir.join(file), before: Some("nada\n".into()) });
            self.app.agent.running = false;
            self.app.turn_ended();
        }

        fn text(&mut self, tool: &str, args: Value) -> String {
            self.ask(tool, args).unwrap().text
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Lo que no recorre ninguna prueba, midiéndolo de verdad en cada lenguaje.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_ve_lo_que_no_se_prueba() {
        let have = |t: &[&str]| t.iter().all(|t| crate::lsp::in_path(t));
        if !have(&["cmake", "ctest", "cc", "gcov", "git", "python3"]) {
            return;
        }
        let Some(mut d) = Desk::project("cubre", &[("CMakeLists.txt", "cmake_minimum_required(VERSION 3.16)\nproject(x C)\nenable_testing()\nadd_executable(p main.c)\nadd_executable(t t.c suma.c)\nadd_test(NAME suma COMMAND t)\n"), ("main.c", "int main(void) {\n    return 0;\n}\n"), ("suma.c", "int suma(int a, int b) {\n    return a + b;\n}\n"), ("t.c", "int suma(int, int);\nint main(void) {\n    return suma(1, 2) == 3 ? 0 : 1;\n}\n")]) else { return };
        for a in [&["config", "user.email", "x@x"][..], &["config", "user.name", "x"], &["add", "-A"], &["commit", "-qm", "x"]] {
            crate::git::git(&d.dir, a).unwrap();
        }
        // Sin nada nuevo, el proyecto entero: también lo que no usa ninguna prueba.
        let r = d.text("coverage", json!({}));
        assert!(r.starts_with("No hay líneas nuevas") && r.contains("main.c: 0 de 2; sin recorrer: 1-2") && !r.contains("suma.c"), "{r}");
        // C y Python a la vez, cada uno con lo suyo.
        d.put(&[("suma.c", "int suma(int a, int b) {\n    if (a < 0)\n        return -1;\n    return a + b;\n}\n"), ("cuenta.py", "def cuenta(n):\n    if n > 9:\n        return 'muchos'\n    return str(n)\n"), ("suelto.py", "def nadie():\n    return 1\n"), ("tests/test_cuenta.py", "import unittest\nfrom cuenta import cuenta\n\nclass Cuenta(unittest.TestCase):\n    def test_uno(self):\n        self.assertEqual(cuenta(1), '1')\n")]);
        let r = d.text("coverage", json!({}));
        assert!(r.contains("líneas nuevas con código (desde el último commit)"), "{r}");
        for t in ["suma.c: 3\n    3          return -1;", "cuenta.py: 3\n    3          return 'muchos'", "suelto.py"] {
            assert!(r.contains(t), "falta {t:?} en:\n{r}");
        }
        assert!(!d.app.coverage.show && !d.dir.join(".cid/cobertura.html").exists() && !d.app.coverage.files.is_empty());
        // El informe en HTML se hace cuando lo pide el usuario, y es de lo último que se ha medido.
        let html = |d: &mut Desk| {
            d.app.run(crate::app::Action::OpenCoverageHtml, &d.ctx);
            std::fs::read_to_string(d.dir.join(".cid/cobertura.html")).unwrap()
        };
        assert!(html(&mut d).contains("cuenta.py"));
        let r = d.text("coverage", json!({"path": "main.c"}));
        assert!(r.starts_with("De las 2 líneas con código de main.c, las pruebas recorren 0 (0 %)."), "{r}");
        let h = html(&mut d);
        assert!(h.contains("main.c") && !h.contains("cuenta.py"), "el informe es de la medida anterior");
        assert!(d.ask("coverage", json!({"path": "CMakeLists.txt"})).unwrap_err().contains("no se puede medir"));
        // Si no compila, lo que ha dicho el compilador; y lo de antes sigue ahí.
        d.put(&[("suma.c", "int suma(int a, int b) { return a + ; }\n")]);
        let e = d.ask("coverage", json!({"path": "suma.c"})).unwrap_err();
        assert!(e.contains("No ha salido informe de ctest") && e.contains("error:") && !d.app.coverage.files.is_empty() && !d.app.coverage.html_old, "{e}");
        let _ = std::fs::remove_dir_all(d.app.find_backends()[0].report().at.parent().unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_ve_lo_que_no_se_prueba_en_ada_y_rust() {
        let have = |t: &[&str]| t.iter().all(|t| crate::lsp::in_path(t));
        let clean = |d: &Desk| {
            for b in d.app.find_backends() {
                let _ = std::fs::remove_dir_all(b.report().at.parent().unwrap());
            }
        };
        // Con gcov, que es lo que trae GNAT (gnatcov se instala aparte).
        if have(&["gprbuild", "gcov"]) && !have(&["gnatcov"]) {
            let Some(mut d) = Desk::project("cubre-ada", &[("cuentas.gpr", "project Cuentas is\n   for Source_Dirs use (\"src\", \"tests\");\n   for Object_Dir use \"obj\";\n   for Exec_Dir use \"bin\";\n   for Main use (\"probar.adb\");\nend Cuentas;\n"), ("src/cuentas.ads", "package Cuentas is\n   function Suma (A, B : Integer) return Integer;\nend Cuentas;\n"), ("src/cuentas.adb", "package body Cuentas is\n   function Suma (A, B : Integer) return Integer is\n   begin\n      if A < 0 then\n         return -1;\n      end if;\n      return A + B;\n   end Suma;\nend Cuentas;\n"), ("tests/probar.adb", "with Cuentas;\nprocedure Probar is\nbegin\n   if Cuentas.Suma (1, 2) /= 3 then\n      raise Program_Error;\n   end if;\nend Probar;\n")]) else { return };
            let r = d.text("coverage", json!({"path": "src/cuentas.adb"}));
            assert!(r.contains("cuentas.adb: 5\n    5           return -1;"), "{r}");
            clean(&d);
        }
        if have(&["cargo"]) && crate::coverage::llvm_tool("llvm-cov").is_some() && crate::coverage::llvm_tool("llvm-profdata").is_some() {
            let Some(mut d) = Desk::project("cubre-rust", &[("Cargo.toml", "[package]\nname = \"r\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"), ("src/lib.rs", "pub fn suma(a: i32, b: i32) -> i32 {\n    if a < 0 {\n        return -1;\n    }\n    a + b\n}\n"), ("tests/fuera.rs", "#[test]\nfn suma() {\n    assert_eq!(r::suma(1, 2), 3);\n}\n")]) else { return };
            let r = d.text("coverage", json!({"path": "src/lib.rs"}));
            assert!(r.contains("src/lib.rs: 3\n    3          return -1;") && !r.contains("Ojo"), "{r}");
            clean(&d);
        }
    }

    /// Los objetivos del plan, con las pruebas de cada lenguaje: por su nombre
    /// o con una orden. Una que no existe no cuenta como que pase.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_marca_los_objetivos() {
        let Some(mut d) = Desk::new("plan", "true") else { return };
        let e = d.ask("check_goals", json!({})).unwrap_err();
        assert!(e.contains("No hay plan") && e.contains(".cid/plan.md"), "{e}");
        let have = |t: &[&str]| t.iter().all(|t| crate::lsp::in_path(t));
        let mut plan = vec!["- [ ] Suma en Bash · prueba: `./suma.sh`", "- [ ] Aún no está · prueba: `no_existe`", "- [ ] Sin prueba"];
        d.put(&[("suma.sh", "#!/bin/sh\ntest $((1 + 1)) = 2\n")]);
        std::fs::set_permissions(d.dir.join("suma.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let mut good = vec!["Suma en Bash"];
        if have(&["cmake", "ctest", "cc"]) {
            d.put(&[("CMakeLists.txt", "cmake_minimum_required(VERSION 3.16)\nproject(x C)\nenable_testing()\nadd_executable(p p.c)\nadd_test(NAME en_c COMMAND p 0)\nadd_test(NAME en_c_mal COMMAND p 1)\n")]);
            d.put(&[("p.c", "#include <stdlib.h>\nint main(int c, char **v) { return atoi(v[1]); }\n")]);
            plan.extend(["- [ ] En C · prueba: `en_c`", "- [x] En C mal · prueba: `en_c_mal`"]);
            good.push("En C");
        }
        if have(&["cargo"]) {
            d.put(&[("r/Cargo.toml", "[package]\nname = \"r\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")]);
            d.put(&[("r/src/lib.rs", "pub fn uno() -> i32 { 1 }\n")]);
            d.put(&[("r/tests/fuera.rs", "#[test]\nfn desde_fuera() { assert_eq!(r::uno(), 1); }\n")]);
            plan.push("- [ ] En Rust, desde fuera · prueba: `desde_fuera`");
            good.push("En Rust, desde fuera");
        }
        if have(&["python3"]) {
            d.put(&[("tests/test_py.py", "import unittest\n\nclass Suma(unittest.TestCase):\n    def test_py(self):\n        self.assertEqual(1 + 1, 2)\n")]);
            plan.push("- [ ] En Python · prueba: `tests/test_py.py::Suma::test_py`");
            good.push("En Python");
        }
        d.put(&[(".cid/plan.md", &format!("# Plan: sumas\n\n{}\n", plan.join("\n")))]);
        let r = d.text("check_goals", json!({"goals": [1]}));
        assert!(r.starts_with(&format!("Hechos {} de {}", 1 + usize::from(have(&["cmake", "ctest", "cc"])), plan.len())) && r.contains("1. Suma en Bash — pasa"), "{r}");
        assert!(d.ask("check_goals", json!({"goals": [99]})).is_err());
        d.text("check_goals", json!({}));
        // El que estaba marcado sin que pase: al pedirlo por su número, se desmarca.
        let n = plan.iter().position(|p| p.contains("En C mal"));
        if let Some(n) = n {
            let r = d.text("check_goals", json!({"goals": [n + 1]}));
            assert!(r.contains("no pasa (prueba: `en_c_mal`)") && r.contains("Failed"), "{r}");
        }
        let now: Vec<String> = d.app.plan.goals.iter().filter(|g| g.done).map(|g| g.text.clone()).collect();
        assert_eq!(now, good);
        // Apagado en Ajustes, ni se ofrece.
        let ctx = d.ctx.clone();
        let f = d.app.edmcp.file(true, false, &ctx).unwrap();
        assert!(off(&f).contains(&"check_goals".to_string()));
    }

    /// Un programa que pregunta y contesta en la terminal.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_le_escribe_a_su_programa() {
        let Some(mut d) = Desk::new("terminal", "bash saluda.sh") else { return };
        std::fs::write(d.dir.join("saluda.sh"), "read -p '¿Nombre? ' n\necho \"Hola, $n\"\nread -p '¿Otra? ' x\nexit 7\n").unwrap();
        assert!(d.ask("send_input", json!({"text": "x"})).unwrap_err().contains("run_app"));
        let r = d.text("run_app", json!({"seconds": 1}));
        assert!(r.starts_with("Sigue en marcha") && r.contains("¿Nombre?"), "{r}");
        let r = d.text("send_input", json!({"text": "Begoña", "keys": ["enter"]}));
        assert!(r.starts_with("Sigue en marcha") && r.contains("Hola, Begoña") && r.contains("¿Otra?"), "{r}");
        // Acaba, y lo que se le escriba ya no llega a ninguna shell.
        let r = d.text("send_input", json!({"text": "no\ntouch colado\n"}));
        assert!(r.contains("Ha acabado con el código 7") && !r.contains("Hola"), "{r}");
        d.app.runner_term().unwrap().write(b"touch colado\r".to_vec());
        assert!(d.ask("send_input", json!({"text": "touch colado", "keys": ["enter"]})).is_err());
        std::thread::sleep(Duration::from_millis(400));
        assert!(!d.dir.join("colado").exists());
        // El que lanza el usuario tiene una shell detrás: a ese no se le escribe.
        let ctx = d.ctx.clone();
        d.app.runner_start(&ctx).unwrap();
        assert!(d.ask("send_input", json!({"text": "x"})).unwrap_err().contains("lo ha lanzado el usuario"));
        d.app.runner_kill();
        // Uno que no hace caso a Ctrl+C.
        std::fs::write(d.dir.join("saluda.sh"), "trap '' INT\necho terco\nwhile :; do sleep 0.2; done\n").unwrap();
        assert!(d.text("run_app", json!({"seconds": 1})).contains("terco"));
        assert!(d.text("stop_app", json!({})).contains("no hacía caso"));
        assert!(d.text("stop_app", json!({})).contains("Ya estaba parado"));
    }

    /// Lo que escribía el programa antes de tocar nada y lo que escribe ahora,
    /// lo cambie el agente con sus herramientas o con una orden suya.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_antes_y_el_después() {
        if !crate::lsp::in_path("git") {
            return;
        }
        let Some(mut d) = Desk::new("antes", "bash hola.sh") else { return };
        crate::git::git(&d.dir, &["init", "-q", "-b", "main"]).unwrap();
        d.app.git.repo = Some(d.dir.clone());
        d.put(&[("hola.sh", "echo Hola\n")]);
        // El agente lo ejecuta para ver cómo está, lo cambia y lo ejecuta otra vez.
        d.turn();
        while d.app.points.list[0].photo.is_none() {
            d.app.checkpoint_tick();
        }
        d.text("run_app", json!({"seconds": 5}));
        d.snaps("");
        d.put(&[("hola.sh", "echo Hola\necho Adiós\n")]);
        d.text("run_app", json!({"seconds": 5}));
        d.snaps("1 de 1 · Hola +Adiós");
        // Uno que pregunta: lo del principio, y también cómo acaba.
        d.put(&[("hola.sh", "echo Hola\nread -p '¿Nombre? ' n\necho \"Eres $n\"\n")]);
        d.text("run_app", json!({"seconds": 1}));
        d.snaps("1 de 1 · Hola +¿Nombre?");
        d.text("send_input", json!({"text": "Ana\n"}));
        d.snaps("1 de 2 · Hola +¿Nombre?");
        // Otro turno: lo de recién arrancado es ahora lo de antes. Lo lanza el
        // usuario, y al arrancar se ve igual: se enseña cómo acaba.
        d.turn();
        assert_eq!(d.app.snaps.said(), "");
        d.app.agent.changes.push(crate::agent::Change { turn: 1, path: d.dir.join("hola.sh"), before: None });
        let ctx = d.ctx.clone();
        d.app.runner_start(&ctx).unwrap();
        d.snaps("1 de 1 · Hola  ¿Nombre?");
        d.app.runner_term().unwrap().write(b"Luis\r".to_vec());
        d.snaps("2 de 2 · Hola -¿Nombre? +¿Nombre? Luis +Eres Luis");
        // Volver atrás: lo de ahora ya no vale.
        d.app.snaps.forget();
        assert_eq!(d.app.snaps.said(), "");
        d.app.runner_kill();
    }

    /// Lo mismo con ventana, y lanzándolo Cid solo al empezar y al acabar.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_antes_y_el_después_de_una_ventana() {
        if !crate::screen::can_hide() || !crate::lsp::in_path("foot") {
            return;
        }
        let Some(mut d) = Desk::new("antes-v", "foot -c /dev/null bash hola.sh") else { return };
        d.app.settings.agent_checkpoints = false;
        d.app.settings.projects.insert(d.dir.to_string_lossy().into_owned(), crate::settings::Project { shots: true, check: Some(false), ..Default::default() });
        d.put(&[("hola.sh", "printf '\\033[?25l\\nHola\\n'; sleep 60\n")]);
        d.turn();
        // Nada con qué comparar: lo lanza al empezar el turno.
        d.snaps("");
        d.put(&[("hola.sh", "printf '\\033[?25l\\nHola\\n\\n\\n\\n\\n\\n\\n\\nAdiós\\n'; sleep 60\n")]);
        d.over("hola.sh");
        d.snaps("1 de 1 · ventana, 1 trozos");
        assert!(d.app.runner.pid.is_none() && d.app.terms.is_empty());
        // El agente lo usa sin que se vea: su captura se compara con la de Cid.
        d.turn();
        d.app.agent.changes.push(crate::agent::Change { turn: 1, path: d.dir.join("hola.sh"), before: None });
        d.text("run_app", json!({"seconds": 1, "hidden": true}));
        d.snaps("1 de 1 · ventana, 0 trozos");
        d.text("stop_app", json!({}));
    }

    /// Lo de antes es de cuando empieza el turno: si el usuario lo ha cambiado
    /// a mano desde la última vez, se vuelve a ejecutar; si no, no.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_antes_es_de_este_turno() {
        if !crate::screen::can_hide() || !crate::lsp::in_path("git") {
            return;
        }
        let Some(mut d) = Desk::new("antes-m", "bash hola.sh") else { return };
        crate::git::git(&d.dir, &["init", "-q", "-b", "main"]).unwrap();
        d.app.git.repo = Some(d.dir.clone());
        d.app.settings.projects.insert(d.dir.to_string_lossy().into_owned(), crate::settings::Project { shots: true, check: Some(false), ..Default::default() });
        let log = d.dir.with_extension("veces");
        let _ = std::fs::remove_file(&log);
        let hola = |what: &str| format!("echo {what}\necho x >> {}\n", json!(log));
        let runs = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
        d.put(&[("hola.sh", &hola("Uno"))]);
        d.turn();
        d.snaps("");
        d.put(&[("hola.sh", &hola("Dos"))]);
        d.over("hola.sh");
        d.snaps("1 de 1 · -Uno +Dos");
        // El usuario cambia algo antes de pedir lo siguiente.
        d.put(&[("hola.sh", &hola("Tres"))]);
        d.turn();
        let start = Instant::now();
        while d.app.snaps.was() != "Tres" {
            assert!(start.elapsed() < Duration::from_secs(40), "{}", d.app.snaps.was());
            d.turn_ticks();
        }
        d.put(&[("hola.sh", &hola("Cuatro"))]);
        d.over("hola.sh");
        d.snaps("1 de 1 · -Tres +Cuatro");
        // Nadie ha tocado nada: vale lo que se vio al acabar.
        d.turn();
        while d.app.points.taking(2) {
            d.app.checkpoint_tick();
        }
        for _ in 0..100 {
            d.turn_ticks();
        }
        assert_eq!((d.app.snaps.was().as_str(), runs()), ("Cuatro", 4));
        let _ = std::fs::remove_file(&log);
    }

    /// Un menú que usa la pantalla entera: se ve cuál está elegida.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_mueve_un_menu() {
        if !crate::lsp::in_path("python3") {
            return;
        }
        let Some(mut d) = Desk::new("menu", "python3 menu.py") else { return };
        let py = "import curses\ndef main(s):\n    curses.curs_set(0)\n    ops, i = ['Nueva', 'Cargar', 'Salir'], 0\n    while True:\n        s.erase()\n        s.addstr(1, 2, 'MI JUEGO')\n        for k, o in enumerate(ops):\n            s.addstr(3 + k, 4, o, curses.A_REVERSE if k == i else 0)\n        k = s.getch()\n        if k == curses.KEY_DOWN: i = (i + 1) % 3\n        if k == 10: return ops[i]\nprint('elegido', curses.wrapper(main))\n";
        std::fs::write(d.dir.join("menu.py"), py).unwrap();
        let r = d.text("run_app", json!({"seconds": 1}));
        assert!(r.contains("MI JUEGO") && r.contains("⟦Nueva⟧") && r.contains("    Cargar"), "{r}");
        let r = d.text("send_input", json!({"keys": ["down", "down"]}));
        assert!(r.contains("    Nueva") && r.contains("⟦Salir⟧"), "{r}");
        let r = d.text("send_input", json!({"keys": ["enter"]}));
        assert!(r.contains("código 0") && r.contains("elegido Salir"), "{r}");
    }

    /// Una ventana de verdad en la pantalla aparte (una terminal que cuenta lo
    /// que le llega del ratón y del teclado).
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_usa_una_ventana_que_no_se_ve() {
        if !crate::screen::can_hide() || !crate::lsp::in_path("foot") || !crate::lsp::in_path("python3") {
            return;
        }
        let Some(mut d) = Desk::new("ventana", "foot -c /dev/null -o scrollback.multiplier=1 -W 80x24 python3 raton.py") else { return };
        // Apunta cada cosa que le llega, tal cual.
        let py = "import sys, tty, os\ntty.setraw(0)\nsys.stdout.write('\\x1b[?1003h\\x1b[?1006hlisto')\nsys.stdout.flush()\nf = open('llega.txt', 'ab', 0)\nwhile True:\n    b = os.read(0, 999)\n    f.write(b)\n    if b'\\x11' in b: break\n";
        std::fs::write(d.dir.join("raton.py"), py).unwrap();
        let came = |d: &Desk| String::from_utf8_lossy(&std::fs::read(d.dir.join("llega.txt")).unwrap_or_default()).into_owned();
        assert!(d.ask("click", json!({"x": 5, "y": 5})).is_err());
        let r = d.ask("run_app", json!({"seconds": 2, "hidden": true})).unwrap();
        assert!(d.app.runner.stage.place.is_hidden(), "{r:?}");
        let png = image::load_from_memory(&crate::shot::read(&r.png.expect("tiene ventana")).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (1280, 800));
        // En medio de la pantalla: está centrada en ella.
        let r = d.ask("click", json!({"x": 640, "y": 400})).unwrap();
        assert!(r.text.starts_with("Hecho") && r.png.is_some_and(|p| crate::shot::read(&p).is_some()));
        let t = came(&d);
        assert!(t.contains("\u{1b}[<0;") && t.contains('m'), "{t:?}");
        let cell = |t: &str| t.rsplit("\u{1b}[<0;").next().and_then(|r| r.split_once(['M', 'm'])).map(|r| r.0.to_string()).unwrap();
        let (col, row) = cell(&t).split_once(';').map(|(c, r)| (c.parse::<i32>().unwrap(), r.parse::<i32>().unwrap())).unwrap();
        assert!((39..=42).contains(&col) && (11..=14).contains(&row), "{col};{row}");
        d.text("click", json!({"x": 640, "y": 400, "button": "wheel_down", "times": 3, "look": false}));
        assert_eq!(came(&d).matches("\u{1b}[<65;").count(), 3);
        d.text("click", json!({"x": 600, "y": 400, "to_x": 700, "to_y": 420, "look": false}));
        assert!(came(&d).contains("\u{1b}[<32;"), "no arrastra");
        // Con eñes, tildes, mayúsculas, un emoji y las teclas de moverse.
        std::fs::write(d.dir.join("llega.txt"), "").unwrap();
        let said = "¡Ñandú, 3×2=6! ~/a_b {€} 👍";
        d.text("type_text", json!({"text": said, "keys": ["enter", "ctrl+s", "up", "shift+a", "alt+x"], "look": false}));
        assert_eq!(came(&d), format!("{said}\r\u{13}\u{1b}[AA\u{1b}x"));
        // Se cierra con esto: se cuenta.
        let r = d.text("type_text", json!({"keys": ["ctrl+q"]}));
        assert!(r.contains("Ha acabado con el código 0"), "{r}");
        // Y la pantalla aparte se usa otra vez.
        let sock = d.app.runner.stage.place.socket().unwrap().to_path_buf();
        d.text("run_app", json!({"seconds": 1, "hidden": true}));
        assert_eq!(d.app.runner.stage.place.socket(), Some(sock.as_path()));
        assert!(d.text("stop_app", json!({})).starts_with("Parado"));
        drop(d);
        // Sin dejar nada detrás.
        let start = Instant::now();
        while sock.parent().unwrap().exists() {
            assert!(start.elapsed() < Duration::from_secs(5), "la pantalla aparte sigue ahí");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Lo mismo a la vista del usuario, con otra ventana delante: al acabar, el
    /// ratón y el teclado tienen que estar donde estaban. A mano, en un
    /// escritorio de pruebas (mueve el ratón y abre ventanas).
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "abre ventanas y mueve el ratón: en un Hyprland o un Sway anidado"]
    fn el_agente_usa_una_ventana_a_la_vista() {
        let Some(mut d) = Desk::new("vista", "foot -c /dev/null -o scrollback.multiplier=1 python3 raton.py") else { return };
        let py = "import sys, tty, os\ntty.setraw(0)\nsys.stdout.write('\\x1b[?1000h\\x1b[?1006hlisto')\nsys.stdout.flush()\nf = open('llega.txt', 'ab', 0)\nwhile True:\n    b = os.read(0, 999)\n    open('mide.txt', 'w').write('%d %d' % os.get_terminal_size())\n    f.write(b)\n    if b'\\x11' in b: break\n";
        std::fs::write(d.dir.join("raton.py"), py).unwrap();
        let came = |d: &Desk| String::from_utf8_lossy(&std::fs::read(d.dir.join("llega.txt")).unwrap_or_default()).into_owned();
        d.text("run_app", json!({"seconds": 3}));
        // La del usuario, que se abre después y se queda el teclado.
        struct Shut(std::process::Child);
        impl Drop for Shut {
            fn drop(&mut self) {
                let _ = (self.0.kill(), self.0.wait());
            }
        }
        let other = Shut(std::process::Command::new("foot").args(["-c", "/dev/null", "sh", "-c", "cat > otra.txt"]).current_dir(&d.dir).spawn().unwrap());
        std::thread::sleep(Duration::from_millis(1500));
        let place = crate::screen::Place::default();
        let (pid, hers) = (d.app.runner.pid.unwrap(), other.0.id());
        assert!(place.has_focus(hers) && !place.has_focus(pid));
        let before = format!("{:?}", place.remember());
        println!("{:?}: {before}\n{:?}", place.desk(), place.window(pid));
        let r = d.ask("screenshot", json!({})).unwrap();
        let png = image::load_from_memory(&crate::shot::read(&r.png.unwrap()).unwrap()).unwrap();
        let (w, h) = (png.width() as f64, png.height() as f64);
        let r = d.ask("click", json!({"x": w * 0.25, "y": h * 0.75})).unwrap();
        assert!(r.png.is_some_and(|p| crate::shot::read(&p).is_some()), "{}", r.text);
        let size = std::fs::read_to_string(d.dir.join("mide.txt")).unwrap();
        let (cols, rows) = size.split_once(' ').map(|(c, r)| (c.parse::<f64>().unwrap(), r.parse::<f64>().unwrap())).unwrap();
        let t = came(&d);
        let (c, r) = t.split("\u{1b}[<0;").nth(1).and_then(|r| r.split_once(['M', 'm'])).and_then(|r| r.0.split_once(';')).map(|(c, r)| (c.parse::<f64>().unwrap(), r.parse::<f64>().unwrap())).unwrap();
        println!("pulsado en la casilla {c},{r} de {cols}×{rows}");
        assert!((c - cols * 0.25).abs() < 2.5 && (r - rows * 0.75).abs() < 2.5);
        d.text("type_text", json!({"text": "Ñandú y {€}", "keys": ["enter"], "look": false}));
        assert!(came(&d).ends_with("Ñandú y {€}\r"), "{:?}", came(&d));
        assert_eq!(format!("{:?}", place.remember()), before);
        assert!(place.has_focus(hers));
        assert_eq!(std::fs::read(d.dir.join("otra.txt")).unwrap(), b"");
        d.app.runner_kill();
    }

    /// Un proyecto de Python como el que dice la guía, haya pytest o no.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_prueba_python() {
        let Some(mut d) = Desk::new("python", "") else { return };
        std::fs::write(d.dir.join(".cid/proyecto.toml"), "").unwrap();
        std::fs::create_dir_all(d.dir.join("tests")).unwrap();
        std::fs::write(d.dir.join("cuentas.py"), "def suma(a, b):\n    return a + b\n").unwrap();
        std::fs::write(d.dir.join("tests/test_cuentas.py"), "import unittest\nfrom cuentas import suma\n\nclass Suma(unittest.TestCase):\n    def test_buena(self):\n        self.assertEqual(suma(1, 2), 3)\n\n    def test_mala(self):\n        self.assertEqual(suma(1, 2), 4)\n").unwrap();
        let r = d.text("run_tests", json!({}));
        assert!(r.contains("1 bien, 1 mal") && r.contains("Suma::test_mala"), "{r}");
        let r = d.text("run_tests", json!({"path": "tests/test_cuentas.py"}));
        assert!(r.contains("1 bien, 1 mal") && r.contains("Fallan: Suma::test_mala"), "{r}");
        let r = d.text("run_tests", json!({"name": "test_buena"}));
        assert!(r.contains("1 bien, 0 mal"), "{r}");
    }

    /// «¿Está listo para Cid?», con proyectos de verdad.
    #[cfg(target_os = "linux")]
    impl Desk {
        fn project(tag: &str, files: &[(&str, &str)]) -> Option<Self> {
            let d = Desk::new(tag, "")?;
            d.put(&[(".cid/proyecto.toml", "")]);
            d.put(files);
            let _ = crate::sys::command("git").args(["init", "-q"]).current_dir(&d.dir).status();
            Some(d)
        }

        fn put(&self, files: &[(&str, &str)]) {
            for (f, t) in files {
                std::fs::create_dir_all(self.dir.join(f).parent().unwrap()).unwrap();
                std::fs::write(self.dir.join(f), t).unwrap();
            }
        }

        /// El informe tiene que llevar todo eso.
        fn ready(&mut self, all: &[&str]) {
            let r = self.text("project_ready", json!({}));
            for x in all {
                assert!(r.contains(x), "falta «{x}» en:\n{r}");
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn si_uno_de_cpp_esta_listo() {
        let have = crate::sys::have;
        if !["cmake", "make", "c++", "git"].iter().all(|t| have(t)) {
            return;
        }
        let good = "cmake_minimum_required(VERSION 3.16)\nproject(hola CXX)\nset(CMAKE_BUILD_TYPE Debug)\nset(CMAKE_EXPORT_COMPILE_COMMANDS ON)\nadd_executable(hola src/main.cpp)\nenable_testing()\nadd_test(NAME hola COMMAND hola)\n";
        let Some(mut d) = Desk::project(
            "listo-cpp",
            &[(".gitignore", "/build/\n"), ("CMakeLists.txt", good), ("src/main.cpp", "#include <iostream>\n\nint main() {\n    std::cout << \"hola\\n\";\n    return 0;\n}\n"), ("AGENTS.md", "- Qué es: un saludo\n")],
        ) else {
            return;
        };
        d.ready(&["está listo para Cid", "Compila y pasa su prueba", "Se ejecuta y acaba bien", "No se cuela en git"]);
        if have("gdb") {
            d.ready(&["Se depura con gdb (se ha parado en main.cpp:4)"]);
        }
        // Sin -g, sin pruebas, sin .gitignore y sin rellenar la guía.
        d.put(&[(".gitignore", ""), ("CMakeLists.txt", "cmake_minimum_required(VERSION 3.16)\nproject(hola CXX)\nadd_executable(hola src/main.cpp)\n"), ("AGENTS.md", "- Qué es:\n")]);
        std::fs::remove_dir_all(d.dir.join("build")).unwrap();
        d.ready(&["no se ve que pase ninguna prueba", "Se colaría en git: build/", "AGENTS.md está sin rellenar", "Lo que ha salido en «Se compila y se prueba»"]);
        // Se rompe al arrancar (con un código de los de romperse, sin dejar un volcado).
        d.put(&[("src/main.cpp", "int main() { return 139; }\n")]);
        d.ready(&["Se rompe al arrancar (código 139)"]);
        // Uno que sigue en marcha, y que luego no queda en marcha.
        d.put(&[("src/main.cpp", "#include <unistd.h>\nint main() { for (;;) sleep(1); }\n")]);
        d.ready(&["Arranca y sigue en marcha"]);
        let running = || std::fs::read_dir("/proc").unwrap().flatten().any(|e| std::fs::read_link(e.path().join("exe")).is_ok_and(|x| x == d.dir.join("build/hola")));
        let start = Instant::now();
        while running() {
            assert!(start.elapsed() < Duration::from_secs(5), "sigue en marcha");
            std::thread::sleep(Duration::from_millis(50));
        }
        // Si no compila, lo demás ni se mira.
        d.put(&[("src/main.cpp", "int main() { return nada; }\n")]);
        d.ready(&["No compila o fallan sus pruebas (código 2)", "Se ejecuta [sin mirar]: Antes hay que arreglar lo de arriba", "was not declared in this scope"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn si_los_demas_estan_listos() {
        let have = crate::sys::have;
        if !have("git") {
            return;
        }
        if have("python3") {
            let test = "import unittest\nfrom cuentas import suma\n\nclass Suma(unittest.TestCase):\n    def test_suma(self):\n        self.assertEqual(suma(1, 2), 3)\n";
            let Some(mut d) = Desk::project("listo-py", &[("main.py", "from cuentas import suma\nprint(suma(1, 2))\n"), ("cuentas.py", "def suma(a, b):\n    return a + b\n"), ("tests/test_cuentas.py", test)]) else { return };
            d.ready(&["Compila y pasa su prueba", "Se ejecuta y acaba bien", "Se colaría en git: __pycache__/", "No tiene AGENTS.md"]);
            d.put(&[("main.py", "print(1 / 0)\n"), (".gitignore", "__pycache__/\n")]);
            d.ready(&["Se rompe al arrancar (código 1)", "ZeroDivisionError", "No se cuela en git"]);
        }
        if have("gprbuild") && have("gnatls") {
            let gpr = "project Hola is\n   for Source_Dirs use (\"src\");\n   for Object_Dir use \"obj\";\n   for Exec_Dir use \"bin\";\n   for Main use (\"hola.adb\");\n   package Compiler is\n      for Default_Switches (\"Ada\") use (\"-g\");\n   end Compiler;\nend Hola;\n";
            let main = "with Ada.Text_IO;\n\nprocedure Hola is\nbegin\n   Ada.Text_IO.Put_Line (\"hola\");\nend Hola;\n";
            let Some(mut d) = Desk::project("listo-ada", &[("hola.gpr", gpr), ("src/hola.adb", main)]) else { return };
            d.ready(&["no se ve que pase ninguna prueba", "Se ejecuta y acaba bien", "Se colaría en git: bin/, obj/"]);
            if have("gdb") {
                d.ready(&["Se depura con gdb (se ha parado en hola.adb:"]);
            }
        }
        if have("make") {
            let make = ".PHONY: test run\ntest:\n\tbash -n saluda.sh\n\t@echo '1 passed'\nrun:\n\tbash saluda.sh\n";
            let Some(mut d) = Desk::project("listo-sh", &[("saluda.sh", "read -rp '¿Nombre? ' n\necho \"Hola, $n\"\n"), ("Makefile", make)]) else { return };
            // Se queda preguntando.
            d.ready(&["Compila y pasa su prueba", "Arranca y sigue en marcha", "bash -x"]);
            d.put(&[(".cid/proyecto.toml", "ejecutar = \"./no-existe\"\n")]);
            d.ready(&["No se encuentra el programa"]);
            // Uno con ventana que no es del proyecto.
            if have("foot") && crate::screen::can_hide() {
                d.put(&[(".cid/proyecto.toml", "ejecutar = \"foot sleep 60\"\n")]);
                d.ready(&["Arranca y abre su ventana"]);
            }
        }
    }

    /// El depurador, con programas de verdad.
    #[cfg(target_os = "linux")]
    impl Desk {
        /// Lo que contesta tiene que llevar todo eso (o el error, si falla).
        fn debug(&mut self, a: Value, all: &[&str]) -> String {
            let r = self.ask("debug", a.clone()).map_or_else(|e| format!("ERROR {e}"), |r| r.text);
            for x in all {
                assert!(r.contains(x), "{a}: falta «{x}» en:\n{r}");
            }
            r
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_depura_cpp() {
        let have = crate::sys::have;
        if crate::debug::gdb().is_none() || !have("c++") || !have("make") || !have("git") {
            return;
        }
        let main = "#include <cstdlib>\n#include <iostream>\n#include <stdexcept>\n#include <vector>\n\nstruct Punto {\n    int x, y;\n};\n\ndouble media(const std::vector<int>& v) {\n    int total = 0;\n    for (int n : v) {\n        total += n;\n    }\n    return total / v.size();\n}\n\nint main(int argc, char** argv) {\n    std::vector<int> v{1, 2, 4};\n    Punto p{3, 4};\n    std::cout << (getenv(\"PATH\") ? \"con entorno\" : \"sin entorno\") << std::endl;\n    std::cout << media(v) << std::endl;\n    if (argc > 1) {\n        int* nada = nullptr;\n        if (argv[1][0] == 't') throw std::runtime_error(\"adrede\");\n        return *nada;\n    }\n    // Aquí no hay código.\n    return p.x;\n}\n";
        let make = "bin/cuentas: src/main.cpp\n\tmkdir -p bin\n\tc++ -g -O0 -o $@ $<\nrun: bin/cuentas\n\t./bin/cuentas\n";
        let Some(mut d) = Desk::project("depura-cpp", &[("src/main.cpp", main), ("Makefile", make)]) else { return };
        d.debug(json!({"action": "next"}), &["ERROR", "empieza con action «start»"]);
        // Con condición, y uno donde no hay nada.
        d.debug(
            json!({"action": "start", "breakpoints": ["src/main.cpp:13 if n == 4", "src/main.cpp:999"]}),
            &["Parado en un punto de parada en src/main.cpp:13, en media", "→    13          total += n;", "capacity 3 = {1, 2, 4}", "n = 4\n", "total = 3", "Pila: 0 media src/main.cpp:13 ← 1 main src/main.cpp:22", "Ha escrito:\ncon entorno", "No se ha podido poner: main.cpp:999"],
        );
        let r = d.debug(json!({"action": "eval", "expr": ["total", "nada", "v.size() * 2", "info frame"]}), &["total = 3", "nada: No symbol", "v.size() * 2 = 6", "info frame:\nStack level 0"]);
        assert!(!r.contains('$'), "{r}");
        // Lo mismo no se vuelve a contar.
        let r = d.debug(json!({"action": "next", "times": 2}), &["Parado tras el paso en src/main.cpp:15", "total = 7"]);
        assert!(!r.contains("999") && !r.contains("con entorno") && !r.contains("__for_"), "{r}");
        d.debug(json!({"action": "step_out"}), &["src/main.cpp:22, en main", "p = {x = 3, y = 4}"]);
        d.debug(json!({"action": "eval", "expr": ["p.x = 9"], "frame": 0}), &["p.x = 9 → 9"]);
        d.debug(json!({"action": "eval", "expr": ["p"], "frame": 7}), &["ERROR no hay marco 7"]);
        d.debug(json!({"action": "continue"}), &["ha acabado con el código 9", "Ha escrito:\n2"]);
        d.debug(json!({"action": "continue"}), &["ERROR El programa ya ha acabado"]);
        // Apuntar valores sin pararse, y cambiar los puntos a mitad.
        // (Lo que escribe el programa llega por otro lado: puede ir entre medias.)
        let r = d.debug(json!({"action": "start", "breakpoints": ["src/main.cpp:13 log n={n} total={total}"]}), &["ha acabado con el código 3"]);
        assert_eq!(r.lines().filter(|l| l.starts_with("n=")).collect::<Vec<_>>(), ["n=1 total=0", "n=2 total=1", "n=4 total=3"], "{r}");
        d.debug(json!({"action": "start", "breakpoints": ["main", "src/main.cpp:28"]}), &["src/main.cpp:19, en main", "main.cpp:28 está en la 29"]);
        d.debug(json!({"action": "continue", "breakpoints": ["media"]}), &["src/main.cpp:11, en media"]);
        d.debug(json!({"action": "continue", "breakpoints": []}), &["ha acabado con el código 3"]);
        // El del usuario también vale, y se dice de quién es.
        let main_cpp = d.dir.join("src/main.cpp");
        d.app.debug.breakpoints.insert(main_cpp, [(14, Default::default())].into());
        d.debug(json!({"action": "start"}), &["en un punto de parada del usuario en src/main.cpp:15"]);
        d.app.debug.breakpoints.clear();
        // Donde se rompe, se para solo.
        d.debug(json!({"action": "start", "args": ["x"]}), &["Parado por la señal SIGSEGV, Segmentation fault en src/main.cpp:26, en main", "nada = 0x0"]);
        d.debug(json!({"action": "start", "args": ["t"]}), &["Parado por la señal SIGABRT, Aborted en src/main.cpp:25, en main, al llamar a ", "what():  adrede"]);
        d.debug(json!({"action": "stop"}), &["Parado."]);
        d.debug(json!({"action": "eval", "expr": ["1"]}), &["ERROR No estás depurando nada"]);
        d.debug(json!({"action": "start", "program": "bin/nohay"}), &["ERROR No existe"]);
        d.debug(json!({"action": "start", "program": "../../bin/ls"}), &["ERROR", "fuera del proyecto"]);
        d.debug(json!({"action": "start", "breakpoints": ["src/nada.cpp:1"]}), &["ERROR src/nada.cpp"]);
        // Uno que no se para, y pausarlo.
        d.put(&[("src/main.cpp", "#include <unistd.h>\nint main() {\n    int vueltas = 0;\n    for (;;) { vueltas++; usleep(1000); }\n}\n")]);
        d.debug(json!({"action": "start", "seconds": 1}), &["Sigue en marcha, sin pararse"]);
        d.debug(json!({"action": "next"}), &["ERROR El programa está en marcha"]);
        d.debug(json!({"action": "pause"}), &["Parado al pedírselo en src/main.cpp:4", "vueltas = "]);
        // No compila.
        d.put(&[("src/main.cpp", "int main() { return nada; }\n")]);
        d.debug(json!({"action": "start"}), &["ERROR Antes hay que compilarlo, y no compila", "was not declared in this scope"]);
        // Con el usuario depurando, no se le quita.
        d.put(&[("src/main.cpp", "#include <unistd.h>\nint main() { sleep(60); }\n")]);
        assert!(crate::sys::shell("make bin/cuentas").current_dir(&d.dir).output().unwrap().status.success());
        let ctx = d.ctx.clone();
        d.app.start_debug("bin/cuentas".into(), &ctx);
        d.debug(json!({"action": "start"}), &["ERROR El usuario está depurando algo"]);
        d.debug(json!({"action": "stop"}), &["ERROR No estás depurando nada"]);
        d.app.stop_debug();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_depura_ada_y_rust() {
        let have = crate::sys::have;
        if crate::debug::gdb().is_none() || !have("git") {
            return;
        }
        if have("gprbuild") && have("gnatls") {
            let gpr = "project Hola is\n   for Source_Dirs use (\"src\");\n   for Object_Dir use \"obj\";\n   for Exec_Dir use \"bin\";\n   for Main use (\"hola.adb\");\n   package Compiler is\n      for Default_Switches (\"Ada\") use (\"-g\");\n   end Compiler;\nend Hola;\n";
            let main = "with Ada.Text_IO; use Ada.Text_IO;\n\nprocedure Hola is\n   type Notas is array (Positive range <>) of Integer;\n\n   Lista : constant Notas := (3, 5, 9);\n\n   function Suma (N : Notas) return Integer is\n      Total : Integer := 0;\n   begin\n      for I in N'First .. N'Last + 1 loop\n         Total := Total + N (I);\n      end loop;\n      return Total;\n   end Suma;\nbegin\n   Put_Line (\"empieza\");\n   Put_Line (Integer'Image (Suma (Lista)));\nend Hola;\n";
            let Some(mut d) = Desk::project("depura-ada", &[("hola.gpr", gpr), ("src/hola.adb", main)]) else { return };
            d.debug(json!({"action": "start", "breakpoints": ["src/hola.adb:12 if i = 2"]}), &["src/hola.adb:12, en hola.suma", "n = (3, 5, 9)", "i = 2"]);
            d.debug(json!({"action": "eval", "expr": ["n'last", "total + 1"]}), &["n'last = 3", "total + 1 = 1"]);
            // Las excepciones sin recoger, desde gdb 16.
            let r = d.debug(json!({"action": "continue", "breakpoints": []}), &["index check failed"]);
            if !r.contains("ha acabado") {
                d.debug(json!({"action": "eval", "expr": ["i"]}), &["i = 4"]);
                assert!(r.contains("Parado por una excepción que nadie recoge (CONSTRAINT_ERROR: hola.adb:12 index check failed) en src/hola.adb:12, en hola.suma.\n"), "{r}");
            }
        }
        if have("cargo") {
            let main = "struct Nota {\n    titulo: String,\n    valores: Vec<u32>,\n}\n\nfn media(v: &[u32]) -> u32 {\n    let total: u32 = v.iter().sum();\n    total / v.len() as u32\n}\n\nfn main() {\n    let n = Nota { titulo: \"Álgebra\".into(), valores: vec![5, 7, 9] };\n    println!(\"{} {}\", n.titulo, media(&n.valores));\n    println!(\"{}\", media(&[]));\n}\n";
            let Some(mut d) = Desk::project("depura-rust", &[("Cargo.toml", "[package]\nname = \"notas\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n"), ("src/main.rs", main)]) else { return };
            d.debug(json!({"action": "start", "breakpoints": ["src/main.rs:13"]}), &["src/main.rs:13, en notas::main", "\"Álgebra\""]);
            if have("rust-gdb") {
                d.debug(json!({"action": "eval", "expr": ["n.valores"]}), &["n.valores = Vec(size=3) = {5, 7, 9}"]);
            }
            d.debug(json!({"action": "continue"}), &["Parado por un panic (lo que dice, abajo) en src/main.rs:8, en notas::media", "Álgebra 7", "attempt to divide by zero"]);
            d.debug(json!({"action": "continue"}), &["ha acabado"]);
        }
    }

    /// Con debugpy (donde no esté, `PATH=<un venv que lo tenga>/bin:$PATH cargo test …`).
    #[cfg(target_os = "linux")]
    #[test]
    fn el_agente_depura_python() {
        let main = "class Alumno:\n    def __init__(self, nombre, notas):\n        self.nombre = nombre\n        self.notas = notas\n\n\ndef media(notas):\n    total = 0\n    for n in notas:\n        total += n\n    return total / len(notas)\n\n\nprint(\"empieza\")\nana = Alumno(\"Ana\", [5, 7, 9])\nprint(media(ana.notas))\ntry:\n    int(\"x\")\nexcept ValueError:\n    print(\"recogida\")\nprint(media([]))\n";
        let Some(mut d) = Desk::project("depura-py", &[("main.py", main)]) else { return };
        if !crate::pyenv::of(&d.dir, &d.dir).has("debugpy") {
            d.debug(json!({"action": "start"}), &["ERROR Para depurar Python hace falta debugpy"]);
            return;
        }
        let r = d.debug(json!({"action": "start", "breakpoints": ["main.py:10 if n == 7"]}), &["Parado en un punto de parada en main.py:10, en media", "n = 7\nnotas = [5, 7, 9]\ntotal = 5", "0 media main.py:10 ← 1 <module> main.py:16", "Ha escrito:\nempieza"]);
        assert!(!r.contains("ana = "), "{r}");
        d.debug(json!({"action": "eval", "expr": ["total", "nada", "sum(notas)", "total = 100"]}), &["total = 5\nnada: NameError: name 'nada' is not defined\nsum(notas) = 21\ntotal = 100 → hecho"]);
        d.debug(json!({"action": "next", "times": 2}), &["Parado tras el paso en main.py:10", "total = 107"]);
        d.debug(json!({"action": "step_out"}), &["main.py:16, en <module>"]);
        d.debug(json!({"action": "eval", "expr": ["ana.notas"]}), &["ana.notas = [5, 7, 9]"]);
        // La que alguien recoge no lo para; la que no, sí.
        d.debug(json!({"action": "continue"}), &["Parado por una excepción: ZeroDivisionError: division by zero en main.py:11, en media", "notas = []", "recogida"]);
        d.debug(json!({"action": "start", "breakpoints": ["main.py:10 log n={n} total={total}"], "exceptions": true}), &["ValueError", "main.py:18", "n=5 total=0\nn=7 total=5"]);
        d.debug(json!({"action": "stop"}), &["Parado."]);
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
        let Some(file) = app.edmcp.file(true, true, &ctx) else { return };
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
            h.join().unwrap().map(|a| a.text)
        };
        let r = ask(&mut app, json!({})).unwrap();
        assert!(r.contains("1 bien, 1 mal") && r.contains("Fallan: mala"), "{r}");
        let r = ask(&mut app, json!({"path": "src/lib.rs", "name": "buena"})).unwrap();
        assert!(r.contains("Han pasado todas") && r.contains("1 bien, 0 mal"), "{r}");
        assert!(ask(&mut app, json!({"name": "otra"})).is_err());
        // Con la orden del proyecto, aunque no se reconozca ninguna prueba.
        std::fs::create_dir_all(dir.join(".cid")).unwrap();
        std::fs::write(dir.join(".cid/proyecto.toml"), "comprobar = \"echo 3 passed\"\n").unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        let r = ask(&mut app, json!({})).unwrap();
        assert!(r.contains("ha acabado bien") && r.contains("3 bien, 0 mal"), "{r}");
        std::fs::write(dir.join(".cid/proyecto.toml"), "comprobar = \"echo roto && exit 3\"\n").unwrap();
        let r = ask(&mut app, json!({})).unwrap();
        assert!(r.contains("con error (3)") && r.contains("roto"), "{r}");
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
