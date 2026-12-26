//! Lanzar un momento el programa del proyecto sin que se vea: en una terminal
//! que no sale en el panel y, si se puede, en la pantalla aparte
//! (`screen.rs`). Sirve para saber si arranca (`ready.rs`) y para tener una
//! captura suya (`snaps.rs`). Al soltarlo se para, con todo lo que ha lanzado.

use crate::drive::Stage;
use crate::i18n::tr;
use crate::job::{self, Job, Stop};
use crate::terminal::TermPane;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Lo que se deja en marcha para ver que no se rompe al arrancar.
const TRY: Duration = Duration::from_secs(3);
/// Lo más que se espera a que arranque (antes puede tener que compilarse).
const START: Duration = Duration::from_secs(180);

/// En qué ha quedado, con lo que ha escrito.
pub enum End {
    /// Ha acabado, con este código.
    Over(i32, Vec<String>),
    /// Se ha cerrado sin decir cómo.
    Lost(Vec<String>),
    /// Sigue en marcha. Si ha abierto una ventana, cómo es (PNG; vacío si aquí
    /// no se pueden hacer capturas).
    Up(Option<Vec<u8>>, Vec<String>),
    /// No acaba de arrancar.
    Slow(Vec<String>),
}

enum Work {
    /// La pantalla aparte tarda un momento.
    Stage(Job<Result<Stage, String>>),
    Run(Box<Run>),
}

struct Run {
    term: TermPane,
    pid: u32,
    stage: Stage,
    since: Instant,
    looked: Option<Instant>,
    /// Cuándo se ha visto el programa ya en marcha (y no compilándose).
    up: Option<Instant>,
    window: Option<Job<Option<Vec<u8>>>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        crate::procs::kill_family(self.pid);
    }
}

pub struct Trial {
    cmd: String,
    dir: PathBuf,
    root: PathBuf,
    work: Work,
}

impl Trial {
    pub fn start(cmd: String, dir: PathBuf, root: &Path, ctx: &egui::Context) -> Self {
        let stage = Job::start("pantalla aparte", ctx, |_| if crate::screen::can_hide() { Stage::hidden() } else { Ok(Stage::default()) });
        Self { cmd, dir, root: root.to_path_buf(), work: Work::Stage(stage) }
    }

    /// El programa ya está compilado y en marcha.
    pub fn started(&self) -> bool {
        matches!(&self.work, Work::Run(r) if r.up.is_some())
    }

    /// En qué ha quedado, cuando se sabe. `Err` si no se ha podido lanzar.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<End, String>> {
        let run = match &mut self.work {
            Work::Stage(j) => {
                let stage = job::flat::<_, String>(j.poll()?).unwrap_or_default();
                let shell = crate::run::in_terminal(&format!("{}{}", stage.place.shell_env(), self.cmd), false);
                let term = match TermPane::with_command(ctx, &self.dir, Some(shell)) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e.to_string())),
                };
                let Some(pid) = term.pid else { return Some(Err(tr("No se ha podido lanzar").into_owned())) };
                self.work = Work::Run(Box::new(Run { term, pid, stage, since: Instant::now(), looked: None, up: None, window: None }));
                return None;
            }
            Work::Run(r) => r,
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        if run.looked.is_some_and(|l| l.elapsed() < Duration::from_millis(200)) {
            return None;
        }
        run.looked = Some(Instant::now());
        run.term.tick();
        let lines = run.term.recent(400);
        if let Some((at, code)) = crate::turn::ended(&lines, &tr("terminado, código")) {
            return Some(Ok(End::Over(code, lines[..at].to_vec())));
        }
        if run.term.exited {
            return Some(Ok(End::Lost(lines)));
        }
        if let Some(w) = &run.window {
            return Some(Ok(End::Up(w.poll()?.unwrap_or_default(), lines)));
        }
        // Seguido: al compilar se puede lanzar algo del proyecto un momento.
        run.up = is_up(run.pid, &self.root, run.since).then(|| run.up.unwrap_or_else(Instant::now));
        match run.up {
            Some(up) if up.elapsed() > TRY => {
                let (stage, pid) = (run.stage.clone(), run.pid);
                run.window = Some(Job::start("la ventana del programa", ctx, move |_| photo(&stage, pid)));
            }
            None if run.since.elapsed() > START => return Some(Ok(End::Slow(lines))),
            _ => {}
        }
        None
    }
}

/// La ventana del programa (lo que ve el agente: ver `Place::view`), si tiene.
fn photo(stage: &Stage, pid: u32) -> Option<Vec<u8>> {
    let win = stage.place.view(pid)?;
    let png = stage.place.capture(Some(&win), false).and_then(|p| crate::shot::finish(&p, &[]));
    Some(png.map(|p| p.0).unwrap_or_default())
}

