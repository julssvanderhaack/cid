//! El depurador para el agente: una sola herramienta (`debug`, en `edmcp.rs`)
//! que compila el programa del proyecto, lo arranca con sus puntos de parada y
//! lo lleva paso a paso. Cada vez contesta dónde se ha parado, el código de
//! alrededor, las variables, la pila y lo que ha escrito el programa: así no
//! llena el código de `printf` para averiguarlo.
//!
//! Va en la pestaña «Depurar» del usuario (`debug.rs`), que puede mirarlo y
//! seguir él. Los puntos del agente son suyos: no salen en el margen ni se
//! guardan; los del usuario también valen.

use crate::app::App;
use crate::check::Proc;
use crate::debug::{DapKind, DebugCfg, Frame, Session, State};
use crate::drive::Stage;
use crate::job::{self, Job};
use crate::target::{self, Kind, Target};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// El número que lleva la petición de los avisos de excepciones.
pub const THROWN: i64 = -1;
/// El de un punto de parada que es del usuario.
const USER: usize = usize::MAX;
/// Lo que tarda como mucho en contestar qué hay donde se ha parado.
const LOOK: Duration = Duration::from_secs(8);

/// Dónde parar, o dónde apuntar un valor sin pararse.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    /// Sin fichero, es una función.
    path: Option<PathBuf>,
    /// Desde 1.
    line: usize,
    func: String,
    cond: String,
    log: String,
    /// Lo pone Cid, para pararse donde se rompe: si no vale, no se dice.
    auto: bool,
    /// El depurador lo ha encontrado en el programa, y en qué línea lo ha puesto.
    ok: bool,
    at: usize,
    /// Ya se ha dicho que no vale.
    told: bool,
}

impl Point {
    fn json(&self) -> Value {
        let mut v = if self.path.is_some() { json!({"line": self.line}) } else { json!({"name": self.func}) };
        if !self.cond.is_empty() {
            v["condition"] = self.cond.clone().into();
        }
        if !self.log.is_empty() {
            v["logMessage"] = self.log.clone().into();
        }
        v
    }

    fn name(&self) -> String {
        match &self.path {
            Some(p) => format!("{}:{}", p.file_name().unwrap_or_default().to_string_lossy(), self.line),
            None => self.func.clone(),
        }
    }
}

/// «src/a.c:42», «src/a.c:42 if n > 3», «src/a.c:42 log n={n}» o «media»: el
/// sitio (con su fichero tal como está escrito), la condición y lo que apunta.
fn parse(text: &str) -> Result<(String, Point), String> {
    let (head, log) = text.split_once(" log ").map_or((text, ""), |(a, b)| (a, b.trim()));
    let (at, cond) = head.split_once(" if ").map_or((head, ""), |(a, b)| (a, b.trim()));
    let at = at.trim();
    let mut p = Point { cond: cond.into(), log: log.into(), ..Default::default() };
    let file = at.rsplit_once(':').and_then(|(f, l)| Some((f.trim(), l.trim().parse::<usize>().ok()?)));
    match file {
        Some((f, line)) if line > 0 && !f.is_empty() => {
            p.line = line;
            Ok((f.to_string(), p))
        }
        _ if at.is_empty() || file.is_some() => Err(format!("no se entiende el punto de parada «{text}»: ponlo como «src/a.c:42»")),
        _ if !log.is_empty() => Err(format!("«{text}»: para apuntar valores di la línea, como «src/a.c:42 log n={{n}}»")),
        _ => {
            p.func = at.into();
            Ok((String::new(), p))
        }
    }
}

/// Lo del agente en su sesión.
#[derive(Default)]
pub struct Own {
    points: Vec<Point>,
    /// Parar también en las excepciones que alguien recoge.
    thrown: bool,
    /// Cuáles iban en cada petición, por orden.
    sent: Vec<Vec<usize>>,
    /// El número que le da el depurador a cada uno.
    ids: HashMap<i64, usize>,
    /// Y los de las excepciones.
    raised: Vec<i64>,
    /// Los que han hecho que se pare.
    hit: Vec<i64>,
    /// Lo que cuenta el adaptador de la parada (qué excepción, en Python).
    detail: String,
    asked: i64,
    answers: HashMap<i64, Result<String, String>>,
    /// Hasta dónde se le ha contado lo que escribe el programa.
    told: usize,
    /// La última pila que se le ha contado.
    stack: String,
}

impl Own {
    pub fn files(&self) -> BTreeSet<PathBuf> {
        self.points.iter().filter_map(|p| p.path.clone()).collect()
    }

