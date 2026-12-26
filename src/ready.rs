//! «¿Está listo para Cid?»: mira de verdad si Cid compila, prueba, ejecuta y
//! depura el proyecto abierto, y dice qué falta. No lo deduce de los ficheros:
//! lanza cada cosa. Lo usa el usuario (con un botón para que el agente arregle
//! lo que falte) y el agente cuando termina de configurar un proyecto
//! (`project_ready`, en `edmcp.rs`).
//!
//! El programa se lanza unos segundos en una terminal que no se ve y, si se
//! puede, en la pantalla aparte (`screen.rs`). Con gdb se arranca hasta `main`.

use crate::agent::Snip;
use crate::app::App;
use crate::check::Proc;
use crate::i18n::tr;
use crate::job::Job;
use crate::target::{Kind, Target};
use crate::trial::{End, Trial};
use crate::widgets::Icon;
use egui::{FontId, RichText};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Wait,
    Busy,
    Good,
    /// Conviene saberlo, pero no es cosa del proyecto (falta un programa).
    Note,
    Warn,
    Bad,
    /// No tiene sentido mirarlo.
    Skip,
}

#[derive(Clone, Debug)]
pub struct Row {
    name: &'static str,
    pub mark: Mark,
    pub text: String,
    /// Lo que ha salido, si ha ido mal.
    out: Vec<String>,
}

const CHECK: usize = 0;
const RUN: usize = 1;
const DEBUG: usize = 2;
const CODE: usize = 3;
const CLEAN: usize = 4;
const GUIDE: usize = 5;
const NAMES: [&str; 6] = ["Se compila y se prueba", "Se ejecuta", "Se depura", "Los errores al escribir", "Lo que se genera", "La guía para el agente"];

type Said = (Mark, String);

enum Work {
    Check(Proc),
    /// El programa, unos segundos en marcha.
    Run(Trial),
    Rest(Job<Vec<(usize, Said)>>),
    Done,
}

pub struct Ready {
    pub rows: Vec<Row>,
    work: Work,
    /// La ventanita está a la vista.
    show: bool,
    /// El agente está esperando el resultado.
    pub asked: bool,
}

impl Ready {
    pub fn done(&self) -> bool {
        matches!(self.work, Work::Done)
    }

    fn set(&mut self, i: usize, (mark, text): Said, out: Vec<String>) {
        let r = &mut self.rows[i];
        (r.mark, r.text, r.out) = (mark, text, out);
    }

    /// Lo que hay que arreglar en el proyecto.
    fn missing(&self) -> Vec<&Row> {
        self.rows.iter().filter(|r| matches!(r.mark, Mark::Bad | Mark::Warn)).collect()
    }

    /// Para el agente.
    pub fn report(&self) -> String {
        let mut t = match self.missing().len() {
            0 => "El proyecto está listo para Cid.".to_string(),
            1 => "Falta una cosa para que el proyecto esté listo para Cid.".to_string(),
            n => format!("Faltan {n} cosas para que el proyecto esté listo para Cid."),
        };
        for r in &self.rows {
            let mark = match r.mark {
                Mark::Good => "bien",
                Mark::Note => "aviso",
                Mark::Warn => "falta",
                Mark::Bad => "MAL",
                _ => "sin mirar",
            };
            t.push_str(&format!("\n- {} [{mark}]: {}", r.name, r.text));
        }
        for r in self.missing().iter().filter(|r| !r.out.is_empty()) {
            t.push_str(&format!("\n\nLo que ha salido en «{}»:\n{}", r.name, crate::aiact::tail(&r.out, 60)));
        }
        t
    }
}

// ---- qué se dice de cada cosa ----

fn guide(root: &Path) -> Said {
    let t = std::fs::read_to_string(root.join(crate::guide::FILE)).unwrap_or_default();
    if t.trim().is_empty() {
        (Mark::Warn, "No tiene AGENTS.md: el agente empieza sin saber cómo se trabaja en él".into())
    } else if t.lines().any(|l| matches!(l.trim(), "- Qué es:" | "- What it is:")) {
        (Mark::Warn, "AGENTS.md está sin rellenar: qué es, cómo se compila y cómo se ejecuta".into())
    } else {
        (Mark::Good, "AGENTS.md dice cómo se trabaja en él".into())
    }
}