/// Espera a que el programa que se acaba de lanzar esté en marcha y enseñe su
/// ventana, y devuelve cómo es. Nada, si no la tiene (o si otra la tapa: se
/// vería lo que no es). Tarda: no en el hilo que dibuja.
pub fn watch(stage: &Stage, pid: u32, root: &Path, stop: &Stop) -> Option<Vec<u8>> {
    /// Lo que se le deja para dibujarse, y para abrir la ventana.
    const DRAW: Duration = Duration::from_millis(1500);
    const OPEN: Duration = Duration::from_secs(8);
    let since = Instant::now();
    let mut up = None;
    loop {
        std::thread::sleep(Duration::from_millis(400));
        if stop.asked() || since.elapsed() > Duration::from_secs(600) {
            return None;
        }
        up = is_up(pid, root, since).then(|| up.unwrap_or_else(Instant::now));
        let Some(at) = up.filter(|u| u.elapsed() > DRAW) else { continue };
        if stage.place.view(pid).is_some_and(|w| !stage.place.under(&w, pid)) {
            return photo(stage, pid).filter(|p| !p.is_empty());
        }
        if at.elapsed() > OPEN {
            return None;
        }
    }
}

/// Si entre lo lanzado ya está el programa, y no solo quien lo compila.
#[cfg(target_os = "linux")]
fn is_up(pid: u32, root: &Path, _since: Instant) -> bool {
    /// Los que solo preparan el programa.
    const BUILD: &[&str] = &[
        "cc",
        "gcc",
        "g++",
        "c++",
        "clang",
        "clang++",
        "cc1",
        "cc1plus",
        "as",
        "ld",
        "lld",
        "mold",
        "ar",
        "ranlib",
        "collect2",
        "lto1",
        "lto-wrapper",
        "ccache",
        "sccache",
        "make",
        "gmake",
        "cmake",
        "ctest",
        "ninja",
        "meson",
        "pkg-config",
        "cargo",
        "rustc",
        "gprbuild",
        "gprbind",
        "gprlib",
        "gprconfig",
        "gnatmake",
        "gnatbind",
        "gnatlink",
        "gnat1",
        "alr",
        "go",
        "compile",
        "link",
        "javac",
        "tsc",
        "npm",
        "pip",
        "git",
        "curl",
    ];
    let tree = crate::procs::tree(pid);
    let (mut other, mut building) = (false, false);
    for (p, _) in tree.iter().skip(1) {
        let dir = PathBuf::from(format!("/proc/{p}"));
        let Ok(exe) = std::fs::read_link(dir.join("exe")) else { continue };
        // Lo compilado del proyecto (los `build-script` de cargo no cuentan).
        if exe.starts_with(root) {
            if !exe.to_string_lossy().contains("build-script") {
                return true;
            }
            building = true;
            continue;
        }
        let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Un intérprete con un fichero del proyecto.
        let shell = ["bash", "dash", "sh", "zsh", "fish"].contains(&name.as_str());
        if shell || ["python", "node", "java", "lua", "ruby", "perl"].iter().any(|i| name.starts_with(i)) {
            let cwd = std::fs::read_link(dir.join("cwd")).unwrap_or_default();
            let cmd = std::fs::read(dir.join("cmdline")).unwrap_or_default();
            let own = |a: &[u8]| {
                let f = cwd.join(&*String::from_utf8_lossy(a));
                f.starts_with(root) && f.is_file()
            };
            if cmd.split(|b| *b == 0).skip(1).take(4).filter(|a| !a.is_empty() && a[0] != b'-').any(own) {
                return true;
            }
        }
        // Otro cualquiera que ya no está lanzando nada: `love .`, un `.jar`…
        if !shell && !tree.iter().any(|x| x.1 == *p) {
            // (los de una máquina cruzada son «arm-none-eabi-gcc», y hay «gcc-15»)
            let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
            let builds =
                BUILD.contains(&name.as_str()) || BUILD.contains(&base) || BUILD.iter().any(|b| base.ends_with(&format!("-{b}"))) || name.starts_with("ld.");
            if builds {
                building = true;
            } else {
                other = true;
            }
        }
    }
    other && !building
}

/// Donde no se sabe qué ha lanzado, se le deja un rato.
#[cfg(not(target_os = "linux"))]
fn is_up(_pid: u32, _root: &Path, since: Instant) -> bool {
    since.elapsed() > Duration::from_secs(20)
}
