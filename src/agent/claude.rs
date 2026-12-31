//! El programa de Claude Code (`claude`): dónde está, qué versión es, si
//! tiene la sesión iniciada y en qué carpeta guarda lo suyo. Se le pregunta
//! a él (`claude --version` y `claude auth status`), así que Cid no necesita
//! nada más: ni VS Code ni su extensión. Si falta o no hay sesión, el panel
//! lo dice y ofrece instalarlo o entrar desde la terminal de Cid.

use super::*;
use crate::run::q;
use std::process::Command;
use std::sync::RwLock;

/// Cada cuánto se vuelve a mirar mientras falte algo (el programa o la sesión).
const RETRY: Duration = Duration::from_secs(3);
/// Lo que se espera tras el último cambio del programa en Ajustes (para no
/// ir probando cada letra).
const SETTLE: Duration = Duration::from_secs(1);
/// Desde esta versión hay `claude auth`; a las de antes no se les pregunta
/// (lo tomarían por un mensaje).
const AUTH_SINCE: [u32; 3] = [2, 1, 50];

/// La carpeta de datos que dice usar la CLI.
static CONFIG: RwLock<Option<PathBuf>> = RwLock::new(None);

/// La carpeta de datos de Claude Code (conversaciones, historial, modelos):
/// la que diga la CLI; si aún no se sabe, `CLAUDE_CONFIG_DIR` o `~/.claude`.
pub(crate) fn config_dir() -> Option<PathBuf> {
    if let Some(d) = CONFIG.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(d);
    }
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| crate::sys::home().map(|h| h.join(".claude")))
}

/// Lo que se sabe del programa.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Status {
    /// Dónde está (None: no está, o no es Claude Code).
    pub cli: Option<PathBuf>,
    pub version: String,
    /// Con la sesión iniciada (None: no lo sabe decir).
    pub logged: Option<bool>,
    config: Option<PathBuf>,
}

/// Lo que falta para poder usarlo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Problem {
    /// No está instalado (o no donde dice Ajustes).
    Missing,
    LoggedOut,
}

/// El estado del programa y la comprobación en marcha.
#[derive(Default)]
pub(crate) struct Cli {
    pub status: Option<Status>,
    job: Option<Job<Status>>,
    /// El programa de Ajustes que se miró, y desde cuándo es ese.
    setting: String,
    changed: Option<Instant>,
    last: Option<Instant>,
    /// Hay que volver a mirarlo aunque estuviera bien.
    pub again: bool,
    /// La CLI ha contestado que la sesión no vale.
    pub auth_failed: bool,
}

impl Cli {
    pub fn problem(&self) -> Option<Problem> {
        let st = self.status.as_ref()?;
        if st.cli.is_none() {
            Some(Problem::Missing)
        } else if st.logged == Some(false) || self.auth_failed {
            Some(Problem::LoggedOut)
        } else {
            None
        }
    }
}

fn version_of(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_suffix("(Claude Code)").map(|v| v.trim().to_string()))
}

fn numbers(version: &str) -> Vec<u32> {
    version.trim_start_matches('v').split(['.', '-']).map_while(|x| x.parse().ok()).collect()
}

fn has_auth(version: &str) -> bool {
    numbers(version).as_slice() >= AUTH_SINCE.as_slice()
}

/// Lo que contesta `claude auth status`: si hay sesión y la carpeta de datos.
fn parse_auth(text: &str) -> (Option<bool>, Option<PathBuf>) {
    let v: Value = serde_json::from_str(text.trim()).unwrap_or_default();
    (v["loggedIn"].as_bool(), v["configDirectory"].as_str().filter(|d| !d.is_empty()).map(PathBuf::from))
}

