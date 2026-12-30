//! Las órdenes de la terminal: dónde empieza y acaba cada una, qué ha escrito
//! y si ha fallado. Lo dice bash: Cid lo arranca con unas líneas suyas detrás
//! del `.bashrc` del usuario (que no se toca) que envuelven el prompt y la
//! salida en enlaces OSC 8 con direcciones `cid:…`. Cada celda guarda el suyo,
//! así que las marcas se mueven con el texto al desplazarse o cambiar de
//! tamaño. Con otra shell no hay marcas y la terminal va como siempre.

use crate::app::App;
use crate::i18n::tr;
use crate::terminal::TermPane;
use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::TermMode;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Cada cuánto se repasa, como mucho, lo que ha llegado.
const EVERY: Duration = Duration::from_millis(200);

/// Lo que se le añade a bash. En el enlace del prompt: su número, si la orden
/// de antes llegó a ejecutarse y con qué código acabó.
const BASH: &str = r#"# Lo escribe Cid al abrir una terminal: distingue sus órdenes.
[ -r ~/.bashrc ] && . ~/.bashrc
if [[ $- == *i* ]] && ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404)) && shopt -q promptvars; then
  __cid_code=0 __cid_ran=0 __cid_n=0 __cid_mine= __cid_raw= __cid_x=x
  __cid_before() { __cid_code=$?; return "$__cid_code"; }
  __cid_prompt() {
    [[ $PS1 == "$__cid_mine" ]] || __cid_raw=$PS1
    __cid_mine='\[\e]8;;cid:p;'$((++__cid_n))';'$__cid_ran';'$__cid_code'\a\]'$__cid_raw'\[\e]8;;\a\]'
    PS1=$__cid_mine __cid_ran=0
    return "$__cid_code"
  }
  if [[ ${BLE_VERSION-} ]] && type blehook &>/dev/null; then
    # ble.sh se queda con PROMPT_COMMAND y con PS1: se va por sus ganchos.
    blehook PRECMD!=__cid_before PRECMD+=__cid_prompt ATTACH+=__cid_prompt
    # Si ya está puesto, el primer prompt se ha dibujado sin marcar.
    if [[ ${BLE_ATTACHED-} ]] && ble-edit/restore-PS1 2>/dev/null; then
      __cid_prompt; ble-edit/adjust-PS1; ble/prompt/clear; ble/textarea#redraw
    fi
  elif [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == "declare -a"* ]]; then
    PROMPT_COMMAND=(__cid_before "${PROMPT_COMMAND[@]}" __cid_prompt)
  else
    PROMPT_COMMAND="__cid_before"$'\n'"${PROMPT_COMMAND-}"$'\n'"__cid_prompt"
  fi
  PS2='\[\e]8;;cid:c\a\]'$PS2'\[\e]8;;\a\]'
  PS0=${PS0-}'${__cid_x:$((__cid_ran=1)):0}\e]8;;cid:o\a'
fi
"#;

/// La shell del usuario con las marcas, si es bash.
#[cfg_attr(windows, allow(dead_code))]
pub fn shell() -> Option<(String, Vec<String>)> {
    let sh = std::env::var("SHELL").ok()?;
    (std::path::Path::new(&sh).file_name()? == "bash").then(|| marked(sh)).flatten()
}

fn marked(bash: String) -> Option<(String, Vec<String>)> {
    let rc = crate::sys::state_base()?.join("cid").join("bash.sh");
    if std::fs::read(&rc).ok().as_deref() != Some(BASH.as_bytes()) {
        std::fs::create_dir_all(rc.parent()?).ok()?;
        crate::fsutil::write_atomic(&rc, BASH.as_bytes()).ok()?;
    }
    Some((bash, vec!["--rcfile".into(), rc.to_string_lossy().into_owned()]))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Running,
    Done(i32),
}

/// Una orden, en puntos de la rejilla (valen mientras no llegue nada más).
#[derive(Clone, Debug)]
struct Order {
    n: u64,
    prompt: Point,
    /// Detrás del prompt: lo escrito.
    typed: Point,
    out: Option<Point>,
    /// La primera celda que ya no es suya.
    end: Point,
    /// `None`: no se ha ejecutado nada (aún, o se dio a Intro sin más).
    state: Option<State>,
}

