//! Los programas de los agentes (`claude`, `codex`, `copilot`…): cuáles están,
//! qué versión son, e instalarlos o ponerlos al día desde Ajustes → Modelos
//! de IA. La orden se lanza en la terminal de abajo, a la vista.
//!
//! En Windows lo hace el mismo guion que usa el instalador de Cid
//! (`packaging/windows/dependencias.ps1`), que va dentro del programa: así
//! los dos hacen lo mismo. En los demás sistemas, el instalador oficial de
//! cada uno y, si ya está, su propia orden de actualizarse.

use super::*;
use std::collections::BTreeMap;

/// Cada cuánto se vuelve a mirar con los ajustes a la vista.
const EVERY: Duration = Duration::from_secs(3);

/// El id de Claude aquí (en `agent_active` es «»).
pub(crate) const CLAUDE_ID: &str = "claude";

/// Un programa encontrado. Con su fecha se sabe si lo han cambiado.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    path: PathBuf,
    when: Option<SystemTime>,
    /// Vacía si no la ha sabido decir.
    version: String,
}

type Seen = BTreeMap<&'static str, Found>;

/// Lo que se sabe de los programas y la comprobación en marcha.
#[derive(Default)]
pub(crate) struct Clis {
    /// `None`: aún no se ha mirado.
    seen: Option<Seen>,
    job: Option<Job<Seen>>,
    last: Option<Instant>,
}

/// La versión en lo que contesta `--version`: el primer número con puntos.
fn version_in(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || "(),".contains(c))
        .map(|w| w.trim_start_matches('v').trim_end_matches('.'))
        .find(|w| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_default()
        .to_string()
}

fn ask_version(cli: &Path) -> String {
    let mut c = claude::command(cli);
    c.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    match crate::sys::output_limited(&mut c, Duration::from_secs(15), 64 * 1024) {
        Ok((out, false)) => version_in(&String::from_utf8_lossy(&out.stdout)),
        _ => String::new(),
    }
}

/// Mira cuáles están. La versión solo se pregunta a los que han cambiado:
/// arrancarlos tarda, y uno en marcha no se deja sustituir.
fn look(before: &Seen) -> Seen {
    crate::sys::refresh_path();
    let mut out = Seen::new();
    for id in std::iter::once(CLAUDE_ID).chain(CLIS.iter().map(|c| c.0)) {
        let found = if id == CLAUDE_ID { find_cli("") } else { find_agent_cli(id, "") };
        let Some(path) = found else { continue };
        let when = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let same = before.get(id).filter(|f| f.path == path && f.when == when && !f.version.is_empty());
        let version = same.map_or_else(|| ask_version(&path), |f| f.version.clone());
        out.insert(id, Found { path, when, version });
    }
    out
}

/// La orden que instala un agente o, si está (`have`), lo pone al día.
#[cfg(windows)]
fn command_for(id: &str, _have: Option<&Path>) -> Result<String, String> {
    const SCRIPT: &[u8] = include_bytes!("../../packaging/windows/dependencias.ps1");
    let dir = crate::sys::state_base().ok_or_else(|| "%LOCALAPPDATA%".to_string())?.join("cid");
    let file = dir.join("dependencias.ps1");
    std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, SCRIPT)).map_err(|e| format!("{}: {e}", file.display()))?;
    let lang = if crate::i18n::english() { "en" } else { "es" };
    Ok(format!("powershell -NoProfile -ExecutionPolicy Bypass -File {} -Que {id} -Idioma {lang} -Callado", crate::run::q(&file)))
}

#[cfg(not(windows))]
fn command_for(id: &str, have: Option<&Path>) -> Result<String, String> {
    // Gemini solo está en npm; los demás saben actualizarse, los pusiera quien los pusiera.
    if let (Some(cli), Some(verb)) = (have, update_verb(id)) {
        return Ok(format!("{} {verb}", crate::run::q(cli)));
    }
    let script = |url: &str, sh: &str| format!("(curl -fsSL {url} || wget -qO- {url}) | {sh}");
    Ok(match id {
        CLAUDE_ID => script("https://claude.ai/install.sh", "bash"),
        COPILOT_ID => script("https://gh.io/copilot-install", "bash"),
        OPENCODE_ID => script("https://opencode.ai/install", "bash"),
        CODEX_ID => script("https://chatgpt.com/codex/install.sh", "sh"),
        ANTIGRAVITY_ID => script("https://antigravity.google/cli/install.sh", "bash"),
        GEMINI_ID => "npm install -g @google/gemini-cli@latest".to_string(),
        _ => return Err(id.to_string()),
    })
}

#[cfg(not(windows))]
fn update_verb(id: &str) -> Option<&'static str> {
    match id {
        CLAUDE_ID | COPILOT_ID | CODEX_ID => Some("update"),
        OPENCODE_ID => Some("upgrade"),
        _ => None,
    }
}

/// Lo que hace el botón de un agente; `None` si no hace falta (Antigravity se
/// pone al día él solo, y su instalador no toca el que ya está).
fn button_for(id: &str, have: bool) -> Option<&'static str> {
    match (have, id) {
        (false, _) => Some("Instalarlo"),
        (true, ANTIGRAVITY_ID) => None,
        (true, _) => Some("Actualizarlo"),
    }
}