fn checked(code: Option<i32>, out: &[String]) -> Said {
    let tests = crate::check::count(out);
    match (code, tests) {
        (Some(0), Some((n, _))) if n > 0 => (Mark::Good, if n == 1 { "Compila y pasa su prueba".into() } else { format!("Compila y pasan sus {n} pruebas") }),
        (Some(0), _) => (Mark::Warn, "Compila, pero no se ve que pase ninguna prueba".into()),
        (None, _) => (Mark::Bad, "La comprobación no acaba nunca".into()),
        (Some(126 | 127), _) => (Mark::Bad, "Falta un programa para comprobarlo".into()),
        (_, Some((ok, bad))) if bad > 0 => (Mark::Bad, format!("Fallan {bad} de sus {} pruebas", ok + bad)),
        (Some(c), _) => (Mark::Bad, format!("No compila o fallan sus pruebas (código {c})")),
    }
}

fn ran(code: i32, out: &[String]) -> Said {
    match code {
        0 => (Mark::Good, "Se ejecuta y acaba bien".into()),
        126 | 127 => (Mark::Bad, "No se encuentra el programa".into()),
        c if crate::check::crashed(c, out) => (Mark::Bad, format!("Se rompe al arrancar (código {c})")),
        c => (Mark::Warn, format!("Acaba con el código {c}: ¿necesita argumentos?")),
    }
}

/// Si el ejecutable lleva lo que necesita el depurador para saber las líneas.
pub fn has_debug_info(program: &Path) -> bool {
    let b = std::fs::read(program).unwrap_or_default();
    [&b".debug_info"[..], b".debug_line", b"__debug_info", b".zdebug_info"].iter().any(|n| b.windows(n.len()).any(|w| w == *n))
}

/// Dónde se ha parado gdb con `start`: «Temporary breakpoint 1, main () at a.c:3».
fn stopped_at(out: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let (n, at) = l.strip_prefix("Temporary breakpoint ")?.split_once(", ")?;
        n.parse::<u32>().ok()?;
        let (file, line) = at.rsplit(" at ").next()?.trim().rsplit_once(':')?;
        line.parse::<usize>().ok()?;
        Some(format!("{}:{line}", Path::new(file).file_name()?.to_string_lossy()))
    })
}

