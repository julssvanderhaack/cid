//! Buscar en todos los ficheros del proyecto: lo hace `rg` (o `grep` si no
//! está) en otro hilo, y lo encontrado sale agrupado por fichero en el panel
//! de Buscar; un clic lleva a la línea.

use crate::app::{Action, App};
use crate::job::{self, Job};
use crate::theme::{alpha, mix};
use crate::widgets::{button, checkbox, elide, field, mono, text_w, ui_bold, ui_font, Look};
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Id, Key, Rect, Sense, Ui};
use std::path::Path;
use std::time::Instant;

const HIT_MAX: usize = 5000;

pub enum Row {
    File {
        file: usize,
        count: usize,
    },
    /// `raw`: la línea entera, como está en el fichero (para reemplazar en ella).
    Hit {
        file: usize,
        line: usize,
        col: usize,
        text: String,
        hl: (usize, usize),
        raw: Vec<u8>,
    },
}

struct Found {
    files: Vec<String>,
    rows: Vec<Row>,
    hits: usize,
    truncated: bool,
    error: Option<String>,
    re: Option<regex::bytes::Regex>,
}

#[derive(Default)]
pub struct ProjectSearch {
    /// El panel de Buscar está en «proyecto» y no en «fichero».
    pub on: bool,
    pub query: String,
    pub regex: bool,
    pub word: bool,
    pub focus: bool,
    /// Se ha renombrado o borrado algo: repetir la búsqueda.
    pub rerun: bool,
    /// La fila del último clic derecho (se marca mientras su menú está abierto).
    marked: Option<usize>,
    /// Reemplazar: si se está en ello, por qué, si hay que llevar el teclado a
    /// su caja, las líneas que no se tocan y lo ya hecho, para deshacerlo.
    pub replacing: bool,
    pub replace: String,
    pub focus_replace: bool,
    pub off: std::collections::HashSet<(String, usize)>,
    pub undo: Vec<crate::replace::Batch>,
    /// La búsqueda de la lista: qué, con expresión regular, palabra completa y
    /// sin mirar mayúsculas; y la misma, preparada.
    pub ran: Option<(String, bool, bool, bool)>,
    pub re: Option<regex::bytes::Regex>,
    typed: Option<(String, Instant)>,
    job: Option<Job<Found>>,
    pub files: Vec<String>,
    pub rows: Vec<Row>,
    hits: usize,
    truncated: bool,
    error: Option<String>,
    scroll: f32,
    closed: std::collections::HashSet<usize>,
}

impl ProjectSearch {
    /// La lista es la de lo que está escrito, y está entera.
    pub fn settled(&self) -> bool {
        self.job.is_none() && self.typed.is_none() && !self.rerun
    }
}

/// Las líneas del proyecto que casan, por ficheros: `found` recibe la ruta
/// (relativa y con «/»), la línea y sus bytes, y dice si se sigue. Devuelve si
/// se han quedado líneas sin decir (muy largas, o demasiadas en un fichero).
fn grep(root: &Path, is_match: impl Fn(&[u8]) -> bool, mut found: impl FnMut(&str, usize, &[u8]) -> bool) -> bool {
    let mut files = crate::index::project_files(root);
    files.sort();
    let mut more = false;
    for f in files {
        if std::fs::metadata(&f).is_ok_and(|m| m.len() > 4_000_000) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&f) else { continue };
        // Los binarios, no.
        if bytes.iter().take(8000).any(|b| *b == 0) {
            continue;
        }
        let rel = f.strip_prefix(root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        let mut in_file = 0;
        let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let mut lines = body.split(|b| *b == b'\n').enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            if line.is_empty() && lines.peek().is_none() {
                break; // lo de detrás del último salto no es una línea
            }
            let line = if lines.peek().is_some() { line.strip_suffix(b"\r").unwrap_or(line) } else { line };
            if !is_match(line) {
                continue;
            }
            if line.len() > 600 {
                more = true;
                continue;
            }
            if !found(&rel, i, line) {
                return true;
            }
            in_file += 1;
            if in_file >= 400 {
                more = true;
                break;
            }
        }
    }
    more
}

