//! Empezar un proyecto desde una idea: en una carpeta vacía se escribe qué
//! programa se quiere y el agente propone un plan antes de crear nada; al
//! aprobarlo, lo crea y lo deja compilando.

use crate::app::App;
use crate::i18n::tr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const LANGS: &[&str] = &["", "C", "C++", "Rust", "Ada", "Python", "Bash"];

pub struct Idea {
    /// El lenguaje («»: que lo elija el agente).
    pub lang: usize,
    /// Comprobar cada turno y guardar cada avance.
    pub auto: bool,
    /// Los permisos que había antes de ponerse a planear: vuelven al
    /// aprobar el plan.
    mode: Option<String>,
    /// Si la carpeta está vacía, y cuándo se miró.
    empty: Option<(PathBuf, bool, Instant)>,
}

impl Default for Idea {
    fn default() -> Self {
        Idea { lang: 0, auto: true, mode: None, empty: None }
    }
}

/// Sin nada dentro (lo de git y los apuntes para el agente no cuentan).
fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .is_ok_and(|mut r| r.all(|e| e.is_ok_and(|e| matches!(e.file_name().to_str(), Some(".git" | ".gitignore" | "CLAUDE.md" | "AGENTS.md" | ".claude")))))
}

fn context(lang: &str, plan: bool) -> String {
    let goals = if plan { "Acábalo con sus objetivos, de 3 a 8 y en el orden en que se harán, como dice la guía en «El plan». " } else { "" };
    let lang = if lang.is_empty() { "El lenguaje, el que mejor le vaya: dilo en el plan y por qué.".to_string() } else { format!("El lenguaje: {lang}.") };
    format!(
        "La carpeta del proyecto está vacía y el usuario quiere empezar un programa desde la idea que escribe en este mensaje. {lang}\n\
         Antes de crear nada, propón un plan corto: qué hará la primera versión (la más pequeña que ya sirva), qué ficheros tendrá y qué dejas para después. {goals}Si falta algo importante que solo él puede decidir, pregúntaselo.\n\
         Al empezar, Cid ha dejado en la carpeta AGENTS.md (y CLAUDE.md, que apunta a él): es la guía de cómo se trabaja aquí, y manda. \
         Cuando apruebe el plan, créalo con la herramienta de construcción habitual de ese lenguaje, un .gitignore, un README breve con cómo se compila y se ejecuta, y al menos una prueba automática de lo principal. \
         Usa solo lo que ya esté instalado (compruébalo) y no instales nada sin preguntar. Configúralo como dice la guía para que Cid sepa comprobarlo y ejecutarlo, y rellena en ella «Este proyecto» quitando los lenguajes que no use. Acaba solo cuando compile, pasen las pruebas y lo hayas ejecutado una vez, con las herramientas de Cid si las tienes."
    )
}

impl App {
    /// Se puede empezar desde una idea: carpeta vacía y conversación nueva.
    pub fn idea_ready(&mut self) -> bool {
        if !self.agent.msgs.is_empty() || !self.agent.is_cli() || self.agent.session.is_some() {
            return false;
        }
        match &self.idea.empty {
            Some((d, e, at)) if *d == self.root && at.elapsed() < Duration::from_secs(2) => *e,
            _ => {
                let e = is_empty(&self.root);
                self.idea.empty = Some((self.root.clone(), e, Instant::now()));
                e
            }
        }
    }

    /// Al mandar el primer mensaje en una carpeta vacía: lo prepara todo y
    /// devuelve lo que hay que decirle al agente además de la idea.
    pub fn idea_start(&mut self) -> Option<String> {
        self.idea.empty = None;
        if !self.idea_ready() {
            return None;
        }
        self.idea.empty = None;
        if self.idea.auto {
            // Se le pregunta a git: lo que sabe el panel puede ser aún de la
            // carpeta de antes.
            if crate::fsutil::have("git") && crate::git::git(&self.root, &["rev-parse", "--is-inside-work-tree"]).is_err() {
                match crate::git::git(&self.root, &["init", "-q"]) {
                    Ok(_) => {
                        // Ya, para que el primer turno tenga su punto de control.
                        self.git.repo = Some(self.root.clone());
                        self.git_op(crate::git::GitOp::Refresh);
                    }
                    Err(e) => self.say(e, true),
                }
            }
            self.set_project(|p| {
                p.check = Some(true);
                p.commits = true;
                p.shots = crate::screen::can_hide();
            });
        }
        // Después de git (si lo hay): entra en el primer punto de control.
        self.guide_create();
        if self.settings.agent_permission != "plan" {
            self.idea.mode = Some(self.settings.agent_permission.clone());
            self.set_agent_mode("plan");
        }
        Some(context(LANGS[self.idea.lang.min(LANGS.len() - 1)], self.settings.agent_plan))
    }