/// Lo que sabe la terminal de sus órdenes.
#[derive(Default)]
pub struct Orders {
    pub(crate) dirty: bool,
    last: Option<Instant>,
    states: HashMap<u64, State>,
    /// La última que ha acabado.
    pub newest: Option<u64>,
    /// A la que se ha saltado con el teclado.
    pub at: Option<u64>,
}

/// Lo que dice el enlace de una celda.
enum Mark {
    Prompt { n: u64, ran: bool, code: i32 },
    More,
    Out,
}

fn mark(cell: &Cell) -> Option<Mark> {
    let link = cell.hyperlink()?;
    let Some(rest) = link.uri().strip_prefix("cid:") else { return Some(Mark::Out) };
    if rest == "c" {
        return Some(Mark::More);
    }
    let mut it = rest.strip_prefix("p;").into_iter().flat_map(|r| r.split(';'));
    match (it.next().and_then(|n| n.parse().ok()), it.next(), it.next().and_then(|c| c.parse().ok())) {
        (Some(n), Some(ran), Some(code)) => Some(Mark::Prompt { n, ran: ran == "1", code }),
        _ => Some(Mark::Out),
    }
}

fn blank(c: &Cell) -> bool {
    matches!(c.c, ' ' | '\0') && !c.flags.contains(Flags::WIDE_CHAR_SPACER)
}

fn scan(g: &Grid<Cell>) -> Vec<Order> {
    let mut all: Vec<Order> = Vec::new();
    let cols = g.columns();
    let last = g.cursor.point.line.0;
    for l in -(g.history_size() as i32)..=last {
        let row = &g[Line(l)];
        let Some(tail) = (0..cols).rev().find(|c| !blank(&row[Column(*c)])) else { continue };
        // Una fila que acaba en salida es toda de salida: así se repasan
        // miles sin mirar celda a celda.
        if matches!(mark(&row[Column(tail)]), Some(Mark::Out)) {
            if let Some(o) = all.last_mut().filter(|o| o.out.is_none()) {
                o.out = (0..=tail).map(Column).find(|c| !blank(&row[*c]) && matches!(mark(&row[*c]), Some(Mark::Out))).map(|c| Point::new(Line(l), c));
            }
            continue;
        }
        for c in 0..=tail {
            let cell = &row[Column(c)];
            if cell.extra.is_none() {
                continue;
            }
            let at = Point::new(Line(l), Column(c));
            match mark(cell) {
                Some(Mark::Prompt { n, ran, code }) => {
                    let next = Point::new(Line(l), Column(c + 1));
                    if let Some(o) = all.last_mut().filter(|o| o.n == n) {
                        o.typed = next;
                        continue;
                    }
                    if let Some(o) = all.last_mut() {
                        o.end = at;
                        o.state = (ran && o.n + 1 == n).then_some(State::Done(code));
                    }
                    all.push(Order { n, prompt: at, typed: next, out: None, end: at, state: None });
                }
                Some(Mark::Out) if !blank(cell) => {
                    if let Some(o) = all.last_mut().filter(|o| o.out.is_none()) {
                        o.out = Some(at);
                    }
                }
                _ => {}
            }
        }
    }
    // La última llega hasta el final; si ya escribe algo, está en marcha.
    if let Some(o) = all.last_mut() {
        o.end = Point::new(Line(last + 1), Column(0));
        o.state = o.out.map(|_| State::Running);
    }
    all
}