impl App {
    fn clis_poll(&mut self, ctx: &egui::Context) {
        let c = &mut self.agent.clis;
        if let Some((_, Ok(seen))) = job::take(&mut c.job) {
            // Claude lleva su propia cuenta (la sesión, su carpeta): que la rehaga.
            if c.seen.as_ref().is_some_and(|s| s.get(CLAUDE_ID) != seen.get(CLAUDE_ID)) {
                self.agent.cli.again = true;
            }
            c.seen = Some(seen);
        }
        if c.job.is_some() {
            return;
        }
        let wait = c.last.map_or(Duration::ZERO, |t| EVERY.saturating_sub(t.elapsed()));
        if wait.is_zero() {
            c.last = Some(Instant::now());
            let before = c.seen.clone().unwrap_or_default();
            c.job = Some(Job::start("agentes: cuáles están", ctx, move |_| look(&before)));
        } else {
            ctx.request_repaint_after(wait);
        }
    }

    /// Instala el programa de un agente o lo pone al día, en la terminal.
    pub(crate) fn cli_install(&mut self, id: &str) {
        let mine = if id == CLAUDE_ID { self.agent.is_claude() } else { self.agent.cur == id };
        if mine && self.agent.running {
            self.say(tr("El agente está trabajando: actualízalo cuando acabe").into_owned(), true);
            return;
        }
        let have = self.agent.clis.seen.as_ref().and_then(|s| s.get(id)).map(|f| f.path.clone());
        match command_for(id, have.as_deref()) {
            Ok(cmd) => {
                // En marcha no se deja sustituir; el próximo mensaje lo lanza
                // otra vez y sigue la conversación.
                if mine {
                    self.agent.kill();
                }
                // Desde la carpeta del usuario: en la del proyecto, `cmd`
                // cogería antes un programa de ella con el mismo nombre.
                let dir = crate::sys::home().unwrap_or_else(|| self.root.clone());
                self.actions.push(Action::CloseDialog);
                self.actions.push(Action::RunInTerminal(cmd, dir));
            }
            Err(e) => self.say(format!("{}: {e}", tr("No se pudo lanzar")), true),
        }
    }

    /// El botón de instalar o actualizar; devuelve dónde sigue la línea.
    pub(crate) fn cli_button(&mut self, ui: &mut Ui, at: egui::Pos2, bh: f32, lk: &Look, id: Id, agent: &'static str) -> f32 {
        self.clis_poll(ui.ctx());
        let Some(have) = self.agent.clis.seen.as_ref().map(|s| s.contains_key(agent)) else { return at.x };
        let Some(label) = button_for(agent, have) else { return at.x };
        let w = text_w(ui.painter(), &tr(label), ui_bold(lk.size)) + 30.0;
        let r = Rect::from_min_size(pos2(at.x, at.y - bh * 0.5), vec2(w, bh));
        if button(ui, r, id.with(("ai-cli-get", agent)), label, lk, true, false).clicked() {
            self.cli_install(agent);
        }
        at.x + w + 12.0
    }

    /// En Ajustes, al lado del programa de cada agente: el botón, su versión y
    /// dónde está. Con uno puesto a mano no se toca nada.
    pub(crate) fn cli_note(&mut self, ui: &mut Ui, at: egui::Pos2, bh: f32, lk: &Look, id: Id, agent: &'static str, name: &str, own: bool) {
        let x = if own { at.x } else { self.cli_button(ui, at, bh, lk, id, agent) };
        let text = match self.agent.clis.seen.as_ref().filter(|_| !own).map(|s| s.get(agent)) {
            None => name.to_string(),
            Some(None) => format!("{name} · {}", tr("no está instalado")),
            Some(Some(f)) => format!("{} · {}", format!("{name} {}", f.version).trim_end(), crate::chrome::short_path(&f.path.to_string_lossy())),
        };
        let font = ui_font(lk.size * 0.9);
        let text = crate::widgets::elide(ui.painter(), &text, font.clone(), (ui.max_rect().right() - x - 10.0).max(60.0));
        ui.painter().text(pos2(x, at.y), Align2::LEFT_CENTER, text, font, lk.t.muted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_version_de_cada_agente() {
        for (said, v) in [
            ("2.1.358 (Claude Code)\n", "2.1.358"),
            ("GitHub Copilot CLI 1.0.129.\nRun 'copilot update' to check for updates.", "1.0.129"),
            ("opencode v2.7.0\n", "2.7.0"),
            ("codex-cli 0.180.0\n", "0.180.0"),
            ("0.74.1", "0.74.1"),
            ("no lo sé", ""),
        ] {
            assert_eq!(version_in(said), v, "{said}");
        }
    }

    #[test]
    fn instala_o_actualiza() {
        assert_eq!(button_for(CODEX_ID, false), Some("Instalarlo"));
        assert_eq!(button_for(CODEX_ID, true), Some("Actualizarlo"));
        assert_eq!((button_for(ANTIGRAVITY_ID, false), button_for(ANTIGRAVITY_ID, true)), (Some("Instalarlo"), None));
    }

    /// El guion conoce a todos los agentes de Cid (con `-Simular` no toca nada).
    #[cfg(windows)]
    #[test]
    fn el_guion_conoce_a_todos() {
        for id in std::iter::once(CLAUDE_ID).chain(CLIS.iter().map(|c| c.0)) {
            let cmd = command_for(id, None).unwrap();
            let out = crate::sys::shell(&format!("{cmd} -Simular")).stdin(Stdio::null()).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{id}: {text}");
            assert!(["https://", "winget ", "npm "].iter().any(|w| text.contains(w)), "{id}: {text}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn una_orden_para_cada_uno() {
        for id in std::iter::once(CLAUDE_ID).chain(CLIS.iter().map(|c| c.0)) {
            assert!(command_for(id, None).unwrap().contains("install"), "{id}");
        }
        let cli = Path::new("/opt/mi codex/codex");
        assert_eq!(command_for(CODEX_ID, Some(cli)).unwrap(), "'/opt/mi codex/codex' update");
        assert!(command_for(GEMINI_ID, Some(cli)).unwrap().starts_with("npm "));
    }
}