/// Mira el programa (tarda unas décimas: en otro hilo).
fn check(setting: &str) -> Status {
    let mut st = Status::default();
    let Some(cli) = find_cli(setting) else { return st };
    let ask = |args: &[&str]| {
        let mut c = command(&cli);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (out, _) = crate::sys::output_limited(&mut c, Duration::from_secs(15), 64 * 1024).ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Some(version) = ask(&["--version"]).as_deref().and_then(version_of) else { return st };
    if has_auth(&version) {
        // Sin sesión sale con código 1, pero contesta igual.
        (st.logged, st.config) = ask(&["auth", "status"]).map(|t| parse_auth(&t)).unwrap_or_default();
    }
    st.cli = Some(cli);
    st.version = version;
    st
}

/// Las carpetas donde lo dejan sus instaladores y los gestores de paquetes,
/// que no siempre están en el `PATH` de un programa lanzado desde el
/// escritorio.
fn places(home: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        ".local/bin",
        ".claude/local",
        ".npm-global/bin",
        ".bun/bin",
        ".volta/bin",
        ".local/share/pnpm",
        ".local/share/mise/shims",
        ".asdf/shims",
        ".nix-profile/bin",
    ]
    .iter()
    .map(|d| home.join(d))
    .collect();
    // Los de nvm, de la versión de Node más nueva a la más vieja.
    let mut nodes: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (numbers(&e.file_name().to_string_lossy()), e.path().join("bin")))
        .collect();
    nodes.sort_by(|a, b| b.0.cmp(&a.0));
    v.extend(nodes.into_iter().map(|n| n.1));
    if cfg!(windows) {
        v.extend(std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("npm")));
        v.extend(std::env::var_os("LOCALAPPDATA").map(|a| PathBuf::from(a).join("Microsoft").join("WinGet").join("Links")));
    } else {
        v.extend(["/usr/local/bin", "/usr/bin", "/opt/homebrew/bin", "/home/linuxbrew/.linuxbrew/bin"].map(PathBuf::from));
    }
    v
}

fn find_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// El programa de Claude Code: el de Ajustes; si no, `claude` del `PATH` o
/// el de las carpetas donde se suele instalar. Solo si no hay ninguno, el
/// que trae la extensión de VS Code, por si está.
pub fn find_cli(setting: &str) -> Option<PathBuf> {
    let s = setting.trim();
    if !s.is_empty() {
        let s = crate::dialogs::expand_home(s);
        return Some(crate::sys::which(&s).unwrap_or_else(|| PathBuf::from(s)));
    }
    if let Some(p) = crate::sys::which("claude") {
        return Some(p);
    }
    let home = crate::sys::home()?;
    find_in(&places(&home)).or_else(|| from_extension(&home))
}

/// La versión de una carpeta de extensión («anthropic.claude-code-2.1.339-win32-x64»).
fn extension_version(name: &str) -> Vec<u32> {
    numbers(name.trim_start_matches("anthropic.claude-code-"))
}

/// El que trae la extensión de VS Code (la más nueva).
fn from_extension(home: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for dir in [".vscode", ".vscode-insiders", ".vscode-oss", ".vscode-server", ".cursor", ".windsurf"] {
        let Ok(rd) = std::fs::read_dir(home.join(dir).join("extensions")) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("anthropic.claude-code-") {
                continue;
            }
            let bin = e.path().join("resources").join("native-binary").join(exe);
            let ver = extension_version(&name);
            if bin.is_file() && best.as_ref().is_none_or(|b| ver > b.0) {
                best = Some((ver, bin));
            }
        }
    }
    best.map(|b| b.1)
}

/// La carpeta del programa, si no está en el `PATH`: el de npm necesita
/// encontrar `node`, que está a su lado.
fn extra_path(cli: &Path) -> Option<PathBuf> {
    let dir = cli.parent().filter(|d| d.is_absolute())?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    (!std::env::split_paths(&path).any(|d| d == dir)).then(|| dir.to_path_buf())
}

/// Un `Command` para lanzar Claude Code.
pub(crate) fn command(cli: &Path) -> Command {
    let mut c = crate::sys::command(cli);
    if let Some(dir) = extra_path(cli) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(p) = std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&path))) {
            c.env("PATH", p);
        }
    }
    c
}