    fn send(&mut self, which: impl Fn(&Point) -> bool) -> (Vec<Value>, i64) {
        let at: Vec<usize> = (0..self.points.len()).filter(|i| which(&self.points[*i])).collect();
        let list = at.iter().map(|i| self.points[*i].json()).collect();
        self.sent.push(at);
        (list, self.sent.len() as i64)
    }

    /// Los de un fichero, y el número con el que hay que mandarlos.
    pub fn points_in(&mut self, path: &Path) -> (Vec<Value>, i64) {
        self.send(|p| p.path.as_deref() == Some(path))
    }

    /// Los que son funciones, si hay.
    pub fn functions(&mut self) -> Option<(Value, i64)> {
        self.points.iter().any(|p| p.path.is_none()).then(|| {
            let (list, tag) = self.send(|p| p.path.is_none());
            (json!({ "breakpoints": list }), tag)
        })
    }

    /// De los avisos que sabe dar, los que interesan: lo que no recoge nadie.
    pub fn filters(&self, have: &[String]) -> Vec<String> {
        let want = |f: &str| matches!(f, "unhandled" | "uncaught") || (self.thrown && matches!(f, "exception" | "throw" | "raised" | "all" | "cpp_throw"));
        have.iter().filter(|f| want(f)).cloned().collect()
    }

    /// Lo que contesta el depurador al mandarle los puntos.
    pub fn placed(&mut self, body: &Value, tag: i64) {
        let list = body["breakpoints"].as_array().cloned().unwrap_or_default();
        if tag == THROWN {
            self.raised = list.iter().filter_map(|b| b["id"].as_i64()).collect();
            return;
        }
        let Some(at) = usize::try_from(tag - 1).ok().and_then(|i| self.sent.get(i)).cloned() else { return };
        for (k, b) in list.iter().enumerate() {
            // Los de detrás son los del usuario.
            let i = at.get(k).copied().unwrap_or(USER);
            if let Some(id) = b["id"].as_i64() {
                self.ids.insert(id, i);
            }
            self.found(b, Some(i));
        }
    }

    /// Si el depurador ha encontrado ese punto en el programa.
    pub fn found(&mut self, b: &Value, which: Option<usize>) {
        let i = which.or_else(|| self.ids.get(&b["id"].as_i64()?).copied());
        if let Some(p) = i.and_then(|i| self.points.get_mut(i)) {
            if b["verified"] == true {
                p.ok = true;
                p.at = b["line"].as_u64().unwrap_or(0) as usize;
            }
        }
    }

    pub fn stopped(&mut self, body: &Value) {
        self.hit = body["hitBreakpointIds"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        let text = |k: &str| body[k].as_str().map(str::trim).filter(|t| !t.is_empty());
        // En debugpy, «ZeroDivisionError» y «division by zero».
        let mut v: Vec<&str> = [text("text"), text("description")].into_iter().flatten().collect();
        v.dedup();
        self.detail = v.join(": ");
    }

    pub fn answered(&mut self, tag: i64, v: &Value) {
        // De un error de Python, la última línea: lo demás es de debugpy.
        let short = |m: &str| if m.starts_with("Traceback") { m.lines().last().unwrap_or(m).to_string() } else { m.to_string() };
        let r = if v["success"] == false {
            Err(short(v["message"].as_str().unwrap_or("error").trim()))
        } else {
            Ok(v["body"]["result"].as_str().unwrap_or("").trim().to_string())
        };
        self.answers.insert(tag, r);
    }
}

impl Session {
    /// Le pregunta algo al depurador en ese marco; la respuesta llega a `answers`.
    fn ask(&mut self, expr: &str, frame: usize) -> i64 {
        // En lldb-dap, «repl» podría tomar un nombre de variable por una orden.
        let context = if self.cfg.kind == DapKind::Lldb { "watch" } else { "repl" };
        let mut args = json!({"expression": expr, "context": context});
        if let Some(f) = self.frames.get(frame) {
            args["frameId"] = f.id.into();
        }
        let Some(a) = &mut self.agent else { return 0 };
        a.asked += 1;
        let n = a.asked;
        self.send("evaluate", args, n);
        n
    }

