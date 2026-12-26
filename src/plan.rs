//! El plan del proyecto (`.cid/plan.md`): el que ha aprobado el usuario, con
//! sus objetivos en casillas. Cada objetivo dice con qué prueba se demuestra,
//! y la casilla la marca Cid cuando esa prueba pasa (y la quita si deja de
//! pasar), no el agente. Así se sigue otro día, o con otro agente.
//!
//! Se comprueban al acabar cada turno, detrás de la comprobación del proyecto
//! (`turn.rs`), y cuando lo pide el agente con `check_goals` (`edmcp.rs`).

use crate::app::App;
use crate::check::Proc;
use crate::i18n::tr;
use crate::job::{Job, Stop};
use crate::testrun::{result_of, same_test, FileTests};
use crate::theme::Theme;
use crate::widgets::Icon;
use egui::{FontId, RichText};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};

pub const FILE: &str = ".cid/plan.md";
/// Donde quedan los de antes.
const OLD: &str = ".cid/planes";
const MAX: u64 = 1 << 20;
/// Lo más que se espera a la prueba de un objetivo, y a las de todos.
const ONE: Duration = Duration::from_secs(5 * 60);
const ALL: Duration = Duration::from_secs(12 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Goal {
    /// Su línea en el fichero, desde 0.
    pub line: usize,
    pub text: String,
    /// Con qué se demuestra: nombres de pruebas u órdenes (tienen que pasar
    /// todas). Sin nada, lo marca el usuario.
    pub tests: Vec<String>,
    pub done: bool,
}

/// Lo que ha salido al pasar la prueba de un objetivo.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Pass,
    /// No pasa: lo que ha escrito.
    Fail(Vec<String>),
    /// Esa prueba no está (todavía, o ya).
    Missing(String),
    /// No tiene.
    Bare,
    /// No ha dado tiempo.
    Late,
}

/// Lo que hay que contar del plan al acabar un turno.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// Cumplidos en él.
    pub new: Vec<String>,
    /// Los que han dejado de pasar su prueba.
    pub lost: Vec<String>,
    /// Los que marcó el agente sin que la pasen.
    pub fake: Vec<String>,
    /// Hechos, pero su prueba ya no está.
    pub gone: Vec<String>,
    /// Los que ha quitado el agente, y a los que les ha cambiado la prueba.
    pub cut: Vec<String>,
    pub swapped: Vec<String>,
}

#[derive(Default)]
pub struct Plan {
    pub title: String,
    pub goals: Vec<Goal>,
    /// De qué fichero es y de cuándo (`None`: no hay plan).
    stamp: Option<(PathBuf, SystemTime, u64)>,
    looked: Option<(PathBuf, Instant)>,
    /// Los objetivos al empezar el turno del agente, y los que se han visto
    /// pasar (o ha marcado el usuario) desde entonces.
    before: Vec<Goal>,
    passed: Vec<String>,
    pub told: Told,
    /// El último que se ha guardado, tal como lo escribió el agente.
    saved: String,
}

impl Plan {
    pub fn there(&self) -> bool {
        self.stamp.is_some()
    }

    pub fn done(&self) -> usize {
        self.goals.iter().filter(|g| g.done).count()
    }

    /// El siguiente que toca.
    pub fn next(&self) -> Option<&Goal> {
        self.goals.iter().find(|g| !g.done)
    }

    /// Hay algo que comprobar.
    pub fn testable(&self) -> bool {
        self.goals.iter().any(|g| !g.tests.is_empty())
    }
}

pub enum PlanAct {
    Open,
    /// Que siga con el siguiente objetivo.
    Next,
    /// Que escriba los objetivos: el plan no los tiene.
    Ask,
    /// El usuario marca o desmarca uno.
    Toggle(String),
}

// ---- el fichero ----

