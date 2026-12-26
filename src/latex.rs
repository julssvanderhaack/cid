//! LaTeX: la vista previa de al lado. Se compila (con latexmk, tectonic,
//! pdflatex, xelatex o lualatex, el que haya) al abrirla y cada vez que se
//! guarda el fichero, en una carpeta de la caché, y el PDF se ve con el visor
//! de PDF de Cid. Los errores salen debajo; pulsar uno lleva a su línea.
//! Entiende `% !TEX root = principal.tex` y `% !TEX program = xelatex`.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::widgets::{outline_button, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use std::path::{Path, PathBuf};
use crate::job::{self, Job};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Engine {
    Latexmk,
    Tectonic,
    Pdflatex,
    Xelatex,
    Lualatex,
}

impl Engine {
    fn program(self) -> &'static str {
        match self {
            Engine::Latexmk => "latexmk",
            Engine::Tectonic => "tectonic",
            Engine::Pdflatex => "pdflatex",
            Engine::Xelatex => "xelatex",
            Engine::Lualatex => "lualatex",
        }
    }
}

fn have(p: &str) -> bool {
    crate::lsp::in_path(p) || crate::lsp::in_path(&format!("{p}.exe"))
}

/// El que haya, con lo que pida el fichero (`% !TEX program = …`) si se puede.
pub fn engine(wanted: Option<&str>) -> Option<Engine> {
    let w = wanted.map(|w| w.to_lowercase());
    // Lo pedido, directamente o a través de latexmk.
    if let Some(w) = w.as_deref() {
        let direct = match w {
            "xelatex" => Some(Engine::Xelatex),
            "lualatex" => Some(Engine::Lualatex),
            "pdflatex" => Some(Engine::Pdflatex),
            "tectonic" => Some(Engine::Tectonic),
            _ => None,
        };
        if have("latexmk") && direct.is_some_and(|e| e != Engine::Tectonic) {
            return Some(Engine::Latexmk);
        }
        if let Some(e) = direct.filter(|e| have(e.program())) {
            return Some(e);
        }
    }
    [Engine::Latexmk, Engine::Tectonic, Engine::Pdflatex, Engine::Xelatex, Engine::Lualatex].into_iter().find(|e| have(e.program()))
}

/// Las líneas mágicas del principio: `% !TEX root = …` y `% !TEX program = …`.
pub fn magic(text: &str) -> (Option<String>, Option<String>) {
    let (mut root, mut program) = (None, None);
    for line in text.lines().take(30) {
        let l = line.trim_start();
        let Some(rest) = l.strip_prefix('%') else {
            if !l.is_empty() {
                break;
            }
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix("!TEX").or_else(|| rest.strip_prefix("!tex")) else { continue };
        if let Some((k, v)) = rest.split_once('=') {
            let k = k.trim().to_lowercase();
            let v = v.trim().to_string();
            if k.ends_with("root") {
                root = Some(v);
            } else if k.ends_with("program") || k.ends_with("ts-program") {
                program = Some(v);
            }
        }
    }
    (root, program)
}

/// Un error de la compilación: el fichero, la línea (desde 1) y el mensaje.
#[derive(Clone, Debug, PartialEq)]
pub struct TexError {
    pub file: PathBuf,
    pub line: usize,
    pub msg: String,
}

/// Los errores del registro (`fichero:línea: mensaje`, que sale con
/// `-file-line-error`, y los `! …` con su `l.N`).
pub fn parse_log(log: &str, dir: &Path, main: &Path) -> Vec<TexError> {
    let re = regex::Regex::new(r"(?m)^(?:error: )?((?:[A-Za-z]:)?[^\s:][^:\n]*\.(?:tex|sty|cls|bib|ltx)):(\d+): (.+)$").unwrap();
    let mut out: Vec<TexError> = Vec::new();
    for c in re.captures_iter(log) {
        let f = PathBuf::from(&c[1]);
        let file = if f.is_absolute() { f } else { dir.join(f.strip_prefix("./").unwrap_or(&f)) };
        let e = TexError { file, line: c[2].parse().unwrap_or(1), msg: c[3].trim().to_string() };
        if !out.contains(&e) {
            out.push(e);
        }
    }
    if out.is_empty() {
        // Sin -file-line-error: «! Undefined control sequence.» … «l.12 …».
        let lines: Vec<&str> = log.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if let Some(msg) = l.strip_prefix("! ") {
                let line = lines[i + 1..].iter().take(12).find_map(|x| x.strip_prefix("l.").and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()));
                out.push(TexError { file: main.to_path_buf(), line: line.unwrap_or(1), msg: msg.trim().to_string() });
            }
        }
    }
    out
}