/// El texto entre dos puntos: las líneas partidas se juntan y los «> » de
/// seguir la orden no cuentan.
fn text(g: &Grid<Cell>, from: Point, to: Point) -> String {
    let mut out = String::new();
    for l in from.line.0..=to.line.0.min(g.screen_lines() as i32 - 1) {
        let row = &g[Line(l)];
        let first = if l == from.line.0 { from.column.0 } else { 0 };
        let end = if l == to.line.0 { to.column.0 } else { g.columns() };
        for c in first..end {
            let cell = &row[Column(c)];
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) && !matches!(mark(cell), Some(Mark::More)) {
                out.push(if cell.c == '\0' { ' ' } else { cell.c });
                out.extend(cell.zerowidth().into_iter().flatten());
            }
        }
        if !row[Column(g.columns() - 1)].flags.contains(Flags::WRAPLINE) {
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// ble.sh añade su propio aviso detrás de lo que escribe la orden.
fn without_ble(out: String) -> String {
    let at = out.rfind('\n').map_or(0, |i| i + 1);
    let last = &out[at..];
    let code = last.strip_prefix("[ble: exit ").and_then(|r| r.strip_suffix(']'));
    if code.is_some_and(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit())) {
        return out[..at].trim_end().to_string();
    }
    out
}

/// Una orden, para copiarla o llevarla al agente.
#[derive(Debug, PartialEq)]
pub struct Told {
    pub cmd: String,
    pub out: String,
    pub state: Option<State>,
}

impl TermPane {
    /// Repasa las órdenes si ha llegado algo, sin pasarse de veces.
    pub fn orders_tick(&mut self, ctx: &egui::Context) {
        if !self.orders.dirty {
            return;
        }
        if let Some(left) = self.orders.last.and_then(|t| EVERY.checked_sub(t.elapsed())) {
            ctx.request_repaint_after(left);
            return;
        }
        let term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let all = scan(term.grid());
        drop(term);
        let o = &mut self.orders;
        o.dirty = false;
        o.last = Some(Instant::now());
        o.newest = all.iter().rev().find(|x| matches!(x.state, Some(State::Done(_)))).map(|x| x.n);
        // La última, si no es ella: hay otra en marcha.
        if all.last().is_some_and(|x| x.state == Some(State::Running)) {
            o.newest = None;
        }
        o.states = all.iter().filter_map(|x| Some((x.n, x.state?))).collect();
    }

    /// De lo que se ve: la fila en la que empieza cada orden y cómo está.
    pub fn orders_shown(&self, g: &Grid<Cell>) -> Vec<(usize, u64, Option<State>)> {
        let off = g.display_offset() as i32;
        let mut out: Vec<(usize, u64, Option<State>)> = Vec::new();
        let first = |l: i32| {
            (0..g.columns()).find_map(|c| match mark(&g[Line(l)][Column(c)]) {
                Some(Mark::Prompt { n, .. }) => Some(n),
                _ => None,
            })
        };
        // (la de encima, por si el prompt es de varias filas y empieza fuera)
        let mut before = Some(-off - 1).filter(|l| *l >= -(g.history_size() as i32)).and_then(first);
        for v in 0..g.screen_lines() {
            let n = first(v as i32 - off);
            if let Some(n) = n.filter(|_| n != before) {
                out.push((v, n, self.orders.states.get(&n).copied()));
            }
            before = n.or(before);
        }
        out
    }

    /// La orden a la que pertenece una fila de la rejilla.
    pub fn order_at(&self, line: Line) -> Option<u64> {
        let term = self.term.lock();
        scan(term.grid()).into_iter().rev().find(|o| o.prompt.line <= line).filter(|o| o.state.is_some()).map(|o| o.n)
    }

    /// Una orden entera; sin número, a la que se ha saltado o la última que se ejecutó.
    pub fn order(&self, n: Option<u64>) -> Option<Told> {
        let term = self.term.lock();
        let g = term.grid();
        let all = scan(g);
        let o = match n.or(self.orders.at) {
            Some(n) => all.iter().find(|o| o.n == n)?,
            None => all.iter().rev().find(|o| o.state.is_some())?,
        };
        let cmd = text(g, o.typed, o.out.unwrap_or(o.end));
        Some(Told { cmd: cmd.trim().to_string(), out: o.out.map(|from| without_ble(text(g, from, o.end))).unwrap_or_default(), state: o.state })
    }

    /// A la orden de antes o a la siguiente. `false`: hay un programa a
    /// pantalla completa y la tecla es para él.
    pub fn order_jump(&mut self, up: bool) -> bool {
        let mut term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return false;
        }
        let all: Vec<Order> = scan(term.grid()).into_iter().filter(|o| o.state.is_some()).collect();
        let to = match (self.orders.at, up) {
            (Some(n), true) => all.iter().rev().find(|o| o.n < n).or(all.first()),
            (Some(n), false) => all.iter().find(|o| o.n > n),
            (None, true) => all.last(),
            (None, false) => None,
        };
        let off = term.grid().display_offset() as i32;
        let want = to.map_or(0, |o| (-o.prompt.line.0).max(0));
        term.scroll_display(Scroll::Delta(want - off));
        self.orders.at = to.map(|o| o.n);
        true
    }
}