/// La búsqueda, preparada.
fn build(query: &str, regex: bool, word: bool, ignore_case: bool) -> Result<regex::bytes::Regex, regex::Error> {
    let pat = if regex { query.to_string() } else { regex::escape(query) };
    let pat = if word { format!(r"\b(?:{pat})\b") } else { pat };
    regex::bytes::RegexBuilder::new(&pat).case_insensitive(ignore_case).build()
}

/// Lo que haría `grep -rn`: «ruta:línea:texto» de cada línea del proyecto
/// que casa con `re` (hasta `max`), con las rutas relativas y con «/».
pub fn native_grep(root: &Path, re: &regex::Regex, max: usize) -> String {
    let (mut out, mut hits) = (String::new(), 0);
    grep(
        root,
        |l| re.is_match(&String::from_utf8_lossy(l)),
        |rel, i, line| {
            out.push_str(&format!("{rel}:{}:{}\n", i + 1, String::from_utf8_lossy(line)));
            hits += 1;
            hits < max
        },
    );
    out
}

fn search(root: &Path, query: &str, regex: bool, word: bool, ignore_case: bool) -> Found {
    let mut found = Found { files: vec![], rows: vec![], hits: 0, truncated: false, error: None, re: None };
    let re = match build(query, regex, word, ignore_case) {
        Ok(re) => re,
        Err(e) => {
            found.error = Some(e.to_string().lines().last().unwrap_or("").trim().to_string());
            return found;
        }
    };
    // Se busca aquí mismo (sin ripgrep ni grep).
    let mut head = 0; // la fila del fichero
    found.truncated = grep(
        root,
        |l| re.is_match(l),
        |path, line, raw| {
            if found.hits >= HIT_MAX {
                return false;
            }
            if found.files.last().is_none_or(|f| f != path) {
                found.files.push(path.to_string());
                head = found.rows.len();
                found.rows.push(Row::File { file: found.files.len() - 1, count: 0 });
            }
            if let Row::File { count, .. } = &mut found.rows[head] {
                *count += 1;
            }
            // Dónde está en la línea, en caracteres; y la línea sin su sangría.
            let body = String::from_utf8_lossy(raw);
            let chars = |to: usize| String::from_utf8_lossy(&raw[..to]).chars().count();
            let (a, b) = re.find(raw).map(|m| (chars(m.start()), chars(m.end()))).unwrap_or((0, 0));
            let lead = body.chars().take_while(|c| c.is_whitespace()).count().min(a);
            let text: String = body.chars().skip(lead).take(240).map(|c| if c == '\t' { ' ' } else { c }).collect();
            found.rows.push(Row::Hit { file: found.files.len() - 1, line, col: a, text, hl: (a - lead, b - lead), raw: raw.to_vec() });
            found.hits += 1;
            true
        },
    );
    found.re = Some(re);
    found
}