/// Una línea con casilla: la sangría, lo que hay dentro y el texto.
static BOX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(\s*)(?:[-*+]|\d+[.)])\s+\[([ xX])\]\s+(.+)$").unwrap());
/// «… · prueba: `nombre`».
static TEST: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)^(.*?)[\s·•|—–,;.(\[*_-]*\b(?:prueba|test)s?[*_]*\s*:[*_]*\s*(.+)$").unwrap());

/// Las pruebas que dice un trozo: lo que vaya entre comillas invertidas o,
/// sin ellas, un nombre suelto o una orden. Una explicación («a mano,
/// mirando la ventana») no es una prueba.
fn tests_in(s: &str) -> Vec<String> {
    let ticks: Vec<String> = s.split('`').skip(1).step_by(2).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    if !ticks.is_empty() {
        return ticks;
    }
    let s = s.trim().trim_end_matches(['.', ',', ';', ')', ']', '*', '_']).trim();
    let one = !s.contains(char::is_whitespace);
    let none = ["", "-", "—", "no", "ninguna", "ninguno", "none", "manual", "n/a"].contains(&s.to_lowercase().as_str());
    if !none && (one || is_command(s)) {
        vec![s.to_string()]
    } else {
        vec![]
    }
}

/// Los objetivos de un plan: sus casillas. Las de dentro de otra que no
/// tengan prueba son apuntes de ese objetivo, no otro.
pub fn goals(text: &str) -> Vec<Goal> {
    let mut out: Vec<Goal> = Vec::new();
    let mut fence = false;
    // El último está aún sin prueba: puede venir en la línea de debajo.
    let mut open = false;
    for (line, l) in text.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(c) = BOX.captures(l) {
            let (text, tests) = match TEST.captures(&c[3]).map(|t| (t[1].to_string(), tests_in(&t[2]))) {
                Some((text, tests)) if !tests.is_empty() && !text.trim().is_empty() => (text, tests),
                _ => (c[3].to_string(), vec![]),
            };
            if tests.is_empty() && !c[1].is_empty() && !out.is_empty() {
                continue;
            }
            open = tests.is_empty();
            out.push(Goal { line, text: text.replace("**", "").replace('`', "").trim().trim_end_matches(['.', ':']).to_string(), tests, done: &c[2] != " " });
        } else if open && l.starts_with([' ', '\t']) {
            if let Some(c) = TEST.captures(t.trim_start_matches(['-', '*', '+']).trim_start()).filter(|c| c[1].trim().is_empty()) {
                if let Some(g) = out.last_mut() {
                    g.tests = tests_in(&c[2]);
                    open = g.tests.is_empty();
                }
            }
        } else {
            open = false;
        }
    }
    out
}

/// El texto con esas casillas marcadas o sin marcar.
fn with_marks(text: &str, marks: &[(usize, bool)]) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, l) in text.split_inclusive('\n').enumerate() {
        match (marks.iter().find(|m| m.0 == i), BOX.captures(l.trim_end_matches(['\n', '\r'])).and_then(|c| c.get(2))) {
            (Some(m), Some(c)) => out.push_str(&format!("{}{}{}", &l[..c.start()], if m.1 { "x" } else { " " }, &l[c.end()..])),
            _ => out.push_str(l),
        }
    }
    out
}

/// El título del plan, sin el «Plan:» de delante.
fn title(text: &str) -> String {
    let t = text.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or("").replace("**", "").replace('`', "");
    let short = t.split_once(':').filter(|(a, b)| a.trim().eq_ignore_ascii_case("plan") && !b.trim().is_empty()).map(|x| x.1.to_string());
    short.unwrap_or(t).trim().to_string()
}

// ---- comprobar ----

/// Si es una orden (y no el nombre de una prueba). Una palabra suelta no lo
/// es: una prueba que se llame `sort` acabaría ejecutando `sort`.
fn is_command(s: &str) -> bool {
    let words = crate::debug::split_args(s);
    let Some(first) = words.first() else { return false };
    if words.len() == 1 {
        return first.starts_with("./") || first.starts_with(".\\") || ["make", "ctest", "pytest", "ninja"].contains(&first.as_str());
    }
    let set = first.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    set || first.contains(['/', '\\']) || ["cd", "test", "[", "!"].contains(&first.as_str()) || crate::sys::have(first)
}

/// Si la prueba `test` del plan es esa: por su nombre, o con su fichero
/// delante, como la llaman pytest y unittest.
fn is_that(f: &FileTests, name: &str, test: &str) -> bool {
    let of = |name: &str, sep: &str| test.strip_suffix(name).and_then(|p| p.strip_suffix(sep));
    same_test(name, test)
        || of(name, "::").is_some_and(|p| f.path.ends_with(p))
        || of(&name.replace("::", "."), ".").is_some_and(|p| f.path.with_extension("").ends_with(p.replace('.', "/")))
}

/// La orden que pasa una prueba y, si es por su nombre, cuál.
fn command(test: &str, known: &[FileTests], root: &Path) -> Option<(String, Option<String>)> {
    if let Some(t) = known.iter().find_map(|f| f.items.iter().find(|t| is_that(f, &t.name, test))) {
        return Some((t.cmd.clone(), Some(t.name.clone())));
    }
    if is_command(test) {
        return Some((test.to_string(), None));
    }
    // Las que CMake descubre al compilar.
    root.join("CMakeLists.txt").is_file().then(|| (crate::testrun::ctest_one(root, test), Some(test.to_string())))
}