/// Lo que se le manda al agente de una orden.
fn for_agent(o: &Told, cwd: Option<String>) -> String {
    let lines: Vec<String> = o.out.lines().map(str::to_string).collect();
    let mut t = String::new();
    if let Some(d) = cwd {
        t.push_str(&format!("[carpeta: {d}]\n"));
    }
    t.push_str(&format!("$ {}\n{}\n", o.cmd, crate::aiact::tail(&lines, 300)));
    if let Some(State::Done(c)) = o.state {
        t.push_str(&format!("[acabó con el código {c}]"));
    }
    t
}

impl App {
    /// «Que lo arregle el agente»: la orden, lo que escribió y su código.
    pub fn ai_fix_order(&mut self, n: Option<u64>, ctx: &egui::Context) {
        let Some(tp) = self.terms.get(self.term_cur) else { return };
        let Some(o) = tp.order(n) else {
            self.say("La terminal no sabe qué orden ha fallado", true);
            return;
        };
        // (la carpeta de ahora: solo la dice Linux)
        let cwd = tp.pid.and_then(|p| std::fs::read_link(format!("/proc/{p}/cwd")).ok()).map(|p| p.to_string_lossy().into_owned());
        let name = format!("{} · {}", tr("Terminal"), o.cmd.lines().next().unwrap_or("").chars().take(40).collect::<String>());
        self.ask_about_output(&name, for_agent(&o, cwd), "Esta orden ha fallado: busca por qué y arréglalo.", ctx);
    }