    fn answer(&self, id: i64) -> Option<&Result<String, String>> {
        self.agent.as_ref()?.answers.get(&id)
    }
}

/// Si es una orden de gdb de las que miran, y no una expresión: `x/4xw p` sí;
/// `x`, `x + 1` o `p->x`, no.
fn is_order(e: &str) -> bool {
    const ORDERS: &[&str] = &["info", "i", "x", "p", "print", "ptype", "whatis", "list", "l", "watch", "rwatch", "awatch", "disassemble"];
    let w = e.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
    let rest = &e[w.len()..];
    let arg = rest.trim_start();
    if matches!(w, "bt" | "backtrace" | "where") {
        return arg.is_empty() || arg.starts_with(|c: char| c.is_alphanumeric() || c == '-');
    }
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '(' | '"' | '\'');
    let taken = arg.starts_with(word) || (arg.starts_with(['*', '&']) && !arg[1..].starts_with(char::is_whitespace));
    ORDERS.contains(&w) && ((rest.starts_with('/') && arg[1..].starts_with(char::is_alphanumeric)) || (rest.starts_with(char::is_whitespace) && taken))
}

/// Lo que se le manda a gdb para una expresión.
fn gdb_order(e: &str) -> String {
    if is_order(e) {
        e.to_string()
    } else {
        format!("print -elements 200 -- {e}")
    }
}

/// «SIGSEGV, Segmentation fault», de lo que dice `info program`.
fn signal(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.trim().strip_prefix("It stopped with signal ")).map(|s| s.trim_end_matches('.'))
}

/// «CONSTRAINT_ERROR», de «(ada.exceptions.exception_id) 0x5555 <constraint_error>»
/// (las de una biblioteca, `<ada__io_exceptions__data_error>`).
fn ada_name(text: &str) -> Option<String> {
    let name = text.rsplit_once('<')?.1.split_once('>')?.0;
    Some(name.replace("__", ".").to_uppercase())
}

/// Sin el «$3 = » de gdb.
fn plain(r: &str) -> &str {
    r.strip_prefix('$').and_then(|r| r.split_once(" = ")).filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit())).map_or(r, |x| x.1)
}

fn cut(l: &str, n: usize) -> String {
    if l.chars().count() > n {
        l.chars().take(n).collect::<String>() + "…"
    } else {
        l.to_string()
    }
}

/// Un texto o una lista de textos.
fn words(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        v => v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect(),
    }
}

/// Qué hay que depurar: lo que ejecuta el proyecto o el programa que se diga.
fn choose(cmd: Option<(String, PathBuf)>, program: Option<String>, args: Option<Vec<String>>, root: &Path) -> Result<Target, String> {
    // De paso, qué gdb vale: luego se sabe al momento.
    crate::debug::gdb();
    let own = cmd.and_then(|(c, d)| target::find(&c, &d));
    let mut t = match program {
        Some(p) => {
            let path = root.join(&p);
            let near = own.as_ref().and_then(|t| t.program.parent()).is_some_and(|d| path.starts_with(d));
            if (!path.starts_with(root) && !near) || path.components().any(|c| c.as_os_str() == "..") {
                return Err(format!("{p} está fuera del proyecto"));
            }
            let kind = match path.extension().and_then(|e| e.to_str()) {
                Some("py") => Kind::Python,
                Some("js" | "mjs" | "cjs") => Kind::Node,
                Some("sh" | "bash") => Kind::Shell,
                _ => Kind::Native,
            };
            // Se compila igual que el del proyecto (el de las pruebas sale de ahí).
            let build = own.filter(|_| kind == Kind::Native).and_then(|t| t.build);
            Target { build, dir: root.into(), program: path, args: vec![], kind }
        }
        None => own.ok_or("No se sabe qué programa hay que depurar: di cuál en `program` (el ejecutable, relativo a la carpeta del proyecto)")?,
    };
    if let Some(a) = args {
        t.args = a;
    }
    if t.kind == Kind::Shell {
        return Err("Es un guion de la shell y no tiene depurador: para seguirlo línea a línea, lánzalo con «bash -x»".into());
    }
    Ok(t)
}

/// Lo que se está haciendo de lo que ha pedido el agente.
pub struct Debugging {
    phase: Phase,
    points: Vec<Point>,
    thrown: bool,
    hidden: bool,
    wait: Duration,
    /// Lo que hay que decir delante.
    note: String,
}