impl App {
    /// Los usos de un nombre que ha dado el servidor de lenguaje, en el panel
    /// de Buscar (agrupados por fichero, como una búsqueda).
    pub fn show_usages(&mut self, word: &str, mut list: Vec<(std::path::PathBuf, usize, usize)>) {
        list.sort();
        let mut cache = std::collections::HashMap::new();
        let mut found = Found { files: vec![], rows: vec![], hits: 0, truncated: false, error: None, re: None };
        let n = word.chars().count();
        let mut file_row = 0;
        for (p, line, col) in &list {
            let rel = p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned();
            if found.files.last() != Some(&rel) {
                found.files.push(rel);
                found.rows.push(Row::File { file: found.files.len() - 1, count: 0 });
                file_row = found.rows.len() - 1;
            }
            if let Row::File { count, .. } = &mut found.rows[file_row] {
                *count += 1;
            }
            let body = self.line_of_file(p, *line, &mut cache);
            let lead = body.chars().take_while(|c| c.is_whitespace()).count().min(*col);
            let shown: String = body.chars().skip(lead).take(240).map(|c| if c == '\t' { ' ' } else { c }).collect();
            found.rows.push(Row::Hit {
                file: found.files.len() - 1,
                line: *line,
                col: *col,
                text: shown,
                hl: (col - lead, col - lead + n),
                raw: body.into_bytes(),
            });
            found.hits += 1;
        }
        let ps = &mut self.psearch;
        ps.query = word.to_string();
        ps.regex = false;
        ps.word = true;
        ps.ran = Some((ps.query.clone(), false, true, self.settings.ignore_case));
        ps.re = build(word, false, true, self.settings.ignore_case).ok();
        ps.off.clear();
        ps.rerun = false;
        ps.typed = None;
        ps.job = None;
        ps.files = found.files;
        ps.rows = found.rows;
        ps.hits = found.hits;
        ps.truncated = false;
        ps.error = None;
        ps.scroll = 0.0;
        ps.closed.clear();
        ps.on = true;
        self.settings.sidebar = true;
        self.side = crate::app::SideTab::Search;
        self.say(format!("{} «{word}»: {}", crate::i18n::tr("Usos de"), list.len()), false);
    }

    /// La ruta entera de uno de los ficheros encontrados (que vienen con «/»).
    pub fn found_path(&self, file: usize) -> std::path::PathBuf {
        let mut p = self.root.clone();
        p.extend(self.psearch.files[file].split('/'));
        p
    }

    /// Lo encontrado, en una pestaña: se puede leer entero, buscar en ello y
    /// un doble clic en una línea lleva a ella.
    pub fn search_to_tab(&mut self) {
        if self.psearch.rows.is_empty() {
            return;
        }
        let q = self.psearch.ran.as_ref().map(|r| r.0.clone()).unwrap_or_default();
        let tr = crate::i18n::tr;
        let mut text = format!("{} «{q}» · {} {} {} {}\n", tr("Buscar"), self.psearch.hits, tr("resultados en"), self.psearch.files.len(), tr("ficheros"));
        text.push_str(&format!("{}\n", tr("(Doble clic en una línea para ir a ella)")));
        let mut targets: Vec<Option<(std::path::PathBuf, usize, usize)>> = vec![None, None];
        let mut marks = Vec::new();
        for row in &self.psearch.rows {
            match row {
                Row::File { file, count } => {
                    text.push_str(&format!("\n{} ({count})\n", self.psearch.files[*file]));
                    targets.push(None);
                    targets.push(Some((self.found_path(*file), 0, 0)));
                }
                Row::Hit { file, line, col, text: t, hl, .. } => {
                    let head = format!("{:>6}:  ", line + 1);
                    let n = head.chars().count();
                    marks.push(crate::search::Match { line: targets.len(), start: n + hl.0, end: n + hl.1 });
                    text.push_str(&head);
                    text.push_str(t);
                    text.push('\n');
                    targets.push(Some((self.found_path(*file), *line, *col)));
                }
            }
        }
        self.open_scratch(&format!("{} «{q}»", tr("Búsqueda")), &text);
        if let Some(d) = self.docs.last() {
            self.search_tabs.insert(d.id, (targets, marks));
        }
        self.active = self.docs.len() - 1;
    }

    /// Doble clic en una pestaña de búsqueda: al fichero y la línea.
    pub fn search_tab_jump(&mut self) {
        let Some(d) = self.doc() else { return };
        let line = d.buf.line_of(d.caret);
        if let Some(Some((path, l, c))) = self.search_tabs.get(&d.id).and_then(|(t, _)| t.get(line)).cloned() {
            self.actions.push(Action::OpenAt(path, l, c));
        }
    }

    pub fn find_in_project(&mut self) {
        let sel = self.doc().and_then(|d| d.selected_text()).filter(|s| !s.contains('\n') && !s.is_empty());
        if let Some(s) = sel {
            self.psearch.query = s;
        }
        self.settings.sidebar = true;
        self.side = crate::app::SideTab::Search;
        self.psearch.on = true;
        self.psearch.focus = true;
    }