fn debugged(t: Option<&Target>, root: &Path) -> Said {
    let have = crate::sys::have;
    let Some(t) = t else { return (Mark::Warn, "No se sabe qué programa hay que depurar: pon en «ejecutar» el programa, no un guion que lo lance".into()) };
    match t.kind {
        Kind::Shell => (Mark::Good, "Es de shell: se sigue línea a línea con bash -x".into()),
        Kind::Python if crate::pyenv::of(&t.dir, root).has("debugpy") => (Mark::Good, "Se depura con debugpy".into()),
        Kind::Python => (Mark::Note, "Para depurar Python hace falta debugpy, y no está".into()),
        Kind::Node if have("node") && crate::debug::js_debug().is_some() => (Mark::Good, "Se depura con js-debug".into()),
        Kind::Node => (Mark::Note, "Para depurar JavaScript hace falta js-debug, y no está".into()),
        Kind::Native => {
            let rel = t.program.strip_prefix(root).unwrap_or(&t.program).display();
            if !t.program.is_file() {
                return (Mark::Bad, format!("Al compilar no aparece el programa donde se esperaba: {rel}"));
            }
            let Some(gdb) = crate::debug::gdb() else {
                return match crate::debug::lldb_dap() {
                    Some(_) => (Mark::Good, "Se depura con lldb".into()),
                    None if have("gdb") => (Mark::Note, "El gdb que hay no sirve para depurar desde Cid: está compilado sin Python".into()),
                    None => (Mark::Note, "No hay con qué depurar: hace falta gdb o lldb".into()),
                };
            };
            if !has_debug_info(&t.program) {
                return (Mark::Warn, "Está compilado sin lo que necesita el depurador (falta -g)".into());
            }
            // De verdad, hasta la primera línea.
            let mut c = crate::sys::command(gdb);
            c.args(["-q", "-nx", "-batch", "-iex", "set debuginfod enabled off", "-ex", "set style enabled off", "-ex", "start"]);
            c.arg("--args").arg(&t.program).args(&t.args).current_dir(&t.dir).env("LC_ALL", "C").stdin(Stdio::null());
            let out = crate::sys::output_limited(&mut c, Duration::from_secs(20), 1 << 20)
                .map(|(o, _)| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            match stopped_at(&out) {
                Some(at) => (Mark::Good, format!("Se depura con gdb (se ha parado en {at})")),
                None => (Mark::Warn, "gdb lo arranca, pero no se para en la primera línea del programa".into()),
            }
        }
    }
}

/// El analizador del lenguaje principal, y si sabe cómo se compila.
fn analysed(root: &Path) -> Said {
    let files = crate::index::project_files(root);
    let count = |exts: &[&str]| files.iter().filter(|f| f.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e))).count();
    let found = [
        (count(&["c", "cpp", "cc", "cxx", "h", "hpp"]), "C y C++", &["clangd"][..]),
        (count(&["rs"]), "Rust", &["rust-analyzer"]),
        (count(&["adb", "ads"]), "Ada", &["ada_language_server"]),
        (count(&["py"]), "Python", &["pyright-langserver", "basedpyright-langserver", "pylsp", "jedi-language-server"]),
        (count(&["sh", "bash"]), "Bash", &["bash-language-server"]),
    ];
    let Some((n, lang, servers)) = found.iter().max_by_key(|f| f.0) else { return (Mark::Skip, String::new()) };
    if *n == 0 {
        return (Mark::Skip, "No hay código que analizar".into());
    }
    let Some(server) = servers.iter().find(|s| crate::sys::have(s)) else {
        return (Mark::Note, format!("Para verlos en {lang} hace falta {}, y no está", servers[0].trim_end_matches("-langserver")));
    };
    let known = ["compile_commands.json", "build/compile_commands.json", "compile_flags.txt"].iter().any(|f| root.join(f).is_file());
    if *server == "clangd" && root.join("CMakeLists.txt").is_file() && !known {
        return (Mark::Warn, "clangd no sabe cómo se compila y puede marcar errores que no lo son: pon CMAKE_EXPORT_COMPILE_COMMANDS".into());
    }
    (Mark::Good, format!("Los da {}", server.trim_end_matches("-langserver")))
}

/// Lo que se colaría en git y es de la compilación.
fn generated(root: &Path, target: Option<&Target>) -> Said {
    const DIRS: &[&str] = &["build", "target", "obj", "dist", "node_modules", "__pycache__", ".venv", "venv", "CMakeFiles"];
    let mut c = crate::sys::command("git");
    c.args(["status", "--porcelain", "-z", "--untracked-files=normal"]).current_dir(root).env("GIT_OPTIONAL_LOCKS", "0").stdin(Stdio::null());
    let Some((o, false)) = crate::sys::output_limited(&mut c, Duration::from_secs(20), 1 << 20).ok().filter(|(o, _)| o.status.success()) else {
        return (Mark::Skip, "No está en git".into());
    };
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let program = target.filter(|t| t.kind == Kind::Native).and_then(|t| t.program.strip_prefix(root).ok()).map(|p| p.to_string_lossy().replace('\\', "/"));
    let bad = |p: &&str| {
        let name = p.trim_end_matches('/').rsplit('/').next().unwrap_or(p);
        (p.ends_with('/') && DIRS.contains(&name))
            || [".o", ".ali", ".pyc", ".gcda", ".gcno"].iter().any(|e| name.ends_with(e))
            || program.as_ref().is_some_and(|g| g == p || (p.ends_with('/') && g.starts_with(*p)))
    };
    let v: Vec<&str> = text.split('\0').filter_map(|l| l.strip_prefix("?? ")).filter(bad).collect();
    match v.as_slice() {
        [] => (Mark::Good, "No se cuela en git".into()),
        v => (Mark::Warn, format!("Se colaría en git: {}. Falta en .gitignore", v.iter().take(4).copied().collect::<Vec<_>>().join(", "))),
    }
}