    /// Se ha aprobado el plan (o ya no hace falta): los permisos de antes.
    pub fn idea_planned(&mut self) {
        if let Some(m) = self.idea.mode.take() {
            // Si los ha cambiado el usuario mientras tanto, los suyos.
            if matches!(self.settings.agent_permission.as_str(), "plan" | "default") {
                self.set_agent_mode(&m);
            }
        }
    }

    /// Lo que se ve en el panel antes de escribir la idea.
    pub fn idea_ui(&mut self, ui: &mut egui::Ui, area: egui::Rect, lk: &crate::widgets::Look) {
        use egui::RichText;
        let (t, s) = (&lk.t, lk.size);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)));
        ui.label(RichText::new(tr("Empieza desde una idea")).font(crate::widgets::ui_bold(s * 1.1)).color(t.fg));
        ui.add(
            egui::Label::new(
                RichText::new(tr("La carpeta está vacía. Escribe abajo qué programa quieres: te propondrá un plan y, cuando lo apruebes, lo creará."))
                    .font(crate::widgets::ui_font(s * 0.9))
                    .color(t.muted),
            )
            .wrap(),
        );
        ui.add_space(8.0);
        // Una fila que se parte sola, centrada a ojo por la izquierda.
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
            for (i, l) in LANGS.iter().enumerate() {
                let on = self.idea.lang == i;
                let (fill, fg) = if on { (t.accent, t.on_accent) } else { (t.raised, t.fg) };
                let name = if l.is_empty() { tr("Que elija él") } else { (*l).into() };
                if ui.add(egui::Button::new(RichText::new(name).font(crate::widgets::ui_font(s * 0.9)).color(fg)).fill(fill).corner_radius(5.0)).clicked() {
                    self.idea.lang = i;
                }
            }
        });
        ui.add_space(8.0);
        let auto = if crate::screen::can_hide() {
            "Comprobar cada turno, enseñar cómo queda el programa y guardar cada avance en git"
        } else {
            "Comprobar cada turno y guardar cada avance en git"
        };
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
            ui.checkbox(&mut self.idea.auto, RichText::new(tr(auto)).font(crate::widgets::ui_font(s * 0.9)).color(t.fg));
        });
    }

    /// «Proyecto nuevo con IA…»: pide la carpeta.
    pub fn new_project(&mut self) {
        let parent = self.root.parent().filter(|p| p.parent().is_some()).unwrap_or(&self.root).to_path_buf();
        let start = format!("{}{}", parent.display(), std::path::MAIN_SEPARATOR);
        self.dialog = Some(crate::dialogs::Dialog::prompt("Carpeta del proyecto nuevo", start, crate::dialogs::PromptKind::NewProject));
    }

    pub fn new_project_at(&mut self, value: &str) {
        let dir = PathBuf::from(crate::dialogs::expand_home(value.trim()));
        if value.trim().is_empty() {
            return;
        }
        if !dir.is_absolute() {
            return self.say(tr("Escribe la ruta entera de la carpeta").into_owned(), true);
        }
        if dir.exists() && !is_empty(&dir) {
            return self.say(tr("Esa carpeta ya tiene cosas: elige otra o ábrela").into_owned(), true);
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.say(format!("{}: {e}", dir.display()), true);
        }
        self.new_conversation();
        self.open_folder(&dir);
        if !self.agent.open {
            self.toggle_agent();
        }
        self.agent.focus_input = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carpeta_vacia() {
        let d = std::env::temp_dir().join(format!("cid-idea-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".git")).unwrap();
        assert!(is_empty(&d));
        std::fs::write(d.join("a.c"), "").unwrap();
        assert!(!is_empty(&d) && !is_empty(&d.join("no")));
        assert!(
            context("Ada", true).contains("El lenguaje: Ada.") && context("Ada", true).contains("objetivos") && !context("Ada", false).contains("objetivos")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Planea sin poder tocar nada y, al aprobarlo, vuelven los permisos.
    #[test]
    fn empezar_y_aprobar() {
        let d = std::env::temp_dir().join(format!("cid-idea-e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, d.clone(), 1);
        app.settings.agent_active = String::new();
        app.settings.agent_permission = "acceptEdits".into();
        // Lo que se sabía de git, de la carpeta de antes.
        app.git.repo = Some(std::env::temp_dir());
        assert!(app.idea_start().is_some_and(|c| c.contains("vacía")));
        assert_eq!(app.settings.agent_permission, "plan");
        assert_eq!((app.project().check, app.project().commits), (Some(true), true));
        if crate::fsutil::have("git") {
            assert!(d.join(".git").exists() && app.git.repo.as_ref() == Some(&app.root));
        }
        // La guía ya está, y con ella la carpeta sigue contando como vacía.
        assert!(crate::guide::context(&d).is_some() && d.join("CLAUDE.md").exists() && is_empty(&d));
        app.idea_planned();
        assert_eq!(app.settings.agent_permission, "acceptEdits");
        // Con algo dentro ya no es una idea.
        std::fs::write(d.join("a.c"), "").unwrap();
        assert!(app.idea_start().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