/// La orden que lo instala: el instalador oficial, que no necesita Node.
fn install_command() -> &'static str {
    if cfg!(windows) {
        "powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm https://claude.ai/install.ps1 | iex\""
    } else {
        "(curl -fsSL https://claude.ai/install.sh || wget -qO- https://claude.ai/install.sh) | bash"
    }
}

/// La orden para iniciar la sesión (en las versiones sin `claude auth`, el
/// propio programa la pide al abrirse).
fn login_command(cli: &Path, version: &str) -> String {
    let auth = if has_auth(version) { " auth login" } else { "" };
    match extra_path(cli).filter(|_| !cfg!(windows)) {
        Some(dir) => format!("PATH={}:\"$PATH\" {}{auth}", q(&dir), q(cli)),
        None => format!("{}{auth}", q(cli)),
    }
}

impl App {
    /// Mira el programa de Claude si toca: la primera vez, al cambiarlo en
    /// Ajustes y, mientras falte algo, cada pocos segundos (así el aviso se
    /// va solo al acabar de instalarlo o de entrar).
    pub(crate) fn claude_poll(&mut self, ctx: &egui::Context) {
        let had = self.agent.cli.problem();
        let c = &mut self.agent.cli;
        if let Some((_, r)) = job::take(&mut c.job) {
            if let Ok(st) = r {
                self.claude_checked(st, had);
            }
        } else if c.job.is_some() {
            return;
        }
        let c = &mut self.agent.cli;
        let setting = self.settings.agent_cli.trim();
        if c.setting != setting {
            c.setting = setting.to_string();
            c.again = true;
            c.changed = c.status.is_some().then(Instant::now);
        }
        let wait = if c.again || c.last.is_none() {
            c.changed.map(|t| SETTLE.saturating_sub(t.elapsed())).unwrap_or_default()
        } else if c.problem().is_some() {
            c.last.map(|t| RETRY.saturating_sub(t.elapsed())).unwrap_or_default()
        } else {
            return;
        };
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        c.again = false;
        c.changed = None;
        c.last = Some(Instant::now());
        let setting = c.setting.clone();
        c.job = Some(Job::start("Claude: cómo está", ctx, move |_| check(&setting)));
    }

    fn claude_checked(&mut self, st: Status, had: Option<Problem>) {
        let before = config_dir();
        if st.config.is_some() {
            *CONFIG.write().unwrap_or_else(|e| e.into_inner()) = st.config.clone();
        }
        self.agent.cli.status = Some(st);
        // Con otra carpeta de datos (otra cuenta), lo que se leyó no vale.
        if config_dir() != before {
            self.agent.models.clear();
            self.agent.sent_loaded = false;
            if self.agent.is_claude() {
                self.refresh_history();
            }
            if let Some(u) = self.agent.usage.take() {
                self.open_usage(u.at, &u.ctx);
            }
        }
        // Ya se puede usar: la CLI que se quedó sin sesión se vuelve a lanzar.
        if had.is_some() && self.agent.cli.problem().is_none() {
            self.claude_relaunch();
        }
    }

    /// Para la CLI si está esperando; el próximo mensaje la lanza otra vez y
    /// sigue la conversación.
    fn claude_relaunch(&mut self) {
        if self.agent.is_claude() && !self.agent.running {
            self.agent.kill();
        }
    }

    pub(crate) fn claude_install(&mut self) {
        self.actions.push(Action::RunInTerminal(install_command().to_string(), self.root.clone()));
    }

    /// Inicia la sesión en la terminal de abajo (abre el navegador).
    pub(crate) fn claude_login(&mut self) {
        let known = self.agent.cli.status.as_ref().and_then(|s| Some((s.cli.clone()?, s.version.clone())));
        let Some((cli, version)) = known else {
            self.say(tr("No se encuentra Claude Code").into_owned(), true);
            return;
        };
        self.agent.cli.auth_failed = false;
        self.agent.cli.again = true;
        self.claude_relaunch();
        self.actions.push(Action::RunInTerminal(login_command(&cli, &version), self.root.clone()));
    }