impl App {
    /// Empieza a mirarlo (si ya se está mirando, se sigue con eso).
    pub fn ready_start(&mut self, show: bool, ctx: &egui::Context) {
        if let Some(r) = self.ready.as_mut().filter(|r| !r.done()) {
            r.show |= show;
            r.asked |= !show;
            return;
        }
        if !self.trusted() {
            // Lo ha pedido él: se le vuelve a preguntar.
            if show && self.dialog.is_none() {
                self.trust = None;
                self.trusted();
            }
            return;
        }
        let rows = NAMES.iter().map(|name| Row { name, mark: Mark::Wait, text: String::new(), out: vec![] }).collect();
        let mut r = Ready { rows, work: Work::Done, show, asked: !show };
        let said = if self.settings.agent_panel { guide(&self.root) } else { (Mark::Skip, "El agente está apagado en Ajustes".into()) };
        r.set(GUIDE, said, vec![]);
        let own = self.project().check_cmd;
        let cmd = Some(own.trim().to_string()).filter(|c| !c.is_empty()).or_else(|| crate::check::command(&self.root, &[]));
        let Some(cmd) = cmd else {
            r.set(CHECK, (Mark::Bad, "Cid no sabe cómo se compila ni cómo se prueba: ponlo en «comprobar», en .cid/proyecto.toml".into()), vec![]);
            self.ready = Some(r);
            self.ready_run(ctx);
            return;
        };
        r.rows[CHECK].mark = Mark::Busy;
        r.rows[CHECK].text = cmd.clone();
        match Proc::spawn(&cmd, &self.root, ctx) {
            Ok(p) => r.work = Work::Check(p),
            Err(e) => r.set(CHECK, (Mark::Bad, e), vec![]),
        }
        let stuck = r.done();
        self.ready = Some(r);
        if stuck {
            self.ready_run(ctx);
        }
    }

    /// Ahora, ejecutarlo.
    fn ready_run(&mut self, ctx: &egui::Context) {
        let cmd = self.run_project_cmd();
        let lib = self.root.join("src/lib.rs").is_file();
        let Some(r) = &mut self.ready else { return };
        let Some((cmd, dir)) = cmd else {
            let said = if lib {
                (Mark::Skip, "Es una biblioteca: no hay nada que ejecutar".into())
            } else {
                (Mark::Bad, "Cid no sabe cómo se ejecuta: ponlo en «ejecutar», en .cid/proyecto.toml".into())
            };
            r.set(RUN, said, vec![]);
            return self.ready_rest(ctx);
        };
        (r.rows[RUN].mark, r.rows[RUN].text) = (Mark::Busy, cmd.clone());
        r.work = Work::Run(Trial::start(cmd, dir, &self.root, ctx));
    }

    /// Lo demás, que se mira en un momento.
    fn ready_rest(&mut self, ctx: &egui::Context) {
        let cmd = self.run_project_cmd();
        let root = self.root.clone();
        let Some(r) = &mut self.ready else { return };
        let ran = matches!(r.rows[RUN].mark, Mark::Good | Mark::Warn | Mark::Bad);
        let lib = r.rows[RUN].mark == Mark::Skip;
        for i in [DEBUG, CODE, CLEAN] {
            r.rows[i].mark = Mark::Busy;
        }
        r.work = Work::Rest(Job::start("si el proyecto está listo", ctx, move |_| {
            let t = cmd.filter(|_| ran).and_then(|(cmd, dir)| crate::target::find(&cmd, &dir));
            let debug = if lib { (Mark::Skip, "Se depuran sus pruebas o quien la use".into()) } else { debugged(t.as_ref(), &root) };
            vec![(DEBUG, debug), (CODE, analysed(&root)), (CLEAN, generated(&root, t.as_ref()))]
        }));
    }