enum Phase {
    Find(Job<Result<Target, String>>),
    Build(Proc, Target),
    Screen(Job<Result<Stage, String>>, Target),
    /// Hasta que se pare o acabe, repitiendo la orden si se ha pedido.
    Wait {
        until: Instant,
        cmd: &'static str,
        left: u32,
    },
    /// Preguntando qué hay donde se ha parado.
    Look {
        ids: Vec<(Ask, i64)>,
        until: Instant,
    },
    Eval {
        ids: Vec<(String, i64)>,
        until: Instant,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Vars,
    /// Qué señal.
    Signal,
    /// Qué excepción de Ada, y lo que dice.
    Raised,
    Message,
}

impl App {
    /// La herramienta `debug`: lo que se puede contestar ya, o lo que hay que ir haciendo.
    pub fn debug_tool(&mut self, a: &Value, ctx: &egui::Context) -> Result<Result<String, Debugging>, String> {
        let action = a["action"].as_str().unwrap_or("start");
        let points = match &a["breakpoints"] {
            Value::Null => None,
            v => Some(words(v).iter().map(|p| self.debug_point(p)).collect::<Result<Vec<_>, _>>()?),
        };
        let wait = Duration::from_secs(a["seconds"].as_u64().unwrap_or(20).clamp(1, 120));
        let doing = |phase| Debugging { phase, points: vec![], thrown: false, hidden: false, wait, note: String::new() };
        if action == "start" {
            if !self.trusted() {
                return Err("El usuario no ha dado confianza a esta carpeta: no se ejecuta nada de ella".into());
            }
            if self.debug.session.as_ref().is_some_and(|s| s.agent.is_none() && s.state != State::Ended) {
                return Err("El usuario está depurando algo: espera a que acabe".into());
            }
            self.stop_debug();
            let (root, cmd) = (self.root.clone(), self.run_project_cmd());
            let program = a["program"].as_str().filter(|p| !p.trim().is_empty()).map(str::to_string);
            let args = (!a["args"].is_null()).then(|| words(&a["args"]));
            let job = Job::start("qué se depura", ctx, move |_| choose(cmd, program, args, &root));
            return Ok(Err(Debugging {
                points: points.unwrap_or_default(),
                thrown: a["exceptions"] == true,
                hidden: a["hidden"] == true,
                ..doing(Phase::Find(job))
            }));
        }
        let Some(state) = self.debug.session.as_ref().filter(|s| s.agent.is_some()).map(|s| s.state) else {
            return Err("No estás depurando nada: empieza con action «start»".into());
        };
        if action == "stop" {
            self.stop_debug();
            return Ok(Ok("Parado.".into()));
        }
        if state == State::Ended {
            return Err("El programa ya ha acabado: empieza otra vez con action «start»".into());
        }
        if let Some(p) = points {
            self.debug_points(p);
        }
        let until = Instant::now() + wait;
        let times = a["times"].as_u64().unwrap_or(1).clamp(1, 1000) as u32;
        let cmd = match action {
            // Ya estaba en marcha: solo se espera.
            "continue" if state != State::Stopped => return Ok(Err(doing(Phase::Wait { until, cmd: "", left: 1 }))),
            "pause" => {
                self.debug_cmd("pause");
                return Ok(Err(doing(Phase::Wait { until, cmd: "", left: 1 })));
            }
            _ if state != State::Stopped => return Err("El programa está en marcha: espera a que se pare con «continue» o páralo con «pause»".into()),
            "continue" => "continue",
            "next" => "next",
            "step_in" => "stepIn",
            "step_out" => "stepOut",
            "eval" => {
                let list = words(&a["expr"]);
                if list.iter().all(|e| e.trim().is_empty()) {
                    return Err("falta «expr»".into());
                }
                let Some(s) = &mut self.debug.session else { return Err("el depurador se ha cerrado".into()) };
                let frame = a["frame"].as_u64().map_or(s.frame_sel, |f| f as usize);
                if frame >= s.frames.len() {
                    return Err(format!("no hay marco {frame} en la pila"));
                }
                let one = |s: &mut Session, e: &String| {
                    let e = e.trim().to_string();
                    let id = s.ask(&if s.gdb { gdb_order(&e) } else { e.clone() }, frame);
                    (e, id)
                };
                let ids = list.iter().filter(|e| !e.trim().is_empty()).take(30).map(|e| one(s, e)).collect();
                return Ok(Err(doing(Phase::Eval { ids, until })));
            }
            _ => return Err(format!("no existe la acción «{action}»")),
        };
        self.debug_cmd(cmd);
        Ok(Err(doing(Phase::Wait { until, cmd, left: times })))
    }

    fn debug_point(&self, text: &str) -> Result<Point, String> {
        let (file, mut p) = parse(text)?;
        if !file.is_empty() {
            p.path = Some(self.mcp_path(&json!({ "path": file }))?);
        } else if self.root.join(&p.func).is_file() {
            return Err(format!("falta la línea: «{}:42»", p.func));
        }
        Ok(p)
    }