fn run(cmd: &str, root: &Path, ctx: &egui::Context, stop: &Stop) -> (Option<i32>, Vec<String>) {
    let p = match Proc::spawn(cmd, root, ctx) {
        Ok(p) => p,
        Err(e) => return (Some(127), vec![e]),
    };
    let at = Instant::now();
    loop {
        if let Some(code) = p.poll() {
            return (code, p.text());
        }
        if stop.asked() || at.elapsed() > ONE {
            let mut out = p.text();
            out.push("[No acababa y se ha parado]".into());
            return (None, out);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Pasa las pruebas de un objetivo. `said`: lo que ya ha dicho de cada una la
/// comprobación del proyecto.
fn look(g: &Goal, root: &Path, known: &[FileTests], said: &[(String, bool)], since: Instant, ctx: &egui::Context, stop: &Stop) -> Seen {
    if g.tests.is_empty() {
        return Seen::Bare;
    }
    for t in &g.tests {
        match said.iter().find(|(n, _)| same_test(n, t)) {
            Some((_, true)) => continue,
            Some((_, false)) => return Seen::Fail(vec![format!("{t}: falla en la comprobación del proyecto")]),
            None => {}
        }
        if stop.asked() || since.elapsed() > ALL {
            return Seen::Late;
        }
        let Some((cmd, name)) = command(t, known, root) else { return Seen::Missing(t.clone()) };
        let (code, out) = run(&cmd, root, ctx, stop);
        let ok = match (&name, code) {
            (Some(n), _) => result_of(n, code, &out),
            (None, Some(126 | 127)) => None,
            (None, Some(0)) => (!crate::check::none_ran(&out)).then_some(true),
            (None, _) => Some(false),
        };
        match ok {
            Some(true) => {}
            Some(false) => return Seen::Fail(out),
            None => return Seen::Missing(t.clone()),
        }
    }
    Seen::Pass
}

/// El trabajo de comprobar unos cuantos.
pub type Checking = Job<Vec<(Goal, Seen)>>;

impl App {
    /// Lee el plan si ha cambiado; con `now`, sin esperar al próximo repaso.
    pub fn plan_look(&mut self, now: bool) {
        if !self.settings.agent_plan {
            self.plan = Plan::default();
            return;
        }
        let p = &mut self.plan;
        let recent = p.looked.as_ref().is_some_and(|(d, t)| *d == self.root && t.elapsed() < Duration::from_millis(1200));
        if recent && !now {
            return;
        }
        if p.looked.as_ref().is_some_and(|(d, _)| *d != self.root) {
            *p = Plan::default();
        }
        p.looked = Some((self.root.clone(), Instant::now()));
        let file = self.root.join(FILE);
        let meta = std::fs::metadata(&file).ok().filter(|m| m.is_file() && m.len() <= MAX);
        let stamp = meta.map(|m| (file.clone(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
        if stamp == p.stamp && !now {
            return;
        }
        let text = stamp.as_ref().and_then(|_| std::fs::read(&file).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        (p.stamp, p.goals, p.title) = (stamp, goals(&text), title(&text));
    }

    /// Empieza un turno del agente: cómo está el plan.
    pub fn plan_begin(&mut self) {
        self.plan_look(true);
        self.plan.before = self.plan.goals.clone();
        self.plan.passed.clear();
        self.plan.told = Told::default();
    }

    /// El usuario ha aprobado un plan: queda en `.cid/plan.md`. Donde Cid no ha
    /// puesto su guía, solo si trae objetivos.
    pub fn plan_save(&mut self, text: &str) {
        let text = text.trim();
        if !self.settings.agent_plan || text.is_empty() || self.plan.saved == text {
            return;
        }
        self.plan_look(true);
        let has = !goals(text).is_empty();
        let guide = std::fs::read_to_string(self.root.join(crate::guide::FILE)).is_ok_and(|t| t.contains(FILE));
        if !has && (self.plan.there() || !guide) {
            return;
        }
        match self.plan_write(text) {
            Ok(()) => {
                self.plan.saved = text.to_string();
                self.plan_look(true);
                self.plan.before = self.plan.goals.clone();
                self.plan.passed.clear();
                self.watch.last_check = None;
                self.explorer.refresh();
            }
            Err(e) => self.say(tr(&format!("No se pudo guardar el plan: {e}")).into_owned(), true),
        }
    }

    /// Lo escribe. El que hubiera se guarda aparte, y lo que le quedaba por
    /// hacer pasa al nuevo.
    fn plan_write(&mut self, text: &str) -> Result<(), String> {
        let file = self.root.join(FILE);
        if self.docs.iter().any(|d| d.path.as_ref() == Some(&file) && d.dirty()) {
            return Err(tr(&format!("{FILE} tiene cambios sin guardar")).into_owned());
        }
        let err = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(self.root.join(".cid")).map_err(err)?;
        let mut out = format!("<!-- {} -->\n\n{text}\n", tr("Plan aprobado. Cid marca cada casilla cuando pasa su prueba: no las marques a mano."));
        if let Ok(old) = std::fs::read_to_string(&file) {
            std::fs::create_dir_all(self.root.join(OLD)).map_err(err)?;
            let day = crate::templates::today().0;
            let name =
                (1..).map(|n| if n == 1 { format!("{OLD}/{day}.md") } else { format!("{OLD}/{day}-{n}.md") }).find(|n| !self.root.join(n).exists()).unwrap();
            crate::fsutil::write_atomic(&self.root.join(&name), old.as_bytes()).map_err(err)?;
            let new = goals(text);
            let lines: Vec<&str> = old.lines().collect();
            let left: Vec<&str> =
                goals(&old).iter().filter(|g| !g.done && !new.iter().any(|n| n.text == g.text)).filter_map(|g| lines.get(g.line).copied()).collect();
            if !left.is_empty() {
                out.push_str(&format!("\n## {}\n\n{}\n", tr(&format!("Lo que quedaba del plan de antes ({name})")), left.join("\n")));
            }
        }
        crate::fsutil::write_atomic(&file, out.as_bytes()).map_err(err)
    }

    /// Pone y quita marcas en el fichero, por el texto de cada objetivo.
    fn plan_mark(&mut self, marks: &[(String, bool)]) -> bool {
        let file = self.root.join(FILE);
        let Ok(text) = std::fs::read_to_string(&file) else { return false };
        let lines: Vec<(usize, bool)> =
            goals(&text).iter().filter_map(|g| marks.iter().find(|m| m.0 == g.text && m.1 != g.done).map(|m| (g.line, m.1))).collect();
        if lines.is_empty() {
            return false;
        }
        if self.docs.iter().any(|d| d.path.as_ref() == Some(&file) && d.dirty()) {
            self.say(tr(&format!("Guarda {FILE}: tiene cambios y Cid no puede marcar sus casillas")).into_owned(), true);
            return false;
        }
        let real = std::fs::canonicalize(&file).unwrap_or(file);
        match crate::fsutil::write_atomic(&real, with_marks(&text, &lines).as_bytes()) {
            Ok(()) => {
                self.watch.last_check = None;
                self.plan_look(true);
                true
            }
            Err(e) => {
                self.say(format!("{FILE}: {e}"), true);
                false
            }
        }
    }

    /// Comprueba esos objetivos en otro hilo.
    pub fn plan_check(&self, which: Vec<Goal>, said: Vec<(String, bool)>, ctx: &egui::Context) -> Checking {
        let (root, ctx2) = (self.root.clone(), ctx.clone());
        Job::start("objetivos del plan", ctx, move |stop| {
            let named = which.iter().flat_map(|g| &g.tests).any(|t| !said.iter().any(|(n, _)| same_test(n, t)));
            let known = if named { crate::testrun::scan_project(&root).0 } else { vec![] };
            let since = Instant::now();
            which.into_iter().map(|g| (look(&g, &root, &known, &said, since, &ctx2, stop), g)).map(|(s, g)| (g, s)).collect()
        })
    }

    /// Marca y desmarca según lo que ha salido. Si alguno ha dejado de pasar,
    /// lo que ha escrito su prueba, y si ha cambiado el fichero.
    pub fn plan_apply(&mut self, seen: &[(Goal, Seen)]) -> (Option<Vec<String>>, bool) {
        let mut marks = Vec::new();
        let mut broken = None;
        let p = &mut self.plan;
        let add = |v: &mut Vec<String>, t: &str| {
            if !v.iter().any(|x| x == t) {
                v.push(t.to_string());
            }
        };
        for (g, s) in seen {
            let t = &g.text;
            let old = p.before.iter().any(|b| b.text == *t && b.done);
            let real = old || p.passed.contains(t);
            match s {
                Seen::Pass => {
                    marks.push((t.clone(), true));
                    add(&mut p.passed, t);
                    p.told.lost.retain(|x| x != t);
                    p.told.fake.retain(|x| x != t);
                    if !old {
                        add(&mut p.told.new, t);
                    }
                }
                Seen::Fail(out) => {
                    p.passed.retain(|x| x != t);
                    p.told.new.retain(|x| x != t);
                    if g.done || old {
                        marks.push((t.clone(), false));
                        add(if real { &mut p.told.lost } else { &mut p.told.fake }, t);
                        if real {
                            let head = format!("Este objetivo del plan pasaba su prueba y ya no: {t}");
                            broken.get_or_insert_with(|| std::iter::once(head).chain(out.iter().cloned()).collect());
                        }
                    }
                }
                Seen::Missing(_) if g.done && real => add(&mut p.told.gone, t),
                Seen::Missing(_) if g.done => {
                    marks.push((t.clone(), false));
                    add(&mut p.told.fake, t);
                }
                _ => {}
            }
        }
        let wrote = self.plan_mark(&marks);
        (broken, wrote)
    }

    /// El turno ha acabado: lo que ha marcado el agente por su cuenta no vale,
    /// y lo que ha cambiado del plan se dice. Devuelve si ha tocado el fichero.
    pub fn plan_settle(&mut self) -> bool {
        self.plan_look(true);
        let p = &mut self.plan;
        let was = |t: &str| p.before.iter().find(|b| b.text == t);
        let fake: Vec<String> =
            p.goals.iter().filter(|g| g.done && !was(&g.text).is_some_and(|b| b.done) && !p.passed.contains(&g.text)).map(|g| g.text.clone()).collect();
        p.told.cut = p.before.iter().filter(|b| !p.goals.iter().any(|g| g.text == b.text)).map(|b| b.text.clone()).collect();
        p.told.swapped = p.goals.iter().filter(|g| was(&g.text).is_some_and(|b| b.tests != g.tests)).map(|g| g.text.clone()).collect();
        for t in &fake {
            if !p.told.fake.contains(t) {
                p.told.fake.push(t.clone());
            }
        }
        !fake.is_empty() && self.plan_mark(&fake.into_iter().map(|t| (t, false)).collect::<Vec<_>>())
    }

    /// Lo que se le dice al agente con el primer mensaje: por dónde va.
    pub fn plan_context(&mut self) -> Option<String> {
        self.plan_look(true);
        let p = &self.plan;
        p.next()?;
        let mut out = format!("El plan de este proyecto está en {FILE}: hechos {} de {} objetivos. Quedan:", p.done(), p.goals.len());
        let left: Vec<String> = p.goals.iter().enumerate().filter(|(_, g)| !g.done).map(|(i, g)| format!("\n{}. {}{}", i + 1, g.text, by(g))).collect();
        out.push_str(&left.iter().take(12).cloned().collect::<String>());
        if left.len() > 12 {
            out.push_str(&format!("\n… y {} más", left.len() - 12));
        }
        out.push_str("\nSi el usuario no pide otra cosa, sigue por el primero (lee antes el plan). Las casillas las marca Cid cuando pasa su prueba, no tú: compruébalo con `check_goals`.");
        Some(out)
    }

    /// `check_goals`: los que diga (por su número) o los que quedan.
    pub fn plan_tool(&mut self, a: &Value, ctx: &egui::Context) -> Result<Checking, String> {
        const HOW: &str = "uno por línea, `- [ ] lo que hará · prueba: `, con el nombre de su prueba o una orden entre comillas invertidas";
        self.plan_look(true);
        let p = &self.plan;
        if !p.there() {
            return Err(format!("No hay plan. Si el usuario ha aprobado uno, guárdalo en {FILE} con sus objetivos: {HOW}."));
        }
        if p.goals.is_empty() {
            return Err(format!("El plan no tiene objetivos. Añádeselos a {FILE}: {HOW}."));
        }
        let which = match a["goals"].as_array().filter(|l| !l.is_empty()) {
            Some(l) => l
                .iter()
                .map(|n| {
                    n.as_u64()
                        .and_then(|n| p.goals.get((n as usize).checked_sub(1)?))
                        .cloned()
                        .ok_or_else(|| format!("no hay objetivo {n}: van del 1 al {}", p.goals.len()))
                })
                .collect::<Result<Vec<_>, _>>()?,
            None if p.next().is_none() => p.goals.clone(),
            None => p.goals.iter().filter(|g| !g.done).cloned().collect(),
        };
        Ok(self.plan_check(which, vec![], ctx))
    }

    /// Lo que se le contesta.
    pub fn plan_report(&self, seen: &[(Goal, Seen)]) -> String {
        let p = &self.plan;
        let mut out = format!("Hechos {} de {} objetivos del plan.", p.done(), p.goals.len());
        let mut shown = 0;
        for (g, s) in seen {
            let n = p.goals.iter().position(|x| x.text == g.text).map_or(0, |i| i + 1);
            let what = match s {
                Seen::Pass => "pasa su prueba: marcado".to_string(),
                Seen::Fail(o) => {
                    shown += 1;
                    let o = if shown > 3 { String::new() } else { format!(":\n{}", crate::aiact::tail(o, 40)) };
                    format!("no pasa{}{o}", by(g))
                }
                Seen::Missing(t) => format!("no se ha encontrado su prueba, `{t}`"),
                Seen::Bare => "no tiene prueba: o se la pones en el plan, o lo marca el usuario".into(),
                Seen::Late => "no ha dado tiempo a mirarlo".into(),
            };
            out.push_str(&format!("\n{n}. {} — {what}", g.text));
        }
        if let Some(g) = p.next() {
            out.push_str(&format!("\nEl siguiente: {}{}", g.text, by(g)));
        }
        out
    }

    pub fn plan_act(&mut self, act: PlanAct, ctx: &egui::Context) {
        match act {
            PlanAct::Open => self.actions.push(crate::app::Action::OpenAt(self.root.join(FILE), 0, 0)),
            PlanAct::Next => {
                let Some(g) = self.plan.next() else { return };
                let text = tr(&format!("Sigue con el plan ({FILE}). El siguiente objetivo: {}", g.text)).into_owned();
                self.send_apart(text, None, None, false, ctx);
            }
            PlanAct::Ask => {
                let text = tr(&format!("El plan ({FILE}) no tiene objetivos: añádele una casilla por objetivo, cada uno con su prueba, como dice la guía."))
                    .into_owned();
                self.send_apart(text, None, None, false, ctx);
            }
            PlanAct::Toggle(t) => {
                self.plan_look(true);
                let Some(on) = self.plan.goals.iter().find(|g| g.text == t).map(|g| !g.done) else { return };
                self.plan_mark(&[(t.clone(), on)]);
                // Lo ha dicho el usuario: vale.
                self.plan.passed.retain(|x| *x != t);
                self.plan.told.fake.retain(|x| *x != t);
                if on {
                    self.plan.passed.push(t);
                }
            }
        }
    }
}

/// « (prueba: `x`)», para el agente.
fn by(g: &Goal) -> String {
    match g.tests.len() {
        0 => String::new(),
        _ => format!(" (prueba: {})", g.tests.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ")),
    }
}

// ---- lo que se ve ----

/// Un objetivo con su casilla. Devuelve si la han pulsado.
fn row(g: &Goal, ui: &mut egui::Ui, t: &Theme, s: f32) -> bool {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let free = g.tests.is_empty();
        let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(s), egui::Sense::click());
        let b = r.shrink(1.5).translate(egui::vec2(0.0, s * 0.12));
        if g.done {
            ui.painter().rect_filled(b, 3.0, t.green);
            crate::widgets::draw_icon(ui.painter(), b.shrink(s * 0.12), Icon::Check, t.bg, t.bg);
        } else {
            let on = free && resp.hovered();
            ui.painter().rect_stroke(b, 3.0, egui::Stroke::new(1.2, if on { t.accent } else { t.muted }), egui::StrokeKind::Inside);
        }
        let tip = if free {
            tr("No tiene prueba: márcalo tú cuando lo des por bueno").into_owned()
        } else {
            format!("{} {}", tr("La marca Cid cuando pasa su prueba:"), g.tests.join(", "))
        };
        let clicked = resp.on_hover_text(tip).clicked();
        ui.add(egui::Label::new(RichText::new(&g.text).font(FontId::proportional(s * 0.95)).color(if g.done { t.muted } else { t.fg })).wrap());
        clicked && free
    })
    .inner
}

/// Cuántos van, con su barra; al pulsarlo se abre el plan.
fn head(p: &Plan, ui: &mut egui::Ui, t: &Theme, s: f32) -> bool {
    let (n, all) = (p.done(), p.goals.len());
    let text = if n == all { tr("Plan terminado").into_owned() } else { tr(&format!("Plan: {n} de {all}")).into_owned() };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let l = ui.add(egui::Label::new(RichText::new(text).font(FontId::proportional(s * 0.92)).color(t.accent)).sense(egui::Sense::click()));
        let (r, _) = ui.allocate_exact_size(egui::vec2((s * 9.0).min(ui.available_width()), s), egui::Sense::hover());
        let bar = egui::Rect::from_center_size(r.center(), egui::vec2(r.width(), 4.0));
        ui.painter().rect_filled(bar, 2.0, t.border);
        let done = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * n as f32 / all.max(1) as f32, bar.height()));
        ui.painter().rect_filled(done, 2.0, t.green);
        l.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(FILE).clicked()
    })
    .inner
}

/// En la tarjeta del turno: por dónde va el plan y lo que ha pasado con él.
pub fn turn_part(p: &Plan, ui: &mut egui::Ui, t: &Theme, s: f32) -> Option<PlanAct> {
    // Uno ya terminado no hay que recordarlo en cada turno.
    let over = !p.goals.is_empty() && p.next().is_none() && p.told == Told::default();
    if !p.there() || over {
        return None;
    }
    let mut act = None;
    let small = FontId::proportional(s * 0.9);
    if p.goals.is_empty() {
        ui.label(RichText::new(tr("El plan no tiene objetivos con su prueba")).font(small).color(t.muted));
        return None;
    }
    if head(p, ui, t, s) {
        act = Some(PlanAct::Open);
    }
    let line = |ui: &mut egui::Ui, icon: Icon, col, text: String| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(s), egui::Sense::hover());
            crate::widgets::draw_icon(ui.painter(), r.shrink(2.0), icon, col, col);
            ui.add(egui::Label::new(RichText::new(text).font(small.clone()).color(t.fg)).wrap());
        });
    };
    for g in p.told.new.iter().take(6) {
        line(ui, Icon::Check, t.green, g.clone());
    }
    let list = |v: &[String]| v.iter().map(|x| format!("«{x}»")).collect::<Vec<_>>().join(", ");
    for (v, what, icon, col) in [
        (&p.told.lost, "Ha dejado de pasar su prueba:", Icon::Close, t.red),
        (&p.told.fake, "Lo había marcado el agente sin que pase su prueba:", Icon::Info, t.warn),
        (&p.told.gone, "Ya no está la prueba de:", Icon::Info, t.warn),
        (&p.told.cut, "El agente ha quitado del plan:", Icon::Info, t.warn),
        (&p.told.swapped, "El agente ha cambiado la prueba de:", Icon::Info, t.warn),
    ] {
        if !v.is_empty() {
            line(ui, icon, col, format!("{} {}", tr(what), list(v)));
        }
    }
    if let Some(g) = p.next() {
        if row(g, ui, t, s) {
            act = Some(PlanAct::Toggle(g.text.clone()));
        }
    }
    act
}