    /// Lo que se dice del problema, el botón que lo arregla.
    fn claude_fix(&self, p: Problem) -> (&'static str, &'static str) {
        match p {
            Problem::Missing if !self.settings.agent_cli.trim().is_empty() => ("El programa de Ajustes no es Claude Code o no está", "Buscarlo solo"),
            Problem::Missing => ("Claude Code no está instalado", "Instalarlo"),
            Problem::LoggedOut => ("Claude Code no tiene la sesión iniciada", "Iniciar sesión"),
        }
    }

    fn claude_do_fix(&mut self, p: Problem) {
        match p {
            Problem::Missing if !self.settings.agent_cli.trim().is_empty() => {
                self.settings.agent_cli.clear();
                self.settings.save();
            }
            Problem::Missing => self.claude_install(),
            Problem::LoggedOut => self.claude_login(),
        }
    }

    /// El aviso de arriba del panel cuando falta algo; devuelve lo que queda
    /// para la conversación.
    pub(crate) fn claude_banner(&mut self, ui: &mut Ui, body: Rect, lk: &Look) -> Rect {
        let Some(problem) = self.agent.cli.problem() else { return body };
        let (t, s) = (&lk.t, lk.size);
        let (text, label) = self.claude_fix(problem);
        let r = Rect::from_min_size(body.min, vec2(body.width(), (s * 5.2).round()));
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, mix(t.surface, CLAUDE, 0.14));
        p.hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, t.border));
        let text = crate::widgets::elide(&p, &tr(text), ui_bold(s * 0.95), r.width() - 24.0);
        p.text(pos2(r.left() + 12.0, r.top() + s * 1.4), Align2::LEFT_CENTER, text, ui_bold(s * 0.95), t.fg);
        let w = text_w(&p, &tr(label), ui_bold(s)) + 30.0;
        let br = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + s * 2.6), vec2(w, (s * 1.9).round()));
        if button(ui, br, Id::unique("claude-fix"), label, lk, true, true).clicked() {
            self.claude_do_fix(problem);
        }
        let note = if problem == Problem::Missing && !self.settings.agent_cli.trim().is_empty() { "quita el de Ajustes" } else { "en la terminal de abajo" };
        let note = crate::widgets::elide(&p, &tr(note), ui_font(s * 0.85), (r.right() - br.right() - 20.0).max(0.0));
        p.text(pos2(br.right() + 10.0, br.center().y), Align2::LEFT_CENTER, note, ui_font(s * 0.85), t.muted);
        Rect::from_min_max(pos2(body.left(), r.bottom() + 1.0), body.max)
    }

    /// En Ajustes, al lado del programa: cuál se usa, su versión y la
    /// sesión; si falta algo, el botón que lo arregla.
    pub(crate) fn claude_settings_note(&mut self, ui: &mut Ui, at: egui::Pos2, bh: f32, lk: &Look, id: Id) {
        self.claude_poll(ui.ctx());
        let (t, s) = (&lk.t, lk.size);
        let mut x = at.x;
        let problem = self.agent.cli.problem();
        if let Some(p) = problem {
            let label = self.claude_fix(p).1;
            let w = text_w(ui.painter(), &tr(label), ui_bold(s)) + 30.0;
            if button(ui, Rect::from_min_size(pos2(x, at.y - bh * 0.5), vec2(w, bh)), id.with("ai-cli-fix"), label, lk, true, false).clicked() {
                if p == Problem::LoggedOut || self.settings.agent_cli.trim().is_empty() {
                    self.actions.push(Action::CloseDialog);
                }
                self.claude_do_fix(p);
            }
            x += w + 12.0;
        } else if self.settings.agent_cli.trim().is_empty() {
            x = self.cli_button(ui, pos2(x, at.y), bh, lk, id, clis::CLAUDE_ID);
        }
        let text = match (&self.agent.cli.status, problem) {
            (None, _) => "Claude Code".to_string(),
            // Corto: al lado del botón no queda mucho sitio.
            (_, Some(Problem::LoggedOut)) => tr("sin la sesión iniciada").into_owned(),
            (_, Some(Problem::Missing)) if self.settings.agent_cli.trim().is_empty() => tr("no está instalado").into_owned(),
            (_, Some(Problem::Missing)) => tr("no es Claude Code o no está").into_owned(),
            (Some(st), None) => {
                let mut v = vec![format!("Claude Code {}", st.version)];
                if st.logged == Some(true) {
                    v.push(tr("sesión iniciada").into_owned());
                }
                v.extend(st.cli.as_ref().map(|c| crate::chrome::short_path(&c.to_string_lossy())));
                v.join(" · ")
            }
        };
        let text = crate::widgets::elide(ui.painter(), &text, ui_font(s * 0.9), (ui.max_rect().right() - x - 10.0).max(60.0));
        ui.painter().text(pos2(x, at.y), Align2::LEFT_CENTER, text, ui_font(s * 0.9), if problem.is_some() { t.red } else { t.muted });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_y_sesion() {
        assert_eq!(version_of("2.1.352 (Claude Code)\n").as_deref(), Some("2.1.352"));
        assert_eq!(version_of("git version 2.50"), None);
        assert!(has_auth("2.1.352") && has_auth("2.2.0") && !has_auth("2.1.9") && !has_auth("1.0.100"));
        let (logged, dir) = parse_auth(r#"{"loggedIn": false, "configDirectory": "/x/cuenta"}"#);
        assert_eq!((logged, dir), (Some(false), Some(PathBuf::from("/x/cuenta"))));
        assert_eq!(parse_auth("error: unknown command"), (None, None));
    }

    #[test]
    fn lo_que_falta() {
        let mut c = Cli::default();
        assert_eq!(c.problem(), None, "sin saberlo todavía no se avisa");
        c.status = Some(Status::default());
        assert_eq!(c.problem(), Some(Problem::Missing));
        let ok = Status { cli: Some("/usr/bin/claude".into()), logged: None, ..Default::default() };
        c.status = Some(ok.clone());
        assert_eq!(c.problem(), None, "si no sabe decirlo, no se molesta");
        c.auth_failed = true;
        assert_eq!(c.problem(), Some(Problem::LoggedOut));
        c.auth_failed = false;
        c.status = Some(Status { logged: Some(false), ..ok });
        assert_eq!(c.problem(), Some(Problem::LoggedOut));
    }

    #[test]
    fn version_de_la_extension() {
        assert_eq!(extension_version("anthropic.claude-code-2.1.339-win32-x64"), vec![2, 1, 339]);
        assert!(extension_version("anthropic.claude-code-2.1.339-win32-x64") > extension_version("anthropic.claude-code-2.1.99"));
    }

    /// Un `claude` de mentira, sin VS Code: se encuentra, se le pregunta, y
    /// el de nvm es el del Node más nuevo.
    #[cfg(unix)]
    #[test]
    fn sin_vscode() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("cid-claude-{}", new_uuid()));
        let put = |dir: &str| {
            let d = home.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            let f = d.join("claude");
            std::fs::write(
                &f,
                "#!/bin/sh\nif [ \"$1\" = auth ]; then echo '{\"loggedIn\": false, \"configDirectory\": \"/x\"}'; exit 1; fi\necho '2.1.352 (Claude Code)'\n",
            )
            .unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
            f
        };
        put(".nvm/versions/node/v9.1.0/bin");
        let new = put(".nvm/versions/node/v22.1.0/bin");
        let dirs: Vec<PathBuf> = places(&home).into_iter().filter(|d| d.starts_with(&home)).collect();
        assert_eq!(find_in(&dirs), Some(new.clone()));
        let local = put(".local/bin");
        assert_eq!(find_in(&dirs), Some(local));
        let st = check(new.to_str().unwrap());
        assert_eq!((st.cli.as_ref(), st.version.as_str(), st.logged), (Some(&new), "2.1.352", Some(false)));
        assert!(login_command(&new, &st.version).ends_with("/claude' auth login"));
        assert!(login_command(&new, "1.0.5").ends_with("/claude'"));
        assert_eq!(check("/no/existe/claude"), Status::default());
        let _ = std::fs::remove_dir_all(&home);
    }
}
