//! Los enlaces de la conversación con el agente: direcciones web y ficheros
//! del proyecto, con o sin línea (`src/main.rs:12`, `src/main.rs#L12`), estén
//! escritos como enlace o no; y abrir una dirección con el programa del
//! sistema.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::path::{Path, PathBuf};

/// Lo que se abre fuera de Cid: el navegador y el correo. Los demás esquemas
/// podrían lanzar cualquier programa y el enlace lo ha escrito una IA.
pub fn is_web(url: &str) -> bool {
    let low = url.trim_start().to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|s| low.starts_with(s))
}

fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(s, _)| {
        s.len() > 1
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-'))
            && !s.contains('.')
            && (url.contains("://") || matches!(s, "javascript" | "data" | "vscode"))
    })
}

/// Lo de `%20`.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(c)) => {
                out.push((a * 16 + c) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Un fichero y, si se dice, su línea y su columna (desde 1): `a.rs`,
/// `a.rs:12`, `a.rs:12:5`, `a.rs:12-20`, `a.rs#L12`, `a.rs#L12-L20`,
/// `file:///ruta/a.rs`.
pub fn parse(s: &str) -> (String, Option<(usize, usize)>) {
    use std::sync::LazyLock;
    static RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^(.+?)(?::(\d+)(?::(\d+))?(?:-\d+(?::\d+)?)?|#L(\d+)(?:C(\d+))?(?:-L?\d+(?:C\d+)?)?)$").unwrap());
    let s = s.trim();
    let s = match s.strip_prefix("file://") {
        // En Windows, `file:///C:/x`.
        Some(p) if cfg!(windows) => p.trim_start_matches('/'),
        Some(p) => p.strip_prefix("localhost").unwrap_or(p),
        None => s,
    };
    match RE.captures(s) {
        Some(c) => {
            let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<usize>().ok());
            (c[1].to_string(), n(2).or(n(4)).map(|l| (l.max(1), n(3).or(n(5)).unwrap_or(1).max(1))))
        }
        None => (s.to_string(), None),
    }
}

fn under(root: &Path, p: &str) -> PathBuf {
    root.join(crate::dialogs::expand_home(p))
}

/// Si eso es un fichero (o una carpeta) que hay; con `all`, también uno de
/// una subcarpeta dicho solo por su final (`app.rs`).
pub fn exists(s: &str, root: &Path, all: Option<&[PathBuf]>) -> bool {
    // Una palabra suelta (`src`, `main`) no se toma por un enlace.
    let (p, _) = parse(s);
    if p.len() < 3 || p.len() > 400 || !p.contains(['.', '/', '\\']) || p.chars().any(char::is_control) || p.trim_matches(['.', '/']).is_empty() {
        return false;
    }
    let f = under(root, &p);
    f.is_file() || (p.contains('/') && f.is_dir()) || all.is_some_and(|a| a.iter().any(|f| f.ends_with(&p)))
}

/// Los enlaces de un texto que no los trae marcados: (desde, hasta) en
/// caracteres y a dónde van.
pub fn find(text: &str, code: bool, known: &dyn Fn(&str) -> bool) -> Vec<(usize, usize, String)> {
    // Código en línea que es entero una ruta, también con espacios.
    if code && !text.contains("://") && known(text) {
        return vec![(0, text.chars().count(), text.to_string())];
    }
    let mut out = crate::tasks::url_refs(text);
    for (a, b, path, line, col) in crate::tasks::file_refs(text) {
        if !out.iter().any(|r| a < r.1 && r.0 < b) && known(&path) {
            out.push((a, b, format!("{path}:{line}:{col}")));
        }
    }
    out.sort_by_key(|r| r.0);
    out
}

/// El enlace que hay debajo del ratón en la conversación y el que se ha
/// pulsado: lo dejan los textos al dibujarse y lo recoge el panel.
#[derive(Clone, Default)]
pub struct Hot {
    pub over: Option<String>,
    pub clicked: Option<String>,
}

fn hot_id() -> egui::Id {
    egui::Id::unique("agent-link-hot")
}

pub fn take_hot(ctx: &egui::Context) -> Hot {
    ctx.data_mut(|d| d.remove_temp(hot_id())).unwrap_or_default()
}

/// El ratón está sobre un enlace: se dice a dónde va.
pub fn over(ui: &egui::Ui, resp: egui::Response, url: &str) {
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    let hot = Hot { over: Some(url.to_string()), clicked: resp.clicked().then(|| url.to_string()) };
    ui.ctx().data_mut(|d| d.insert_temp(hot_id(), hot));
    resp.on_hover_text_at_pointer(url);
}

impl App {
    /// Abre una dirección con el navegador o el correo.
    pub fn open_web(&mut self, url: &str) {
        let r = if is_web(url) { crate::sys::open_url(url.trim()) } else { Err(tr("ese tipo de enlace no se abre").into_owned()) };
        if let Err(e) = r {
            self.say(format!("{} {url}: {e}", tr("No se pudo abrir")), true);
        }
    }

    /// Un enlace de la conversación. Las rutas son desde la carpeta del
    /// proyecto, no desde la del fichero abierto.
    pub fn open_agent_link(&mut self, url: &str) {
        let url = url.trim();
        if is_web(url) || (has_scheme(url) && !url.starts_with("file://")) {
            return self.open_web(url);
        }
        let (mut path, at) = parse(url);
        // `mi%20fichero.rs`, si no hay uno que se llame así de verdad.
        if !under(&self.root, &path).exists() {
            path = unescape(&path);
        }
        let full = under(&self.root, &path);
        match at {
            Some((l, c)) => self.open_ref(&crate::dialogs::expand_home(&path), l, c),
            None if full.is_dir() => {
                if !crate::sys::open(&full) {
                    self.say(format!("{} {}", tr("No se pudo abrir"), full.display()), true);
                }
            }
            // Con `#sección`, y las que no son texto: como en la vista previa.
            None if full.is_file() || path.contains('#') => self.actions.push(Action::OpenLink(full.to_string_lossy().into_owned())),
            None => self.open_ref(&crate::dialogs::expand_home(&path), 1, 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_donde_va() {
        for (s, p, at) in [
            ("src/a.rs", "src/a.rs", None),
            ("src/a.rs:12", "src/a.rs", Some((12, 1))),
            ("src/a.rs:12:5", "src/a.rs", Some((12, 5))),
            ("src/a.rs:12-20", "src/a.rs", Some((12, 1))),
            ("src/a.rs#L12", "src/a.rs", Some((12, 1))),
            ("src/a.rs#L12-L20", "src/a.rs", Some((12, 1))),
            ("C:\\x\\a.c:7", "C:\\x\\a.c", Some((7, 1))),
            ("LEEME.md#uso", "LEEME.md#uso", None),
        ] {
            assert_eq!(parse(s), (p.to_string(), at), "{s}");
        }
        #[cfg(not(windows))]
        assert_eq!(parse("file:///tmp/a.c:3"), ("/tmp/a.c".into(), Some((3, 1))));
        assert_eq!(unescape("mi%20ñ%C3%B1.c%"), "mi ññ.c%");
        assert!(is_web("HTTPS://x.y") && is_web("mailto:a@b") && !is_web("file:///x") && !is_web("vscode://x"));
        assert!(has_scheme("vscode://x") && has_scheme("javascript:1") && !has_scheme("src/a.rs:1") && !has_scheme("C:\\a") && !has_scheme("Makefile:3"));
    }

    #[test]
    fn los_que_no_vienen_marcados() {
        let known = |p: &str| p == "src/a.rs" || p == "src/a.rs:4" || p == "mis notas.txt";
        let to = |t: &str, code| find(t, code, &known).into_iter().map(|r| r.2).collect::<Vec<_>>();
        assert_eq!(
            to("mira src/a.rs:12 y https://es.wikipedia.org/wiki/C_(lenguaje), no v1.2:3", false),
            ["src/a.rs:12:1", "https://es.wikipedia.org/wiki/C_(lenguaje)"]
        );
        assert_eq!((to("src/a.rs:4", true), to("mis notas.txt", true)), (vec!["src/a.rs:4".to_string()], vec!["mis notas.txt".to_string()]));
        assert!(to("src/a.rs", false).is_empty() && to("let x = 1;", true).is_empty());
        assert_eq!(to("curl http://localhost:8080/x", true), ["http://localhost:8080/x"]);
    }

    #[test]
    fn los_ficheros_del_proyecto() {
        let d = std::env::temp_dir().join(format!("cid-links-{}", std::process::id()));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/mi a.rs"), "uno\ndos\n").unwrap();
        let all = [d.join("src/mi a.rs")];
        assert!(exists("src/mi a.rs:2", &d, None) && exists("src/", &d, None) && exists("mi a.rs", &d, Some(&all)));
        assert!(!exists("src", &d, None) && !exists("mi a.rs", &d, None) && !exists("..", &d, None));
        let mut app = App::new_window(&egui::Context::default(), d.clone(), 1);
        app.open_agent_link("src/mi%20a.rs#L2");
        let to = app.actions.pop();
        assert!(matches!(&to, Some(Action::OpenAt(p, 1, 0)) if p.ends_with("mi a.rs")));
        app.open_agent_link("src/mi a.rs");
        assert!(matches!(app.actions.pop(), Some(Action::OpenLink(_))));
        // Ni otros programas ni lo que no está.
        app.open_agent_link("vscode://x");
        app.open_agent_link("no/está.rs:3");
        assert!(app.actions.is_empty() && app.note_bad);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Pulsados de verdad: el del Markdown, el suelto, el del código y el de
    /// un texto sin formato.
    #[test]
    fn se_pulsan() {
        use egui::{pos2, vec2, Event, Rect};
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, "", "", &[]);
        let lk = crate::widgets::Look { t: crate::theme::builtin().remove(0), size: 14.0, radius: 6.0 };
        let mut pictures = Default::default();
        let mut t = 0.0;
        let mut click = |md: &str, plain: bool| {
            let mut blocks = crate::preview::markdown_blocks(md);
            crate::preview::linkify(&mut blocks, &|p| p == "src/a.rs");
            let mut hot = Hot::default();
            let at = pos2(20.0, if md.starts_with("```") { 18.0 } else { 9.0 });
            let b = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for ev in [vec![], vec![Event::PointerMoved(at)], vec![b(true)], vec![b(false)]] {
                t += 0.5;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 300.0))),
                    time: Some(t),
                    events: ev,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    if plain {
                        let (job, found) = crate::preview::web_job(md, egui::FontId::proportional(14.0), lk.t.fg, lk.t.blue, 500.0);
                        assert_eq!((job.text.as_str(), found.len()), (md, 1));
                    }
                    crate::preview::draw_compact(ui, &blocks, &lk, 14.0, Path::new("."), &mut pictures, &mut Vec::new(), None);
                    hot = take_hot(ui.ctx());
                });
                out.textures_delta.clear();
            }
            hot.clicked
        };
        assert_eq!(click("[la página](https://x.y/z)", false).as_deref(), Some("https://x.y/z"));
        assert_eq!(click("https://x.y/a_b?c=1&d=2 aquí", true).as_deref(), Some("https://x.y/a_b?c=1&d=2"));
        assert_eq!(click("src/a.rs:12: algo", false).as_deref(), Some("src/a.rs:12:1"));
        assert_eq!(click("`src/a.rs` y ya", false).as_deref(), Some("src/a.rs"));
        assert_eq!(click("```\nhttp://localhost:80\n```", false).as_deref(), Some("http://localhost:80"));
        assert_eq!(click("nada que abrir", false), None);
    }
}