/// La orden que compila `main` dejando todo en `out`.
pub fn command(e: Engine, main: &Path, out: &Path, program: Option<&str>) -> std::process::Command {
    let mut c = crate::sys::command(e.program());
    let name = main.file_name().map(PathBuf::from).unwrap_or_default();
    match e {
        Engine::Latexmk => {
            let flag = match program.map(|p| p.to_lowercase()).as_deref() {
                Some("xelatex") => "-xelatex",
                Some("lualatex") => "-lualatex",
                _ => "-pdf",
            };
            c.args([flag, "-interaction=nonstopmode", "-file-line-error", "-synctex=1", "-f"]).arg(format!("-outdir={}", out.display())).arg(&name);
        }
        Engine::Tectonic => {
            c.args(["--keep-logs", "--synctex", "--outdir"]).arg(out).arg(&name);
        }
        _ => {
            c.args(["-interaction=nonstopmode", "-file-line-error", "-synctex=1"]).arg(format!("-output-directory={}", out.display())).arg(&name);
        }
    }
    if let Some(d) = main.parent() {
        c.current_dir(d);
    }
    c.stdin(std::process::Stdio::null());
    c
}

/// Dónde se deja lo compilado de un fichero (en la caché, no junto a él).
pub fn out_dir(main: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    main.hash(&mut h);
    let base = crate::sys::cache_base().unwrap_or_else(std::env::temp_dir);
    base.join("cid").join("latex").join(format!("{:016x}", h.finish()))
}

/// Cómo instalar TeX aquí: (lo que se instala, la orden).
pub fn install_options() -> Vec<(&'static str, &'static str)> {
    if cfg!(windows) {
        return vec![("MiKTeX", "winget install --id MiKTeX.MiKTeX -e")];
    }
    if have("pacman") {
        vec![
            ("TeX Live", "sudo pacman -S --needed texlive-basic texlive-latex texlive-latexrecommended texlive-fontsrecommended texlive-binextra texlive-langspanish"),
            ("tectonic", "sudo pacman -S --needed tectonic"),
        ]
    } else if have("apt") {
        vec![("TeX Live", "sudo apt install -y latexmk texlive-latex-recommended texlive-fonts-recommended texlive-lang-spanish")]
    } else if have("dnf") {
        vec![("TeX Live", "sudo dnf install -y latexmk texlive-scheme-medium")]
    } else if have("zypper") {
        vec![("TeX Live", "sudo zypper install -y texlive-latexmk texlive-scheme-medium")]
    } else {
        vec![]
    }
}

struct Outcome {
    ok: bool,
    pdf: PathBuf,
    errors: Vec<TexError>,
    tail: String,
}

pub struct TexPreview {
    /// El fichero que se ve (el activo) y el que se compila (su raíz).
    pub src: PathBuf,
    pub main: PathBuf,
    program: Option<String>,
    pub pdf: Option<crate::media::PdfView>,
    job: Option<Job<Outcome>>,
    /// La fecha del fichero de la última compilación.
    built: Option<SystemTime>,
    checked: Instant,
    pub errors: Vec<TexError>,
    tail: String,
    pub engine: Option<Engine>,
    started: Option<Instant>,
    failed: bool,
}

impl TexPreview {
    pub fn new(src: &Path, text: &str) -> Self {
        let (root, program) = magic(text);
        let main = root.and_then(|r| src.parent().map(|d| crate::sys::canon(&d.join(r)))).filter(|p| p.is_file()).unwrap_or_else(|| src.to_path_buf());
        Self {
            src: src.to_path_buf(),
            main,
            engine: engine(program.as_deref()),
            program,
            pdf: None,
            job: None,
            built: None,
            checked: Instant::now() - Duration::from_secs(10),
            errors: Vec::new(),
            tail: String::new(),
            started: None,
            failed: false,
        }
    }

    fn mtime(&self) -> Option<SystemTime> {
        let a = std::fs::metadata(&self.src).and_then(|m| m.modified()).ok();
        let b = std::fs::metadata(&self.main).and_then(|m| m.modified()).ok();
        a.max(b)
    }