    /// Cambia los puntos del agente por estos, con el programa ya en marcha.
    fn debug_points(&mut self, new: Vec<Point>) {
        let user = self.debug.breakpoints.clone();
        let Some(s) = &mut self.debug.session else { return };
        let Some(a) = &mut s.agent else { return };
        let mut files = a.files();
        let funcs = a.points.iter().any(|p| p.path.is_none());
        a.points.retain(|p| p.auto);
        a.points.extend(new);
        (a.sent, a.ids) = Default::default();
        files.extend(a.files());
        let list = a.functions().or_else(|| funcs.then(|| (json!({"breakpoints": []}), 0)));
        for f in files {
            s.set_breakpoints(&f, &user.get(&f).cloned().unwrap_or_default());
        }
        if let Some((list, tag)) = list {
            s.send("setFunctionBreakpoints", list, tag);
        }
    }

    /// Un paso más: lo que hay que contestar, o nada todavía.
    pub fn debug_tool_step(&mut self, d: &mut Debugging, late: bool, ctx: &egui::Context) -> Option<Result<String, String>> {
        ctx.request_repaint_after(Duration::from_millis(20));
        let now = Instant::now();
        match &mut d.phase {
            Phase::Find(j) => {
                let t = match job::flat(j.poll()?) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e)),
                };
                let Some(build) = t.build.clone() else { return self.debug_go(d, t, ctx) };
                match Proc::spawn(&build, &t.dir, ctx) {
                    Ok(p) => d.phase = Phase::Build(p, t),
                    Err(e) => return Some(Err(e)),
                }
                None
            }
            Phase::Build(p, t) => {
                let code = p.poll()?;
                if code != Some(0) {
                    return Some(Err(format!("Antes hay que compilarlo, y no compila:\n{}", crate::aiact::tail(&p.text(), 80))));
                }
                let t = t.clone();
                self.debug_go(d, t, ctx)
            }
            Phase::Screen(j, t) => {
                let (stage, t) = (job::flat::<_, String>(j.poll()?), t.clone());
                match stage {
                    Ok(s) => self.runner.stage = s,
                    Err(_) => {
                        d.hidden = false;
                        d.note = "(La pantalla aparte no arranca: el programa sale en la del usuario.) ".into();
                    }
                }
                self.debug_go(d, t, ctx)
            }
            Phase::Wait { until, cmd, left } => {
                let (until, cmd) = (*until, *cmd);
                let Some(s) = self.debug.session.as_mut().filter(|s| s.agent.is_some()) else { return Some(Err("El usuario ha cerrado el depurador".into())) };
                match s.state {
                    State::Ended => {}
                    State::Stopped if !s.busy() => {
                        // Otra vez lo mismo, si se ha parado por eso y no por otra cosa.
                        let same = if cmd == "continue" { s.reason.contains("breakpoint") } else { s.reason == "step" };
                        if *left > 1 && same && now < until {
                            *left -= 1;
                            self.debug_cmd(cmd);
                            return None;
                        }
                        let ids = look(s);
                        d.phase = Phase::Look { ids, until: now + LOOK };
                        return None;
                    }
                    _ if now < until && !late => return None,
                    _ => {}
                }
                Some(self.debug_told(&d.note, &[]))
            }
            Phase::Look { ids, until } => {
                let Some(s) = self.debug.session.as_ref().filter(|s| s.agent.is_some()) else { return Some(Err("El usuario ha cerrado el depurador".into())) };
                if s.state == State::Stopped && now < *until && !late && ids.iter().any(|(_, id)| s.answer(*id).is_none()) {
                    return None;
                }
                let said: Vec<(Ask, String)> = ids.iter().filter_map(|(k, id)| Some((*k, s.answer(*id)?.clone().ok()?))).collect();
                Some(self.debug_told(&d.note, &said))
            }
            Phase::Eval { ids, until } => {
                let Some(s) = self.debug.session.as_mut().filter(|s| s.agent.is_some()) else { return Some(Err("El usuario ha cerrado el depurador".into())) };
                let left = ids.iter().any(|(_, id)| s.answer(*id).is_none());
                if left && now < *until && !late && s.state != State::Ended {
                    return None;
                }
                let one = |(e, id): &(String, i64)| match s.answer(*id) {
                    Some(Ok(r)) if (s.gdb && is_order(e)) || r.contains('\n') => format!("{e}:\n{}", cut(plain(r), 4000)),
                    // (`p.x = 9` ya lleva el suyo)
                    Some(Ok(r)) if e.contains(" = ") || e.contains(":=") => format!("{e} → {}", if r.is_empty() { "hecho" } else { plain(r) }),
                    Some(Ok(r)) => format!("{e} = {}", cut(plain(r), 4000)),
                    Some(Err(m)) => format!("{e}: {m}"),
                    None => format!("{e}: no ha contestado a tiempo"),
                };
                let text = ids.iter().map(one).collect::<Vec<_>>().join("\n");
                // Que el usuario lo vea en su consola, y las variables al día por si ha cambiado alguna.
                s.say(&text.lines().map(|l| format!("› {l}")).collect::<Vec<_>>().join("\n"), false);
                if let Some(id) = s.frames.get(s.frame_sel).map(|f| f.id) {
                    s.send("scopes", json!({ "frameId": id }), 0);
                }
                Some(Ok(cut(&text, 12_000)))
            }
        }
    }

    /// Ya compilado: arranca el depurador (poniendo antes la pantalla aparte, si se pide).
    fn debug_go(&mut self, d: &mut Debugging, t: Target, ctx: &egui::Context) -> Option<Result<String, String>> {
        if d.hidden && !crate::screen::can_hide() {
            d.hidden = false;
            d.note = "(Aquí no se puede tener una pantalla aparte: el programa sale en la del usuario.) ".into();
        }
        if d.hidden && !self.runner.stage.place.alive() {
            d.phase = Phase::Screen(Job::start("pantalla aparte", ctx, |_| Stage::hidden()), t);
            return None;
        }
        #[cfg(windows)]
        let t = if t.kind == Kind::Native && t.program.extension().is_none() { Target { program: t.program.with_extension("exe"), ..t } } else { t };
        if t.kind == Kind::Native && cfg!(unix) && t.program.is_file() && !crate::ready::has_debug_info(&t.program) {
            d.note.push_str("(El programa está compilado sin -g: el depurador no sabe qué línea es cada cosa.) ");
        }
        let kind = match t.kind {
            Kind::Python => DapKind::Python,
            Kind::Node => DapKind::Node,
            _ => self.native_dap(),
        };
        let mut points = std::mem::take(&mut d.points);
        if t.kind == Kind::Native && self.root.join("Cargo.toml").is_file() {
            // Por ahí pasan todos los pánicos de Rust, con la pila aún entera
            // (los dos nombres: cambió en 2025).
            points.extend(["__rustc::rust_panic", "rust_panic"].map(|f| Point { func: f.into(), auto: true, ..Default::default() }));
        }
        let own = Own { points, thrown: d.thrown, ..Default::default() };
        let name = t.program.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let cfg = DebugCfg { name, kind, program: t.program, args: t.args, cwd: t.dir, env: vec![], stop_on_entry: false };
        let place = if d.hidden { self.runner.stage.place.clone() } else { Default::default() };
        if let Err(e) = self.launch_debug(cfg, &place, Some(own), ctx) {
            return Some(Err(e));
        }
        d.phase = Phase::Wait { until: Instant::now() + d.wait, cmd: "", left: 1 };
        None
    }

    /// Lo que se le cuenta: dónde está, qué hay ahí y lo que ha escrito el programa.
    fn debug_told(&mut self, note: &str, said: &[(Ask, String)]) -> Result<String, String> {
        let root = self.root.clone();
        let Some(s) = &mut self.debug.session else { return Err("El usuario ha cerrado el depurador".into()) };
        let get = |k: Ask| said.iter().filter(|x| x.0 == k).map(|x| x.1.as_str()).collect::<Vec<_>>();
        let rel = |p: &Path| p.strip_prefix(&root).ok().map(|p| p.to_string_lossy().replace('\\', "/"));
        let ours = |f: &Frame| f.path.as_deref().and_then(rel).map(|p| format!("{p}:{}", f.line + 1));
        let mut out = String::from(note);
        match s.state {
            State::Ended if s.broken => {
                let last: Vec<&str> = s.output.iter().rev().take_while(|l| l.err).map(|l| l.text.as_str()).collect();
                return Err(format!("El depurador no ha podido:\n{}", last.into_iter().rev().collect::<Vec<_>>().join("\n")));
            }
            State::Ended => out.push_str(&s.exit.map_or("El programa ha acabado.".into(), |c| format!("El programa ha acabado con el código {c}."))),
            State::Stopped => {
                let a = s.agent.as_deref();
                let hit = a.map(|a| a.hit.as_slice()).unwrap_or_default();
                let auto = a.is_some_and(|a| hit.iter().filter_map(|i| a.points.get(*a.ids.get(i)?)).any(|p| p.auto));
                let raised = a.is_some_and(|a| hit.iter().any(|i| a.raised.contains(i)));
                let user = a.is_some_and(|a| !hit.is_empty() && hit.iter().all(|i| a.ids.get(i) == Some(&USER)));
                let detail = a.map(|a| a.detail.clone()).unwrap_or_default();
                let why = match s.reason.as_str() {
                    _ if auto => "por un panic (lo que dice, abajo)".to_string(),
                    _ if raised => {
                        let name = get(Ask::Raised).first().and_then(|t| ada_name(t));
                        let text = get(Ask::Message).first().map(|t| plain(t).trim_matches('"').to_string());
                        let what: Vec<String> = [name, text].into_iter().flatten().filter(|t| !t.is_empty()).collect();
                        format!("por una excepción que nadie recoge{}", if what.is_empty() { String::new() } else { format!(" ({})", what.join(": ")) })
                    }
                    "exception" => format!("por una excepción{}", if detail.is_empty() { String::new() } else { format!(": {detail}") }),
                    "signal" => get(Ask::Signal).first().and_then(|t| signal(t)).map_or("por una señal".into(), |r| format!("por la señal {r}")),
                    r if r.contains("breakpoint") => if user { "en un punto de parada del usuario" } else { "en un punto de parada" }.to_string(),
                    "step" => "tras el paso".into(),
                    "pause" => "al pedírselo".into(),
                    r => r.to_string(),
                };
                match s.frames.get(s.frame_sel).map(|f| (f.clone(), ours(f))) {
                    Some((f, Some(at))) => {
                        // El de fuera al que ha llamado, si es que se ha parado dentro.
                        let called = s.frame_sel.checked_sub(1).filter(|_| !auto && !raised).and_then(|i| s.frames.get(i));
                        let inside = called.map_or(String::new(), |t| format!(", al llamar a {}", t.name));
                        out.push_str(&format!("Parado {why} en {at}, en {}{inside}.\n{}", f.name, code(f.path.as_deref(), f.line)));
                    }
                    Some((f, None)) => out.push_str(&format!("Parado {why} en {}, fuera del código del proyecto.", f.name)),
                    None => out.push_str(&format!("Parado {why}, pero no se sabe dónde.")),
                }
                // (`__for_range` y demás los pone el compilador)
                let empty = |l: &str| {
                    l.trim().is_empty() || l.starts_with("__for_") || matches!(l.trim(), "No arguments." | "No locals." | "No symbol table info available.")
                };
                let mut vars: Vec<String> = get(Ask::Vars).iter().flat_map(|t| t.lines()).filter(|l| !empty(l)).map(|l| cut(l, 400)).collect();
                if !s.gdb {
                    // Las locales (las de su primer grupo: detrás van las globales).
                    let local = s.vars.iter().skip_while(|v| v.depth == 0).take_while(|v| v.depth > 0);
                    vars = local.filter(|v| v.depth == 1 && !v.name.contains(' ')).map(|v| cut(&format!("{} = {}", v.name, v.value), 400)).collect();
                }
                if !vars.is_empty() {
                    out.push_str(&format!("\nVariables:\n{}", vars[..vars.len().min(60)].join("\n")));
                }
                let stack = stack(&s.frames, &ours);
                if let Some(a) = s.agent.as_mut().filter(|a| a.stack != stack) {
                    if s.frames.len() > 1 {
                        out.push_str(&format!("\nPila: {stack}"));
                    }
                    a.stack = stack;
                }
            }
            _ => out.push_str("Sigue en marcha, sin pararse (espera más con «continue» o páralo con «pause»)."),
        }
        // Lo que ha escrito desde la última vez (la última línea puede estar a medias).
        let end = s.dropped + s.output.len();
        let from = s.agent.as_ref().map_or(0, |a| a.told).saturating_sub(s.dropped);
        let new: Vec<String> = s.output.iter().skip(from).filter(|l| l.program).map(|l| cut(&l.text, 1000)).collect();
        if new.iter().any(|l| !l.trim().is_empty()) {
            out.push_str(&format!("\nHa escrito:\n{}", crate::aiact::tail(&new, 80)));
        }
        let partial = s.partial;
        if let Some(a) = &mut s.agent {
            a.told = end - partial as usize;
            let (mut lost, mut moved) = (vec![], vec![]);
            for p in a.points.iter_mut().filter(|p| !p.auto && !p.told) {
                p.told = true;
                if !p.ok {
                    lost.push(p.name());
                } else if p.path.is_some() && p.at > 0 && p.at != p.line {
                    moved.push(format!("{} está en la {}", p.name(), p.at));
                }
            }
            if !moved.is_empty() {
                out.push_str(&format!("\nPuestos en otra línea, donde sí hay código: {}.", moved.join(", ")));
            }
            if !lost.is_empty() {
                out.push_str(&format!("\nNo se ha podido poner: {} (ahí no hay código del programa, o no lleva -g).", lost.join(", ")));
            }
        }
        Ok(out)
    }
}