    pub fn run_project_search(&mut self) {
        let ps = &mut self.psearch;
        let key = (ps.query.clone(), ps.regex, ps.word, self.settings.ignore_case);
        ps.typed = None;
        if ps.ran.as_ref() == Some(&key) && ps.job.is_none() {
            return;
        }
        ps.ran = Some(key.clone());
        ps.off.clear();
        ps.scroll = 0.0;
        ps.closed.clear();
        if key.0.is_empty() {
            ps.re = None;
            ps.rows.clear();
            ps.files.clear();
            ps.hits = 0;
            ps.error = None;
            ps.job = None;
            return;
        }
        let root = self.root.clone();
        ps.job = Some(Job::start("buscar en el proyecto", &self.ctx, move |_| search(&root, &key.0, key.1, key.2, key.3)));
    }

    /// Recoge lo encontrado y repite la búsqueda si hace falta.
    pub fn search_tick(&mut self) {
        // Lo que llega del hilo.
        if let Some((_, r)) = job::take(&mut self.psearch.job) {
            let ps = &mut self.psearch;
            match r {
                Ok(found) => {
                    ps.files = found.files;
                    ps.rows = found.rows;
                    ps.hits = found.hits;
                    ps.truncated = found.truncated;
                    ps.error = found.error;
                    ps.re = found.re;
                }
                Err(e) => ps.error = Some(e.to_string()),
            }
        }
        // Lo encontrado puede ya no estar donde estaba.
        if std::mem::take(&mut self.psearch.rerun) && self.psearch.ran.is_some() {
            // Lo que se había dejado fuera sigue fuera.
            let off = std::mem::take(&mut self.psearch.off);
            self.psearch.ran = None;
            self.run_project_search();
            self.psearch.off = off;
        }
    }