    /// Compila si ha cambiado algo desde la última vez (y no se está ya).
    fn tick(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            if let Some((_, r)) = job::take(&mut self.job) {
                self.started = None;
                let o = r.unwrap_or_else(|e| Outcome { ok: false, pdf: PathBuf::new(), errors: Vec::new(), tail: e.to_string() });
                self.errors = o.errors;
                self.tail = o.tail;
                self.failed = !o.ok;
                if o.pdf.is_file() {
                    // El PDF nuevo, por donde se iba y con el mismo tamaño.
                    let mut v = crate::media::PdfView::open(&o.pdf);
                    // Una vista previa: sin barra ni nada que rellenar.
                    v.chrome = false;
                    v.editable = false;
                    if let Some(old) = &self.pdf {
                        v.scroll = old.scroll;
                        v.zoom = old.zoom;
                        v.two = old.two;
                    }
                    self.pdf = Some(v);
                }
            }
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        if self.checked.elapsed() < Duration::from_millis(500) {
            ctx.request_repaint_after(Duration::from_millis(600));
            return;
        }
        self.checked = Instant::now();
        if self.engine.is_none() {
            // Puede que se acabe de instalar.
            self.engine = engine(self.program.as_deref());
            if self.engine.is_none() {
                ctx.request_repaint_after(Duration::from_secs(2));
                return;
            }
        }
        let m = self.mtime();
        if m.is_some() && m == self.built {
            ctx.request_repaint_after(Duration::from_millis(600));
            return;
        }
        self.built = m;
        let Some(e) = self.engine else { return };
        let out = out_dir(&self.main);
        let _ = std::fs::create_dir_all(&out);
        let mut cmd = command(e, &self.main, &out, self.program.as_deref());
        crate::procs::own_group(cmd.stdin(std::process::Stdio::null()));
        let main = self.main.clone();
        self.started = Some(Instant::now());
        self.job = Some(Job::start("LaTeX", ctx, move |stop| {
            let stem = main.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            // Al cerrar la vista previa se para; y si no acaba nunca, también.
            let res = crate::sys::output_until(&mut cmd, Duration::from_secs(600), 8 << 20, stop.flag());
            let (ok, text) = match res {
                Ok((o, _)) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
                Err(e) => (false, e.to_string()),
            };
            let log = std::fs::read_to_string(out.join(format!("{stem}.log"))).unwrap_or_default();
            let dir = main.parent().unwrap_or(Path::new(".")).to_path_buf();
            let mut errors = parse_log(&log, &dir, &main);
            if errors.is_empty() {
                errors = parse_log(&text, &dir, &main);
            }
            let tail: String = text.lines().rev().filter(|l| !l.trim().is_empty()).take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            Outcome { ok, pdf: out.join(format!("{stem}.pdf")), errors, tail }
        }));
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

impl App {
    /// La vista previa de LaTeX en `rect`. Devuelve si se ha pulsado en ella.
    pub fn tex_preview_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look, interactive: bool, steps: i32) -> bool {
        let t = lk.t.clone();
        let s = lk.size;
        let Some(doc) = self.docs.get(self.active) else { return false };
        let Some(path) = doc.path.clone() else {
            ui.painter().rect_filled(rect, 0.0, t.surface);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr("Guarda el fichero para verlo compilado"), ui_font(s), t.muted);
            return false;
        };
        if self.tex.as_ref().is_none_or(|tp| tp.src != path) {
            let text = doc.buf.text();
            self.tex = Some(Box::new(TexPreview::new(&path, &text)));
        }
        let ctx = ui.ctx().clone();
        let tp = self.tex.as_mut().unwrap();
        tp.tick(&ctx);
        let p = ui.painter().clone();
        if tp.engine.is_none() {
            p.rect_filled(rect, 0.0, t.surface);
            let mut y = rect.center().y - 60.0;
            p.text(pos2(rect.center().x, y), Align2::CENTER_CENTER, tr("Para la vista previa de LaTeX hace falta TeX"), ui_bold(s), t.fg);
            y += 26.0;
            p.text(pos2(rect.center().x, y), Align2::CENTER_CENTER, tr("latexmk, tectonic, pdflatex, xelatex o lualatex"), ui_font(s * 0.9), t.muted);
            y += 30.0;
            let bh = (s * 2.3).round();
            for (k, (what, cmd)) in install_options().into_iter().enumerate() {
                let r = Rect::from_center_size(pos2(rect.center().x, y + bh * 0.5), vec2(220.0, bh));
                let resp = outline_button(ui, r, Id::unique(("tex-install", k)), &format!("{} {what}", tr("Instalar")), lk, k == 0);
                if resp.clicked() {
                    self.actions.push(Action::RunTask(format!("{} {what}", tr("Instalar")), cmd.to_string()));
                }
                resp.on_hover_text(cmd);
                y += bh + 8.0;
            }
            return false;
        }
        // Los errores, debajo del PDF.
        let row_h = (s * 1.7).round();
        let shown = tp.errors.len().min(5);
        let err_h = if shown > 0 { row_h * shown as f32 + 10.0 } else if tp.failed && tp.pdf.is_none() { row_h * 6.0 } else { 0.0 };
        let view = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - err_h));
        let mut clicked = false;
        match tp.pdf.as_mut() {
            Some(pdf) => {
                if steps != 0 {
                    pdf.step_zoom(steps);
                }
                if interactive {
                    self.momentum_skip.push(view);
                }
                clicked = pdf.ui(ui, view, lk, interactive, false);
            }
            None => {
                p.rect_filled(view, 0.0, t.surface);
                let msg = if tp.job.is_some() { tr("Compilando…") } else { tr("No ha salido el PDF") };
                p.text(view.center(), Align2::CENTER_CENTER, msg, ui_font(s), t.muted);
            }
        }
        // «Compilando…» arriba a la derecha.
        if tp.started.is_some_and(|st| st.elapsed() > Duration::from_millis(250)) {
            let label = tr("Compilando…");
            let w = crate::widgets::text_w(&p, &label, ui_font(s * 0.9)) + 20.0;
            let r = Rect::from_min_size(pos2(view.right() - w - 18.0, view.top() + 8.0), vec2(w, row_h));
            p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            p.text(r.center(), Align2::CENTER_CENTER, label, ui_font(s * 0.9), t.fg);
        }
        if err_h > 0.0 {
            let band = Rect::from_min_max(pos2(rect.left(), view.bottom()), rect.max);
            p.rect_filled(band, 0.0, t.surface);
            p.line_segment([band.left_top(), band.right_top()], egui::Stroke::new(1.0, t.border));
            if shown == 0 {
                let mut y = band.top() + 8.0;
                for l in tp.tail.lines() {
                    p.text(pos2(band.left() + 12.0, y), Align2::LEFT_TOP, crate::widgets::elide(&p, l, crate::widgets::mono(s * 0.85), band.width() - 24.0), crate::widgets::mono(s * 0.85), t.red);
                    y += row_h * 0.9;
                }
            }
            for (k, e) in tp.errors.iter().take(shown).enumerate() {
                let r = Rect::from_min_size(pos2(band.left() + 4.0, band.top() + 5.0 + k as f32 * row_h), vec2(band.width() - 8.0, row_h));
                let resp = ui.interact(r, Id::unique(("tex-err", k)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r, lk.radius, t.raised);
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let name = e.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let text = format!("{name}:{}  {}", e.line, e.msg);
                p.circle_filled(pos2(r.left() + 10.0, r.center().y), 3.5, t.red);
                p.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, crate::widgets::elide(&p, &text, ui_font(s * 0.92), r.width() - 30.0), ui_font(s * 0.92), t.fg);
                if resp.clicked() {
                    self.actions.push(Action::OpenAt(e.file.clone(), e.line.saturating_sub(1), 0));
                }
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineas_magicas() {
        let (r, p) = magic("% !TEX root = ../tesis.tex\n% !TEX program = xelatex\n\\section{Hola}\n");
        assert_eq!(r.as_deref(), Some("../tesis.tex"));
        assert_eq!(p.as_deref(), Some("xelatex"));
        assert_eq!(magic("\\documentclass{article}\n% !TEX root = x.tex").0, None);
    }

    #[test]
    fn errores_del_registro() {
        let dir = Path::new("/d");
        let main = Path::new("/d/main.tex");
        let log = "This is pdfTeX\n./main.tex:12: Undefined control sequence.\nl.12 \\foo\n./cap/uno.tex:3: Missing $ inserted.\n";
        let e = parse_log(log, dir, main);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0], TexError { file: PathBuf::from("/d/main.tex"), line: 12, msg: "Undefined control sequence.".into() });
        assert_eq!(e[1].file, PathBuf::from("/d/cap/uno.tex"));
        let old = "! Missing } inserted.\n<inserted text>\n}\nl.7 \\end{document}\n";
        let e = parse_log(old, dir, main);
        assert_eq!(e[0].line, 7);
        let tectonic = "error: main.tex:5: Undefined control sequence\n";
        assert_eq!(parse_log(tectonic, dir, main)[0].line, 5);
    }
}