/// Lo que hay que preguntarle a gdb de donde se ha parado. A los demás, nada:
/// las variables ya las han mandado.
fn look(s: &mut Session) -> Vec<(Ask, i64)> {
    if !s.gdb || s.frames.is_empty() {
        return vec![];
    }
    let at = s.frame_sel;
    let mut v = vec![];
    if s.reason == "signal" {
        v.push((Ask::Signal, s.ask("info program", 0)));
    }
    if let Some(i) = s.frames.iter().take(6).position(|f| f.name.contains("__gnat_notify_unhandled_exception")) {
        v.push((Ask::Raised, s.ask("print excep.id", i)));
        v.push((Ask::Message, s.ask("print excep.msg(1 .. excep.msg_length)", i)));
    }
    for what in ["info args", "info locals"] {
        v.push((Ask::Vars, s.ask(&format!("with print elements 60 -- {what}"), at)));
    }
    v
}

/// Unas líneas de alrededor, con la de ahora señalada (`line`, desde 0).
fn code(path: Option<&Path>, line: usize) -> String {
    let text = path.and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let from = line.saturating_sub(3);
    let one = |(i, l): (usize, &str)| format!("{} {:>5}  {}", if i == line { "→" } else { " " }, i + 1, cut(l, 200));
    text.lines().enumerate().skip(from).take(line + 3 - from).map(one).collect::<Vec<_>>().join("\n")
}