/// En una conversación nueva, si quedan objetivos: el plan entero, para seguir.
pub fn welcome(p: &Plan, ui: &mut egui::Ui, area: egui::Rect, lk: &crate::widgets::Look) -> Option<PlanAct> {
    let (t, s) = (&lk.t, lk.size);
    let mut act = None;
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(tr("Hay un plan a medias")).font(crate::widgets::ui_bold(s * 1.1)).color(t.fg));
        if !p.title.is_empty() {
            ui.add(egui::Label::new(RichText::new(&p.title).font(crate::widgets::ui_font(s * 0.95)).color(t.muted)).wrap());
        }
    });
    ui.add_space(4.0);
    if head(p, &mut ui, t, s) {
        act = Some(PlanAct::Open);
    }
    // Que siempre quepan los botones.
    let room = (ui.available_height() - s * 3.2).max(s * 3.0);
    egui::ScrollArea::vertical().id_salt("plan-goals").max_height(room).auto_shrink([false, true]).show(&mut ui, |ui| {
        for g in &p.goals {
            if row(g, ui, t, s) {
                act = Some(PlanAct::Toggle(g.text.clone()));
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        use crate::aiedit::cbtn;
        if cbtn(ui, "Seguir con el siguiente", t, s * 0.95, true, true) {
            act = Some(PlanAct::Next);
        }
        if cbtn(ui, "Abrir el plan", t, s * 0.95, false, true) {
            act = Some(PlanAct::Open);
        }
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "# Plan: calculadora\n\nTexto.\n\n```\n- [ ] no es un objetivo · prueba: `x`\n```\n\n## Objetivos\n\n- [ ] Suma y **resta** · prueba: `suma_y_resta`\n  - [ ] apunte suelto\n- [x] Lee de un fichero (prueba: `./leer.sh`).\n* [ ] Lo de `dos` pruebas — **Prueba:** `a::uno`, `b dos`\n1. [ ] En la línea de abajo\n   - Prueba: `abajo`\n- [ ] Se ve bien la ventana · prueba: a mano, mirándola\n- [ ] Solo un nombre, prueba: suelta.\n- otra cosa\n";

    #[test]
    fn los_objetivos() {
        let g = goals(PLAN);
        let v: Vec<(usize, &str, Vec<&str>, bool)> =
            g.iter().map(|g| (g.line, g.text.as_str(), g.tests.iter().map(String::as_str).collect(), g.done)).collect();
        assert_eq!(
            v,
            vec![
                (10, "Suma y resta", vec!["suma_y_resta"], false),
                (12, "Lee de un fichero", vec!["./leer.sh"], true),
                (13, "Lo de dos pruebas", vec!["a::uno", "b dos"], false),
                (14, "En la línea de abajo", vec!["abajo"], false),
                (16, "Se ve bien la ventana · prueba: a mano, mirándola", vec![], false),
                (17, "Solo un nombre", vec!["suelta"], false),
            ]
        );
        assert_eq!(title(PLAN), "calculadora");
        // Marcar no toca nada más, tampoco los finales de línea.
        let crlf = PLAN.replace('\n', "\r\n");
        let m = with_marks(&crlf, &[(10, true), (12, false), (14, true)]);
        assert_eq!(m, crlf.replace("- [ ] Suma", "- [x] Suma").replace("- [x] Lee", "- [ ] Lee").replace("1. [ ]", "1. [x]"));
        // En inglés, y con la prueba en su línea sin comillas.
        let en = goals("- [ ] Adds numbers · test: `adds`\n- [ ] Runs - test: ./run.sh --all\n");
        assert_eq!((en[0].tests[0].as_str(), en[1].tests[0].as_str(), en[1].text.as_str()), ("adds", "./run.sh --all", "Runs"));
    }

    #[test]
    fn ordenes_y_nombres() {
        // Una prueba que se llama como un programa no ejecuta el programa.
        assert!(!is_command("sort") && !is_command("true") && !is_command("suma_y_resta") && !is_command(""));
        assert!(is_command("make") && is_command("./leer.sh") && is_command("tests/leer.sh --todo") && is_command("cd x && ./y") && is_command("DEPURA=1 ./x"));
        let f = |p: &str, n: &str| FileTests {
            path: p.into(),
            items: vec![crate::testrun::TestItem { line: 0, name: n.into(), cmd: format!("orden {n}") }],
            all: None,
        };
        let known = [f("/p/tests/test_x.py", "Cuenta::test_a"), f("/p/src/a.rs", "a::tests::suma"), f("/p/t.adb", "Meter y sacar")];
        let is = |t: &str| command(t, &known, Path::new("/no")).map(|c| c.0);
        for t in ["test_a", "Cuenta::test_a", "tests/test_x.py::Cuenta::test_a", "tests.test_x.Cuenta.test_a"] {
            assert_eq!(is(t).as_deref(), Some("orden Cuenta::test_a"), "{t}");
        }
        assert_eq!(
            (is("suma").as_deref(), is("tests::suma").as_deref(), is("Meter y sacar").as_deref()),
            (Some("orden a::tests::suma"), Some("orden a::tests::suma"), Some("orden Meter y sacar"))
        );
        assert_eq!((is("ma"), is("nada"), is("otro.py::test_a")), (None, None, None));
    }

    fn app(tag: &str) -> (App, egui::Context, PathBuf) {
        let d = std::env::temp_dir().join(format!("cid-plan-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let d = d.canonicalize().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, d.clone(), 1);
        app.settings.ask_trust = false;
        app.settings.agent_plan = true;
        (app, ctx, d)
    }

    #[test]
    fn se_guarda_al_aprobarlo() {
        let (mut app, _, d) = app("guarda");
        let file = d.join(FILE);
        // Sin objetivos y donde Cid no ha puesto su guía, no se guarda nada.
        app.plan_save("# Plan\n\nCambiar una cosa.");
        assert!(!d.join(".cid").exists());
        app.plan_save(PLAN);
        let t = std::fs::read_to_string(&file).unwrap();
        assert!(t.starts_with("<!-- ") && t.contains(PLAN.trim()));
        assert_eq!((app.plan.goals.len(), app.plan.done(), app.plan.title.as_str()), (6, 1, "calculadora"));
        // Uno pequeño sin objetivos no se lleva por delante el que hay; con el mismo, nada.
        app.plan_save("# Otro\n\nSin casillas.");
        app.plan_save(PLAN);
        assert_eq!((std::fs::read_to_string(&file).unwrap(), d.join(OLD).exists()), (t.clone(), false));
        // Uno nuevo: el de antes se guarda aparte y lo que quedaba pasa a este.
        app.plan_save("# Segundo\n\n- [ ] Suma y resta · prueba: `otra`\n- [ ] Exporta · prueba: `exporta`\n");
        let old: Vec<_> = std::fs::read_dir(d.join(OLD)).unwrap().flatten().collect();
        assert_eq!((old.len(), std::fs::read_to_string(old[0].path()).unwrap()), (1, t));
        let texts: Vec<&str> = app.plan.goals.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Suma y resta", "Exporta", "Lo de dos pruebas", "En la línea de abajo", "Se ve bien la ventana · prueba: a mano, mirándola", "Solo un nombre"]
        );
        assert_eq!(app.plan.goals[0].tests, ["otra"]);
        let c = app.plan_context().unwrap();
        assert!(c.contains("hechos 0 de 6") && c.contains("\n2. Exporta (prueba: `exporta`)") && !c.contains("\n\n"), "{c}");
        // Apagado en Ajustes, como si no estuviera.
        app.settings.agent_plan = false;
        assert!(app.plan_context().is_none() && !app.plan.there());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Con el panel a la vista, el plan se ve sin haber empezado ningún turno.
    #[test]
    fn se_ve_al_abrir() {
        let (mut app, ctx, d) = app("abrir");
        std::fs::create_dir_all(d.join(".cid")).unwrap();
        std::fs::write(d.join(FILE), "- [ ] Uno · prueba: `uno`\n").unwrap();
        app.agent.open = false;
        app.turn_tick(&ctx);
        assert!(!app.plan.there());
        app.agent.open = true;
        app.turn_tick(&ctx);
        assert_eq!(app.plan.next().map(|g| g.text.as_str()), Some("Uno"));
        // Lo que se cambia a mano, en el siguiente repaso.
        std::fs::write(d.join(FILE), "- [x] Uno · prueba: `uno`\n- [ ] Dos\n").unwrap();
        app.turn_tick(&ctx);
        assert_eq!(app.plan.goals.len(), 1);
        app.plan.looked = Some((d.clone(), Instant::now() - Duration::from_secs(2)));
        app.turn_tick(&ctx);
        assert_eq!(app.plan.next().map(|g| g.text.as_str()), Some("Dos"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Solo se marca lo que pasa, y lo que deja de pasar se desmarca.
    #[cfg(unix)]
    #[test]
    fn se_marcan_solas() {
        let (mut app, ctx, d) = app("marca");
        std::fs::create_dir_all(d.join(".cid")).unwrap();
        let plan = "- [x] Uno · prueba: `./uno.sh`\n- [ ] Dos · prueba: `test -f dos`\n- [ ] Tres · prueba: `tres`\n- [ ] Cuatro\n- [ ] Cinco · prueba: `test -f cinco`\n";
        std::fs::write(d.join(FILE), plan).unwrap();
        std::fs::write(d.join("uno.sh"), "#!/bin/sh\necho roto; exit 3\n").unwrap();
        std::fs::set_permissions(d.join("uno.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::write(d.join("dos"), "").unwrap();
        app.plan_begin();
        // El agente marca por su cuenta dos que no pasan, y quita uno.
        std::fs::write(
            d.join(FILE),
            plan.replace("[ ] Tres", "[x] Tres").replace("[ ] Cuatro", "[x] Cuatro").replace("- [ ] Cinco · prueba: `test -f cinco`\n", ""),
        )
        .unwrap();
        app.plan_look(true);
        let seen = app.plan_check(app.plan.goals.clone(), vec![], &ctx).wait().unwrap();
        assert_eq!(
            seen.iter().map(|s| std::mem::discriminant(&s.1)).collect::<Vec<_>>(),
            [Seen::Fail(vec![]), Seen::Pass, Seen::Missing(String::new()), Seen::Bare].iter().map(std::mem::discriminant).collect::<Vec<_>>()
        );
        let (broken, wrote) = app.plan_apply(&seen);
        assert!(wrote && broken.unwrap().iter().any(|l| l == "roto"));
        assert!(app.plan_settle());
        assert_eq!(
            std::fs::read_to_string(d.join(FILE)).unwrap(),
            "- [ ] Uno · prueba: `./uno.sh`\n- [x] Dos · prueba: `test -f dos`\n- [ ] Tres · prueba: `tres`\n- [ ] Cuatro\n"
        );
        let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            app.plan.told,
            Told { new: v(&["Dos"]), lost: v(&["Uno"]), fake: v(&["Tres", "Cuatro"]), gone: vec![], cut: v(&["Cinco"]), swapped: vec![] }
        );
        let r = app.plan_report(&seen);
        assert!(
            r.starts_with("Hechos 1 de 4") && r.contains("1. Uno — no pasa (prueba: `./uno.sh`):") && r.contains("`tres`") && r.contains("El siguiente: Uno"),
            "{r}"
        );
        // Lo que marca el usuario vale, y lo ya dicho por la comprobación también.
        app.plan_act(PlanAct::Toggle("Cuatro".into()), &ctx);
        assert!(!app.plan_settle() && app.plan.goals[3].done);
        let seen = app.plan_check(vec![app.plan.goals[2].clone()], vec![("mod::tres".into(), true)], &ctx).wait().unwrap();
        assert_eq!(seen[0].1, Seen::Pass);
        // Una prueba que ya no está no quita la marca, pero se dice.
        app.plan_begin();
        std::fs::write(d.join(FILE), "- [x] Dos · prueba: `se_fue`\n").unwrap();
        app.plan.before[1].done = true;
        app.plan_look(true);
        let seen = app.plan_check(app.plan.goals.clone(), vec![], &ctx).wait().unwrap();
        assert_eq!(app.plan_apply(&seen), (None, false));
        assert_eq!((app.plan.told.gone.clone(), app.plan.goals[0].done), (v(&["Dos"]), true));
        let _ = std::fs::remove_dir_all(&d);
    }
}