    /// El panel, debajo del conmutador fichero / proyecto.
    pub fn project_search_panel(&mut self, ui: &mut Ui, rect: Rect, top: f32, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let x = rect.left() + 14.0;
        let w = rect.width() - 28.0;
        let fh = (s * 2.6).round();
        let mut y = top;
        let enter = ui.input(|i| i.key_pressed(Key::Enter));

        self.search_tick();
        let qid = Id::unique("psearch-query");
        let before = self.psearch.query.clone();
        let resp = field(ui, Rect::from_min_size(pos2(x, y), vec2(w, fh)), qid, &mut self.psearch.query, "Buscar en el proyecto (Ctrl+Shift+F)", lk, false);
        if std::mem::take(&mut self.psearch.focus) {
            ui.memory_mut(|m| m.request_focus(qid));
        }
        if self.psearch.query != before {
            self.psearch.typed = Some((self.psearch.query.clone(), Instant::now()));
        }
        if resp.lost_focus() && enter {
            self.run_project_search();
            ui.memory_mut(|m| m.request_focus(qid));
        }
        y += fh + 8.0;
        let bh = (s * 2.3).round();
        let mut changed = false;
        let mut ignore = self.settings.ignore_case;
        if checkbox(ui, pos2(x, y), bh, Id::unique("ps-case"), "Ignorar mayúsculas", &mut ignore, lk).0 {
            self.settings.ignore_case = ignore;
            self.settings.save();
            changed = true;
        }
        y += bh + 2.0;
        let mut word = self.psearch.word;
        let (hit, end) = checkbox(ui, pos2(x, y), bh, Id::unique("ps-word"), "Palabra completa", &mut word, lk);
        if hit {
            self.psearch.word = word;
            changed = true;
        }
        let mut regex = self.psearch.regex;
        let rx_pos = if end + 150.0 < rect.right() { pos2(end + 14.0, y) } else { pos2(x, y + bh + 2.0) };
        if checkbox(ui, rx_pos, bh, Id::unique("ps-regex"), "Expresión regular", &mut regex, lk).0 {
            self.psearch.regex = regex;
            changed = true;
        }
        y = rx_pos.y + bh + 2.0;
        checkbox(ui, pos2(x, y), bh, Id::unique("ps-replacing"), "Reemplazar", &mut self.psearch.replacing, lk);
        y += bh + 6.0;
        if self.psearch.replacing {
            let rid = Id::unique("psearch-replace");
            field(ui, Rect::from_min_size(pos2(x, y), vec2(w, fh)), rid, &mut self.psearch.replace, "Reemplazar por (Ctrl+H)", lk, false);
            if std::mem::take(&mut self.psearch.focus_replace) {
                ui.memory_mut(|m| m.request_focus(rid));
            }
            y += fh + 8.0;
            let (n, _) = self.psearch.chosen_count();
            let half = (w - 6.0) * 0.5;
            let label = format!("{} ({n})", crate::i18n::tr("Reemplazar"));
            let ready = n > 0 && self.psearch.settled() && self.menu.is_none() && self.dialog.is_none();
            if button(ui, Rect::from_min_size(pos2(x, y), vec2(half, bh)), Id::unique("ps-replace"), &label, lk, ready, false).clicked() && ready {
                self.replace_in_project();
            }
            let undo = !self.psearch.undo.is_empty();
            let r = Rect::from_min_size(pos2(x + half + 6.0, y), vec2(half, bh));
            let resp = button(ui, r, Id::unique("ps-undo"), "Deshacer", lk, undo, false);
            if resp.clicked() && undo {
                self.undo_replace();
            }
            resp.on_hover_text(crate::i18n::tr("Deshacer el último reemplazo, en todos sus ficheros"));
            y += bh + 8.0;
        }
        // Se busca solo, un momento después de dejar de escribir.
        let due = self.psearch.typed.as_ref().is_some_and(|(_, at)| at.elapsed().as_millis() > 350);
        if self.psearch.typed.is_some() && !due {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
        if changed || (due && (self.psearch.query.chars().count() >= 2 || self.psearch.query.is_empty())) {
            self.run_project_search();
        }

        // El resumen.
        let ps = &self.psearch;
        let (summary, bad) = if let Some(e) = &ps.error {
            (e.clone(), true)
        } else if ps.job.is_some() {
            ("Buscando…".to_string(), false)
        } else if ps.ran.as_ref().is_none_or(|k| k.0.is_empty()) {
            (String::new(), false)
        } else if ps.hits == 0 {
            ("Sin resultados".to_string(), false)
        } else {
            let more = if ps.truncated { "+" } else { "" };
            (format!("{}{more} resultados en {} ficheros", ps.hits, ps.files.len()), false)
        };
        // Abrirlo todo en una pestaña.
        let mut w = w;
        if self.psearch.hits > 0 && self.psearch.job.is_none() {
            let br = Rect::from_center_size(pos2(x + w - 11.0, y + s * 0.8), vec2(22.0, 22.0));
            let resp = crate::widgets::icon_button(ui, br, Id::unique("ps-tab"), crate::widgets::Icon::Tabs, lk, false, true);
            if resp.clicked() {
                self.actions.push(Action::SearchTab);
            }
            resp.on_hover_text(crate::i18n::tr("Abrir los resultados en una pestaña"));
            w -= 28.0;
        }
        let summary = elide(ui.painter(), &crate::i18n::tr(&summary), ui_font(s), w);
        ui.painter().text(pos2(x + 2.0, y + s * 0.8), Align2::LEFT_CENTER, summary, ui_font(s), if bad { t.red } else { t.muted });
        y += s * 1.9;

        // La lista.
        let list = Rect::from_min_max(pos2(rect.left(), y), rect.max);
        let row_h = (s * 1.95).round();
        let visible: Vec<usize> = {
            let ps = &self.psearch;
            ps.rows
                .iter()
                .enumerate()
                .filter(|(_, r)| match r {
                    Row::File { .. } => true,
                    Row::Hit { file, .. } => !ps.closed.contains(file),
                })
                .map(|(i, _)| i)
                .collect()
        };
        let modal = self.menu.is_some() || self.dialog.is_some();
        if !modal && ui.rect_contains_pointer(list) {
            self.psearch.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.psearch.scroll = self.psearch.scroll.clamp(0.0, (visible.len() as f32 * row_h - list.height() + 8.0).max(0.0));
        let scroll = self.psearch.scroll;
        let p = ui.painter_at(list);
        let first = (scroll / row_h) as usize;
        let font = mono(s * 0.95);
        let mut toggle = None;
        let mut open = None;
        let mut context = None;
        if self.menu.is_none() {
            self.psearch.marked = None;
        }
        let marked = self.psearch.marked;
        let replacing = self.psearch.replacing;
        let mut flip = None;
        let clip = ui.clip_rect();
        for (k, &i) in visible.iter().enumerate().skip(first).take((list.height() / row_h) as usize + 2) {
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top() + k as f32 * row_h - scroll), vec2(list.width() - 16.0, row_h));
            let resp = ui.interact(r.intersect(list), Id::unique(("ps-row", i)), Sense::click());
            if marked == Some(i) {
                p.rect_filled(r, lk.radius.min(6.0), t.raised);
            } else if resp.hovered() {
                p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.7));
            }
            // El clic derecho: el menú del fichero, como en el explorador.
            if resp.secondary_clicked() {
                if let Some(at) = resp.interact_pointer_pos() {
                    context = Some((i, at));
                }
            }
            // Con «Reemplazar», cada fila lleva su casilla: si va a cambiar.
            let mut r = r;
            if replacing {
                let mut on = self.psearch.row_chosen(i);
                ui.set_clip_rect(list.intersect(clip));
                if checkbox(ui, pos2(r.left() + 2.0, r.top()), row_h, Id::unique(("ps-on", i)), "", &mut on, lk).0 {
                    flip = Some((i, on));
                }
                ui.set_clip_rect(clip);
                r.min.x += s * 1.15 + 6.0;
            }
            match &self.psearch.rows[i] {
                Row::File { file, count } => {
                    let path = &self.psearch.files[*file];
                    let (dir, name) = match path.rfind('/') {
                        Some(k) => (&path[..k], &path[k + 1..]),
                        None => ("", path.as_str()),
                    };
                    let closed = self.psearch.closed.contains(file);
                    let icon = if closed { crate::widgets::Icon::ChevronRight } else { crate::widgets::Icon::ChevronDown };
                    crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), vec2(8.0, 8.0)), icon, t.muted, t.muted);
                    let cnt = count.to_string();
                    let cw = text_w(&p, &cnt, ui_font(s * 0.9)) + 12.0;
                    let name = elide(&p, name, ui_bold(s), r.width() - 30.0 - cw);
                    let nw = text_w(&p, &name, ui_bold(s));
                    p.text(pos2(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, name, ui_bold(s), t.blue);
                    let room = r.width() - 30.0 - cw - nw - 8.0;
                    if room > 30.0 && !dir.is_empty() {
                        let dir = elide(&p, dir, ui_font(s * 0.92), room);
                        p.text(pos2(r.left() + 26.0 + nw, r.center().y), Align2::LEFT_CENTER, dir, ui_font(s * 0.92), t.muted);
                    }
                    p.text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, cnt, ui_font(s * 0.9), t.muted);
                    if resp.clicked() {
                        toggle = Some(*file);
                    }
                }
                Row::Hit { file, line, col, text, hl, raw } => {
                    let num_w = s * 3.0;
                    p.text(pos2(r.left() + num_w, r.center().y), Align2::RIGHT_CENTER, line + 1, font.clone(), t.muted);
                    let mut job = LayoutJob::default();
                    let plain = TextFormat::simple(font.clone(), t.fg);
                    let chars: Vec<char> = text.chars().collect();
                    let (a, b) = (hl.0.min(chars.len()), hl.1.min(chars.len()));
                    // Si lo encontrado queda lejos, la línea se recorta por delante.
                    let skip = if a > 24 { a - 12 } else { 0 };
                    if skip > 0 {
                        job.append("…", 0.0, TextFormat::simple(font.clone(), t.muted));
                    }
                    job.append(&chars[skip..a].iter().collect::<String>(), 0.0, plain.clone());
                    let mut marked = TextFormat::simple(font.clone(), t.fg);
                    marked.background = alpha(t.warn, 0.35);
                    match self.psearch.re.as_ref().filter(|_| replacing && self.psearch.chosen(*file, *line)) {
                        // Lo que se quita, tachado, y lo que se pone, detrás.
                        Some(re) => {
                            let show = |b: &[u8]| String::from_utf8_lossy(b).replace('\t', " ");
                            marked.background = alpha(t.red, 0.25);
                            marked.strikethrough = egui::Stroke::new(1.0, t.red);
                            let mut new = TextFormat::simple(font.clone(), t.fg);
                            new.background = alpha(t.green, 0.3);
                            let mut at = None;
                            for (k, text) in crate::replace::swaps(re, raw, &self.psearch.with(&self.psearch.replace)) {
                                if let Some(at) = at {
                                    job.append(&show(&raw[at..k.start]), 0.0, plain.clone());
                                }
                                at = Some(k.end);
                                job.append(&show(&raw[k]), 0.0, marked.clone());
                                job.append(&show(&text), 0.0, new.clone());
                            }
                            job.append(&show(&raw[at.unwrap_or(raw.len())..]), 0.0, plain);
                        }
                        None => {
                            job.append(&chars[a..b].iter().collect::<String>(), 0.0, marked);
                            job.append(&chars[b..].iter().collect::<String>(), 0.0, plain);
                        }
                    }
                    let g = p.layout_job(job);
                    let clip = Rect::from_min_max(pos2(r.left() + num_w + 8.0, r.top()), r.max).intersect(list);
                    p.with_clip_rect(clip).galley(pos2(r.left() + num_w + 8.0, r.center().y - g.size().y * 0.5), g, t.fg);
                    if resp.clicked() {
                        open = Some((self.found_path(*file), *line, *col));
                    }
                }
            }
        }
        if let Some((i, on)) = flip {
            self.psearch.choose(i, on);
        }
        if let Some(f) = toggle {
            if !self.psearch.closed.remove(&f) {
                self.psearch.closed.insert(f);
            }
        }
        if let Some((path, line, col)) = open {
            self.actions.push(Action::OpenAt(path, line, col));
        }
        if let Some((i, at)) = context {
            // En una línea, «Abrir» lleva a ella; en el fichero, a donde estuviera.
            let (path, open) = match self.psearch.rows[i] {
                Row::File { file, .. } => {
                    let path = self.found_path(file);
                    (path.clone(), Action::OpenPath(path))
                }
                Row::Hit { file, line, col, .. } => {
                    let path = self.found_path(file);
                    (path.clone(), Action::OpenAt(path, line, col))
                }
            };
            self.psearch.marked = Some(i);
            self.menu = Some(crate::dialogs::Menu::new(at, self.path_menu(&path, false, Some(open))));
        }
    }

    /// El conmutador «En el fichero / En el proyecto». Devuelve dónde sigue el panel.
    pub fn search_scope(&mut self, ui: &mut Ui, rect: Rect, y: f32, lk: &Look) -> f32 {
        let s = lk.size;
        let h = (s * 2.1).round();
        let w = ((rect.width() - 28.0 - 4.0) * 0.5).floor();
        for (k, (label, project)) in [("En el fichero", false), ("En el proyecto", true)].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(rect.left() + 14.0 + k as f32 * (w + 4.0), y), vec2(w, h));
            if button(ui, r, Id::unique(("search-scope", k)), label, lk, true, self.psearch.on == project).clicked() && self.psearch.on != project {
                self.psearch.on = project;
                if project {
                    if self.psearch.query.is_empty() {
                        self.psearch.query = self.search.query.clone();
                        self.psearch.typed = Some((self.psearch.query.clone(), Instant::now()));
                    }
                    self.psearch.focus = true;
                } else {
                    self.search.focus = 1;
                }
            }
        }
        y + h + 10.0
    }
}
