//! La guía del proyecto para el agente (`AGENTS.md`): cómo se comprueba, qué
//! herramientas de Cid tiene y cómo se configura para que Cid lo compile y lo
//! pruebe. Se crea con el proyecto (`idea.rs`) o desde «Preparar el proyecto
//! para el agente». `CLAUDE.md` solo apunta a ella, para que haya una.
//!
//! Que cada programa la lea por su cuenta depende de él, así que Cid se la da
//! además con el primer mensaje de cada conversación.

use crate::app::App;
use crate::i18n::tr;
use std::path::Path;

pub const FILE: &str = "AGENTS.md";
const ES: &str = include_str!("../assets/guia/es.md");
const EN: &str = include_str!("../assets/guia/en.md");
/// Una más larga no se copia en el mensaje: se le dice que la lea.
const MAX: usize = 16_000;

/// El texto del fichero («» si no está).
fn read(p: &Path) -> Result<String, String> {
    match std::fs::read(p) {
        Ok(b) => String::from_utf8(b).map_err(|_| format!("{}: no es texto UTF-8", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// Deja la guía en el proyecto: lo que ya hubiera en los dos ficheros se
/// queda como está y lo que falte va detrás. Dice si ha cambiado algo.
pub fn create(root: &Path, english: bool) -> Result<bool, String> {
    let add = |name: &str, old: &str, new: &str| {
        // Se escribe donde apunte, si es un enlace.
        let file = root.join(name);
        let real = std::fs::canonicalize(&file).unwrap_or(file);
        let text = if old.trim().is_empty() { new.to_string() } else { format!("{}\n\n{new}", old.trim_end()) };
        crate::fsutil::write_atomic(&real, text.as_bytes()).map_err(|e| format!("{name}: {e}"))
    };
    let mut done = false;
    let old = read(&root.join(FILE))?;
    if !["## Trabajar con Cid", "## Working with Cid"].iter().any(|h| old.contains(h)) {
        add(FILE, &old, if english { EN } else { ES })?;
        done = true;
    }
    // Se lee después: puede ser un enlace al otro.
    let claude = root.join("CLAUDE.md");
    let same = std::fs::canonicalize(&claude).is_ok_and(|c| std::fs::canonicalize(root.join(FILE)).is_ok_and(|a| a == c));
    let old = read(&claude)?;
    if !same && !old.contains("@AGENTS.md") {
        add("CLAUDE.md", &old, "@AGENTS.md\n")?;
        done = true;
    }
    Ok(done)
}

/// Lo que se le dice al agente antes de su primer mensaje; `None` sin guía.
pub fn context(root: &Path) -> Option<String> {
    let text = read(&root.join(FILE)).ok().filter(|t| !t.trim().is_empty())?;
    if text.len() > MAX {
        return Some(format!("Antes de ejecutar nada, lee entero {FILE}, la guía de este proyecto, y síguela."));
    }
    // Sin líneas en blanco: el contexto es un solo párrafo (ver `strip_context`).
    let text = text.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n");
    Some(format!("La guía de este proyecto ({FILE}). Síguela desde ahora, antes de ejecutar nada:\n<guia>\n{text}\n</guia>"))
}

/// La orden que el proyecto dice en `.cid/proyecto.toml`.
fn own(root: &Path, es: &str, en: &str) -> Option<String> {
    let t = std::fs::read_to_string(root.join(".cid/proyecto.toml")).ok()?.parse::<toml::Table>().ok()?;
    let v = t.get(es).or_else(|| t.get(en))?.as_str()?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

pub fn own_check(root: &Path) -> Option<String> {
    own(root, "comprobar", "check")
}

pub fn own_run(root: &Path) -> Option<String> {
    own(root, "ejecutar", "run")
}

impl App {
    /// Crea la guía en la carpeta abierta. `None` si no se ha podido.
    pub fn guide_create(&mut self) -> Option<bool> {
        for name in [FILE, "CLAUDE.md"] {
            let file = self.root.join(name);
            if self.docs.iter().any(|d| d.path.as_ref() == Some(&file) && d.dirty()) {
                self.say(tr(&format!("Guarda antes {name}: tiene cambios")).into_owned(), true);
                return None;
            }
        }
        match create(&self.root, crate::i18n::english()) {
            Ok(new) => {
                self.watch.last_check = None;
                self.explorer.refresh();
                self.kit_refresh();
                Some(new)
            }
            Err(e) => {
                self.say(e, true);
                None
            }
        }
    }

    /// «Preparar el proyecto para el agente»: la guía, a la vista, y en la
    /// caja lo que hay que pedirle para que la rellene (lo manda el usuario).
    pub fn guide_prepare(&mut self) {
        let Some(new) = self.guide_create() else { return };
        self.actions.push(crate::app::Action::OpenAt(self.root.join(FILE), 0, 0));
        if !self.agent.open {
            self.toggle_agent();
        }
        if self.agent.input.trim().is_empty() {
            self.agent.input = tr("Lee AGENTS.md, rellena lo de este proyecto y déjalo configurado para que Cid lo compile, lo pruebe y lo ejecute. Compruébalo con sus herramientas.").into_owned();
        }
        self.agent.focus_input = true;
        self.say(tr(if new { "Guía creada: manda el mensaje para que el agente la rellene" } else { "El proyecto ya tenía la guía" }).into_owned(), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("cid-guia-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn crea_sin_pisar() {
        let d = dir("crea");
        let get = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
        assert!(context(&d).is_none());
        assert_eq!(create(&d, false), Ok(true));
        assert_eq!((get(FILE).as_str(), get("CLAUDE.md").as_str()), (ES, "@AGENTS.md\n"));
        assert_eq!(create(&d, true), Ok(false));
        // Lo que ya había se queda, delante.
        std::fs::write(d.join(FILE), "# Lo mío\n").unwrap();
        std::fs::write(d.join("CLAUDE.md"), "## Preferencias\n\n- sin boost\n").unwrap();
        assert_eq!(create(&d, true), Ok(true));
        assert!(get(FILE).starts_with("# Lo mío\n\n# Agent guide"));
        assert_eq!(get("CLAUDE.md"), "## Preferencias\n\n- sin boost\n\n@AGENTS.md\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn claude_enlazado() {
        let d = dir("enlace");
        std::fs::write(d.join(FILE), "# Lo mío\n").unwrap();
        std::os::unix::fs::symlink(FILE, d.join("CLAUDE.md")).unwrap();
        assert_eq!(create(&d, false), Ok(true));
        assert!(d.join("CLAUDE.md").is_symlink());
        assert!(!std::fs::read_to_string(d.join(FILE)).unwrap().contains("@AGENTS.md"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn lo_que_se_le_dice() {
        let d = dir("dice");
        for t in [ES, EN] {
            std::fs::write(d.join(FILE), t).unwrap();
            let c = context(&d).unwrap();
            assert!(c.contains("run_tests") && !c.contains("\n\n"));
            // El ejemplo del plan lo entiende Cid.
            let g = crate::plan::goals(t);
            assert_eq!(g.len(), 2);
            assert!(g.iter().all(|g| g.tests.len() == 1) && t.contains(crate::plan::FILE));
        }
        std::fs::write(d.join(FILE), "a".repeat(MAX + 1)).unwrap();
        assert!(context(&d).unwrap().len() < 200);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Los ejemplos de la guía los entiende Cid.
    #[test]
    fn los_ejemplos_valen() {
        let d = dir("toml");
        std::fs::create_dir_all(d.join(".cid")).unwrap();
        for t in [ES, EN] {
            let b: Vec<&str> = t.split("```toml\n").skip(1).map(|x| x.split("```").next().unwrap()).collect();
            std::fs::write(d.join(".cid/proyecto.toml"), b[0]).unwrap();
            std::fs::write(d.join(".cid/tareas.toml"), b[1]).unwrap();
            assert!(own_check(&d).unwrap().starts_with("make && "));
            assert!(own_run(&d).unwrap().ends_with("--demo"));
            // Manda sobre lo que se deduce.
            std::fs::write(d.join("Cargo.toml"), "").unwrap();
            assert_eq!(crate::check::command(&d, &[]), own_check(&d));
            assert_eq!(crate::check::run_command(&d), own_run(&d));
            assert_eq!(crate::launch::tasks(&d, None).len(), 1);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Le llega al programa del agente con el primer mensaje, y solo con ese.
    #[cfg(unix)]
    #[test]
    fn llega_al_agente() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("llega").canonicalize().unwrap();
        let (cli, log) = (d.join("claude"), d.join("log"));
        std::fs::write(&cli, format!("#!/bin/sh\nexec cat >> '{}'\n", log.display())).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        create(&d, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, d.clone(), 1);
        app.settings.agent_active = String::new();
        app.settings.agent_cli = cli.to_string_lossy().into_owned();
        // Con lo del equipo ya mirado, va también con el primero.
        let t = std::time::Instant::now();
        while app.kit_context(true).is_none() {
            assert!(t.elapsed() < std::time::Duration::from_secs(30), "no acaba de mirar el equipo");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for (text, k) in [("primero", 1), ("segundo", 2)] {
            app.agent.input = text.into();
            app.send_to_agent(&ctx);
            let t = std::time::Instant::now();
            let sent = loop {
                let l = std::fs::read_to_string(&log).unwrap_or_default();
                if l.contains(text) {
                    break l;
                }
                assert!(t.elapsed() < std::time::Duration::from_secs(20), "no llega: {l}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!(sent.matches("<guia>").count(), 1, "mensaje {k}");
            assert_eq!(sent.matches("Lo que hay en este equipo").count(), 1, "mensaje {k}");
            app.agent.running = false;
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&d);
    }
}