    pub fn ready_tick(&mut self, ctx: &egui::Context) {
        let root = self.root.clone();
        let Some(r) = &mut self.ready else { return };
        if !r.done() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        match &mut r.work {
            Work::Done => {}
            Work::Check(p) => {
                let Some(code) = p.poll() else { return };
                let out = p.text();
                let said = checked(code, &out);
                // Si no compila, lo que sigue fallaría por lo mismo.
                let stop = said.0 == Mark::Bad && crate::check::count(&out).is_none();
                r.set(CHECK, said, out);
                if !stop {
                    return self.ready_run(ctx);
                }
                for i in [RUN, DEBUG] {
                    r.set(i, (Mark::Skip, "Antes hay que arreglar lo de arriba".into()), vec![]);
                }
                r.work = Work::Rest(Job::start("si el proyecto está listo", ctx, move |_| vec![(CODE, analysed(&root)), (CLEAN, generated(&root, None))]));
            }
            Work::Run(t) => {
                let Some(end) = t.poll(ctx) else { return };
                let (said, out) = match end {
                    Err(e) => ((Mark::Bad, e), vec![]),
                    Ok(End::Over(code, out)) => (ran(code, &out), out),
                    Ok(End::Lost(out)) => ((Mark::Bad, "Se ha cerrado sin decir cómo ha acabado".into()), out),
                    Ok(End::Slow(out)) => ((Mark::Warn, "Tarda demasiado en arrancar".into()), out),
                    Ok(End::Up(window, _)) => {
                        ((Mark::Good, if window.is_some() { "Arranca y abre su ventana" } else { "Arranca y sigue en marcha" }.into()), vec![])
                    }
                };
                r.set(RUN, said, out);
                self.ready_rest(ctx);
            }
            Work::Rest(j) => {
                let Some(rows) = j.poll() else { return };
                r.work = Work::Done;
                match rows {
                    Ok(v) => v.into_iter().for_each(|(i, said)| r.set(i, said, vec![])),
                    Err(e) => r.rows.iter_mut().filter(|x| x.mark == Mark::Busy).for_each(|x| (x.mark, x.text) = (Mark::Skip, e.to_string())),
                }
            }
        }
    }