    pub fn copy_order_output(&mut self, n: Option<u64>, ctx: &egui::Context) {
        match self.terms.get(self.term_cur).and_then(|tp| tp.order(n)).map(|o| o.out) {
            Some(t) if !t.is_empty() => {
                let lines = t.lines().count();
                ctx.copy_text(t);
                self.say(format!("{} {lines}", tr("Salida copiada, líneas:")), false);
            }
            _ => self.say("Esa orden no ha escrito nada", true),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Un bash de verdad con ese `.bashrc`, y lo que se le escribe.
    fn run(name: &str, rc: &str, orders: &[&str], ready: impl Fn(&TermPane) -> bool) -> Option<(TermPane, std::path::PathBuf)> {
        if !crate::lsp::in_path("bash") {
            return None;
        }
        let home = std::env::temp_dir().join(format!("cid-orders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bashrc"), rc).unwrap();
        let (bash, args) = marked("bash".into()).unwrap();
        let args = [format!("HOME={}", home.display()), "HISTFILE=/dev/null".into(), bash].into_iter().chain(args).collect();
        let ctx = egui::Context::default();
        let mut tp = TermPane::with_command(&ctx, &home, Some(("env".into(), args))).unwrap();
        let began = Instant::now();
        // Cada una cuando ya ha salido su prompt, como al teclear.
        // (ble.sh dibuja el primero más de una vez: se espera a que pare)
        let calm = Duration::from_millis(if rc.contains("ble") { 500 } else { 0 });
        let mut before = 0;
        let mut seen = (0, Instant::now());
        for o in orders {
            before = loop {
                tp.tick();
                let now = scan(tp.term.lock().grid()).last().map(|o| (o.n, o.state));
                match now {
                    Some((n, None)) if n > before => {
                        if seen.0 != n {
                            seen = (n, Instant::now());
                        }
                        if seen.1.elapsed() >= calm {
                            break n;
                        }
                    }
                    _ => assert!(began.elapsed().as_secs() < 60, "{o}: {:?}", tp.recent(60)),
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            tp.write(format!("{o}\n").into_bytes());
        }
        loop {
            tp.tick();
            tp.orders_tick(&ctx);
            if !tp.orders.dirty && ready(&tp) {
                return Some((tp, home));
            }
            assert!(began.elapsed().as_secs() < 60, "{:?}", tp.recent(60));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn all(tp: &TermPane) -> Vec<(String, String, Option<State>)> {
        let ns: Vec<u64> = scan(tp.term.lock().grid()).iter().filter(|o| o.state.is_some()).map(|o| o.n).collect();
        ns.into_iter().map(|n| tp.order(Some(n)).unwrap()).map(|o| (o.cmd, o.out, o.state)).collect()
    }

    #[test]
    fn la_terminal_distingue_las_ordenes() {
        // Prompts de varias filas, en una lista, en una cadena y que cambian.
        for (k, rc) in
            ["PS1='\\u en \\w\\n$ '\n", "PS1='> '\nq() { return 0; }\nPROMPT_COMMAND=(q)\n", "PS1='> '\nq() { PS1=\"{$?}> \"; }\nPROMPT_COMMAND='q;'\n"]
                .into_iter()
                .enumerate()
        {
            let long = "x".repeat(200);
            let orders = [
                "true",
                "false",
                "",
                "(echo uno; echo; echo dos; exit 7)",
                "for i in 1 2; do\necho v$i; done",
                &format!("echo {long}"),
                "printf sinsalto",
                "echo pronto; sleep 60",
            ];
            let Some((mut tp, home)) = run(&format!("a{k}"), rc, &orders, |tp| tp.orders.states.values().any(|s| *s == State::Running)) else { return };
            let done = |c| Some(State::Done(c));
            let s = |t: &str| t.to_string();
            let got = all(&tp);
            let want = vec![
                (s("true"), s(""), done(0)),
                (s("false"), s(""), done(1)),
                (s("(echo uno; echo; echo dos; exit 7)"), s("uno\n\ndos"), done(7)),
                (s("for i in 1 2; do\necho v$i; done"), s("v1\nv2"), done(0)),
                (format!("echo {long}"), long.clone(), done(0)),
                (s("printf sinsalto"), s("sinsalto"), done(0)),
                (s("echo pronto; sleep 60"), s("pronto"), Some(State::Running)),
            ];
            assert_eq!(got, want, "{rc}");
            assert_eq!(tp.orders.newest, None);
            // Las marcas siguen en su sitio con otro ancho.
            tp.resize(50, 12);
            assert_eq!(all(&tp), want, "{rc}");
            // Se va de una a otra, y al acabar vuelve abajo.
            assert!(tp.order_jump(true) && tp.order_jump(true) && tp.order_jump(true));
            assert_eq!(tp.order(None).unwrap().out, long);
            let shown = tp.orders_shown(tp.term.lock().grid());
            assert_eq!((shown[0].0, Some(shown[0].1), shown[0].2), (0, tp.orders.at, done(0)));
            for _ in 0..3 {
                tp.order_jump(false);
            }
            assert_eq!((tp.orders.at, tp.term.lock().grid().display_offset()), (None, 0));
            drop(tp);
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    /// Con ble.sh, que se queda con el prompt: también el primero.
    #[test]
    fn las_ordenes_con_ble_sh() {
        let ble = "/usr/share/blesh/ble.sh";
        if !std::path::Path::new(ble).exists() {
            return;
        }
        for (k, rc) in [format!("source {ble} --noattach\nPS1='$ '\nble-attach\n"), format!("source {ble}\nPS1='$ '\n")].iter().enumerate() {
            let orders = ["(echo uno; exit 7)", "false", "echo dos"];
            let ended = |tp: &TermPane| tp.orders.states.len() == 3 && tp.orders.newest.is_some();
            let Some((tp, home)) = run(&format!("ble{k}"), rc, &orders, ended) else { return };
            let done = |c| Some(State::Done(c));
            let got = all(&tp);
            let want = [("(echo uno; exit 7)", "uno", done(7)), ("false", "", done(1)), ("echo dos", "dos", done(0))];
            assert_eq!(got, want.map(|(c, o, s)| (c.to_string(), o.to_string(), s)), "{rc}");
            drop(tp);
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    #[test]
    fn la_orden_que_falla_va_al_agente() {
        let failed = |tp: &TermPane| tp.orders.newest.is_some_and(|n| tp.orders.states.get(&n) == Some(&State::Done(3)));
        let Some((tp, home)) = run("b", "PS1='$ '\n", &["echo antes", "(echo no compila; exit 3)"], failed) else { return };
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, home.clone(), 1);
        app.settings.agent_panel = true;
        let n = tp.orders.newest;
        app.terms.push(tp);
        app.term_cur = 0;
        // Con algo a medio escribir no se manda: se queda preparado.
        app.agent.open = true;
        app.agent.input = "mira esto".into();
        app.ai_fix_order(n, &ctx);
        let snip = app.agent.snippets.last().unwrap();
        assert!(snip.text.contains("$ (echo no compila; exit 3)\nno compila\n") && snip.text.ends_with("[acabó con el código 3]"), "{}", snip.text);
        assert!(!snip.text.contains("antes"));
        assert_eq!(app.agent.input, "mira esto");
        // Copiar la salida: solo la suya.
        app.copy_order_output(None, &ctx);
        assert!(ctx.output(|o| o.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "no compila"))));
        drop(app);
        let _ = std::fs::remove_dir_all(&home);
    }
}