/// La pila en una línea: los marcos del proyecto con su número y su sitio.
fn stack(frames: &[Frame], ours: &impl Fn(&Frame) -> Option<String>) -> String {
    let mut out: Vec<String> = vec![];
    for (i, f) in frames.iter().enumerate().take(40) {
        match ours(f) {
            Some(at) => out.push(format!("{i} {} {at}", f.name)),
            None if i == 0 => out.push(format!("0 {}", f.name)),
            None if out.last().is_none_or(|l| l != "…") => out.push("…".into()),
            None => {}
        }
    }
    out.join(" ← ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_puntos_de_parada() {
        let p = |t: &str| parse(t).map(|(f, p)| (f, p.line, p.func, p.cond, p.log));
        let s = |t: &str| t.to_string();
        assert_eq!(p("src/a.c:42"), Ok((s("src/a.c"), 42, s(""), s(""), s(""))));
        assert_eq!(p("src/a.c:42 if n > 3 && b"), Ok((s("src/a.c"), 42, s(""), s("n > 3 && b"), s(""))));
        assert_eq!(p("a b.c:7 log n={n} si"), Ok((s("a b.c"), 7, s(""), s(""), s("n={n} si"))));
        assert_eq!(p("a.c:7 if n > 3 log n={n}"), Ok((s("a.c"), 7, s(""), s("n > 3"), s("n={n}"))));
        assert_eq!(p("Cosa::media if v.size() == 0"), Ok((s(""), 0, s("Cosa::media"), s("v.size() == 0"), s(""))));
        assert!(p("").is_err() && p("a.c:0").is_err() && p("media log x").is_err());
    }

    #[test]
    fn orden_o_expresion() {
        for si in ["info locals", "x/4xw p", "x p", "bt", "bt -full", "ptype struct a", "p/x n", "watch total", "print *p", "x &n"] {
            assert!(is_order(si), "{si}");
        }
        for no in ["x", "i", "x + 1", "i - 1", "p->x", "p", "list", "x * 2", "x & 7", "info", "total", "l[2]", "x / 2", "shell ls", "kill"] {
            assert!(!is_order(no), "{no}");
        }
        assert_eq!((plain("$12 = {a = 1}"), plain("$x = 3"), plain("total")), ("{a = 1}", "$x = 3", "total"));
        assert_eq!(signal("Program stopped at 0x7.\nIt stopped with signal SIGABRT, Aborted.\nType"), Some("SIGABRT, Aborted"));
        assert_eq!(ada_name("$2 = (ada.exceptions.exception_id) 0x5 <ada__io_exceptions__data_error>").as_deref(), Some("ADA.IO_EXCEPTIONS.DATA_ERROR"));
    }
}