    pub fn ready_ui(&mut self, ctx: &egui::Context) {
        let Some(r) = self.ready.as_ref().filter(|r| r.show) else { return };
        let lk = self.look();
        let (t, s) = (lk.t.clone(), lk.size);
        let (done, missing) = (r.done(), r.missing().len());
        let (mut close, mut fix, mut again, mut open) = (false, false, false, None);
        let cli = self.agent.is_cli() && self.settings.agent_panel;
        let frame = egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(10.0).inner_margin(16.0);
        let modal = egui::Modal::new(egui::Id::unique("ready")).frame(frame).show(ctx, |ui| {
            ui.set_width((s * 40.0).min(ctx.content_rect().width() * 0.86));
            let bold = |k: f32| FontId::new(s * k, egui::FontFamily::Name("ui-bold".into()));
            let head = match (done, missing) {
                (false, _) => tr("¿Está listo para Cid?").into_owned(),
                (true, 0) => tr("El proyecto está listo para Cid").into_owned(),
                (true, 1) => tr("Falta una cosa para que esté listo").into_owned(),
                (true, n) => tr(&format!("Faltan {n} cosas para que esté listo")).into_owned(),
            };
            ui.label(RichText::new(head).font(bold(1.15)).color(t.fg));
            ui.add_space(8.0);
            for (i, row) in r.rows.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (icon, col) = match row.mark {
                        Mark::Good => (Some(Icon::Check), t.green),
                        Mark::Note => (Some(Icon::Info), t.muted),
                        Mark::Warn => (Some(Icon::Info), t.warn),
                        Mark::Bad => (Some(Icon::Close), t.red),
                        Mark::Wait | Mark::Skip | Mark::Busy => (None, t.muted),
                    };
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(s * 1.15), egui::Sense::hover());
                    match icon {
                        Some(ic) => crate::widgets::draw_icon(ui.painter(), rect.shrink(1.5), ic, col, col),
                        None if row.mark == Mark::Busy => egui::Spinner::new().color(t.accent).paint_at(ui, rect),
                        None => drop(ui.painter().circle_filled(rect.center(), s * 0.18, col)),
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(tr(row.name)).font(bold(1.0)).color(t.fg));
                        if !row.text.is_empty() {
                            // Mientras se mira, la orden que se está lanzando.
                            let busy = row.mark == Mark::Busy;
                            let font = if busy { FontId::monospace(s * 0.85) } else { FontId::proportional(s * 0.95) };
                            let text = if busy { row.text.clone() } else { tr(&row.text).into_owned() };
                            ui.add(egui::Label::new(RichText::new(text).font(font).color(t.muted)).wrap());
                        }
                        if !row.out.is_empty() && matches!(row.mark, Mark::Bad | Mark::Warn) {
                            let l = ui.add(
                                egui::Label::new(RichText::new(tr("Ver lo que ha salido")).font(FontId::proportional(s * 0.92)).color(t.accent))
                                    .sense(egui::Sense::click()),
                            );
                            if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                open = Some(i);
                            }
                        }
                    });
                });
                ui.add_space(6.0);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                use crate::aiedit::cbtn;
                if done && missing > 0 && cli {
                    fix = cbtn(ui, "Que lo arregle el agente", &t, s, true, !self.agent.running);
                }
                if done {
                    again = cbtn(ui, "Volver a mirar", &t, s, missing > 0 && !cli, true);
                }
                close = cbtn(ui, if done { "Cerrar" } else { "Dejarlo" }, &t, s, done && missing == 0, true);
            });
        });
        close |= modal.should_close();
        if let Some(i) = open {
            let text = self.ready.as_ref().map(|r| r.rows[i].out.join("\n")).unwrap_or_default();
            self.open_scratch(&tr("Lo que ha salido"), &text);
            close = true;
        }
        if fix {
            self.ready_fix(ctx);
            close = true;
        }
        if again {
            self.ready = None;
            self.ready_start(true, ctx);
        } else if close {
            // Si el agente está esperando, solo se quita de la vista.
            match &mut self.ready {
                Some(r) if r.asked && !r.done() => r.show = false,
                r => *r = None,
            }
        }
    }

    /// Le manda al agente lo que falta, con lo que ha salido.
    fn ready_fix(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.ready else { return };
        let label = tr("Si está listo para Cid").into_owned();
        let snip = Snip { label: label.clone(), rel: label, lines: (0, 0), lang: String::new(), text: r.report() };
        let mut text =
            tr("Deja este proyecto listo para Cid: arregla lo que falta sin cambiar lo que hace el programa. Al acabar, compruébalo con project_ready.")
                .into_owned();
        // Sin guía no sabría cómo se configura.
        if r.rows[GUIDE].mark == Mark::Warn && self.guide_create().is_some() {
            text = format!("{text} {}", tr("Rellena también AGENTS.md."));
        }
        if !self.agent.open {
            self.toggle_agent();
        }
        self.send_apart(text, Some(snip), None, false, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(t: &str) -> Vec<String> {
        t.lines().map(str::to_string).collect()
    }

    #[test]
    fn lo_que_se_dice() {
        assert_eq!(checked(Some(0), &l("100% tests passed out of 3")).1, "Compila y pasan sus 3 pruebas");
        assert_eq!(checked(Some(0), &l("todo bien")).0, Mark::Warn);
        assert_eq!(checked(Some(8), &l("80% tests passed, 1 tests failed out of 5")), (Mark::Bad, "Fallan 1 de sus 5 pruebas".into()));
        assert_eq!((checked(Some(2), &l("error: x")).0, checked(None, &[]).0), (Mark::Bad, Mark::Bad));
        assert_eq!((ran(0, &[]).0, ran(2, &l("uso: x")).0, ran(139, &[]).0, ran(127, &[]).0), (Mark::Good, Mark::Warn, Mark::Bad, Mark::Bad));
        let out = "Temporary breakpoint 1 at 0x1139: file src/a.c, line 3.\n\nTemporary breakpoint 1, main () at src/a.c:3\n3\tint main(void) {\n";
        assert_eq!(stopped_at(out).as_deref(), Some("a.c:3"));
        assert_eq!(stopped_at("Temporary breakpoint 1, 0x0000555 in main ()\n"), None);
    }
}
