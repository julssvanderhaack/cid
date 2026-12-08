//! La agenda de las notas: un calendario del mes y los eventos, en
//! `~/.local/share/cid/notas/agenda.json` (compartido por todas las ventanas,
//! como las notas). Cada evento puede tener su nota, y cada día su nota de
//! diario. Se escribe también `agenda.ics`, para cualquier programa de
//! calendario, y avisa con una notificación cuando llega la hora.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::widgets::{elide, icon_button, ui_bold, ui_font, Icon, Look};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Event {
    pub id: u64,
    /// «2026-12-08».
    pub date: String,
    /// «10:30» (vacío: todo el día).
    pub time: String,
    pub end: String,
    pub title: String,
    /// La nota del evento (nombre del fichero en la carpeta de notas).
    pub note: String,
    pub notified: bool,
    /// Marcado como hecho (la casilla de la lista).
    pub done: bool,
    /// El último día, si dura varios («2026-12-10»; vacío: solo `date`).
    pub end_date: String,
}

impl Event {
    pub fn last_day(&self) -> &str {
        if self.end_date.is_empty() || self.end_date < self.date {
            &self.date
        } else {
            &self.end_date
        }
    }

    /// Si ocupa ese día (las fechas «aaaa-mm-dd» se comparan como texto).
    pub fn covers(&self, day: &str) -> bool {
        self.date.as_str() <= day && day <= self.last_day()
    }

    pub fn multi_day(&self) -> bool {
        self.last_day() != self.date
    }

    /// «8/12 10:30 – 10/12 12:00», «10:30–11:00» o «todo el día».
    pub fn when(&self) -> String {
        let short = |d: &str| ymd(d).map(|(_, m, dd)| format!("{dd}/{m}")).unwrap_or_default();
        if self.multi_day() {
            let a = if self.time.is_empty() { short(&self.date) } else { format!("{} {}", short(&self.date), self.time) };
            let b = if self.end.is_empty() { short(self.last_day()) } else { format!("{} {}", short(self.last_day()), self.end) };
            format!("{a} – {b}")
        } else if self.time.is_empty() {
            tr("todo el día").into_owned()
        } else if self.end.is_empty() {
            self.time.clone()
        } else {
            format!("{}–{}", self.time, self.end)
        }
    }
}

/// El formulario de un evento (nuevo o para cambiarlo).
#[derive(Clone, Debug, Default)]
pub struct EventForm {
    pub id: Option<u64>,
    pub title: String,
    pub all_day: bool,
    /// Fechas como se escriben («8/12/2026») y horas («10:30»).
    pub from: String,
    pub from_time: String,
    pub to: String,
    pub to_time: String,
    pub first: bool,
    pub error: String,
}

/// «2026-12-08» → «8/12/2026».
pub fn date_human(d: &str) -> String {
    ymd(d).map(|(y, m, dd)| format!("{dd}/{m}/{y}")).unwrap_or_default()
}

/// «8/12/2026», «8/12», «8-12-2026» o «2026-12-08» → «2026-12-08» (el año, si falta, el de `year`).
pub fn parse_date(s: &str, year: i64) -> Option<String> {
    let s = s.trim();
    if s.len() == 10 && s.as_bytes()[4] == b'-' {
        if let Some((y, m, d)) = ymd(s) {
            // También aquí se comprueba: «2026-13-01» no es una fecha.
            return ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| date_str(y, m, d));
        }
    }
    let parts: Vec<&str> = s.split(['/', '-', '.']).map(str::trim).collect();
    let (d, m, y) = match parts.as_slice() {
        [d, m] => (d.parse().ok()?, m.parse().ok()?, year),
        [d, m, y] => {
            let y: i64 = y.parse().ok()?;
            (d.parse().ok()?, m.parse().ok()?, if y < 100 { 2000 + y } else { y })
        }
        _ => return None,
    };
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| date_str(y, m, d))
}

const MONTH_NAMES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

/// Las fechas de un texto: «2026-12-11», «11/12», «11/12/2026» o «11 de
/// diciembre (de 2026)». Devuelve (primer carácter, carácter siguiente, «aaaa-mm-dd»).
pub fn find_dates(text: &str, year: i64) -> Vec<(usize, usize, String)> {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(\d{4}-\d{2}-\d{2}|\d{1,2}/\d{1,2}(?:/\d{2,4})?|\d{1,2} de (?:enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre)(?: de \d{4})?)\b").unwrap()
    });
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let s = m.as_str();
        let date = if s.contains(" de ") || s.contains(" DE ") {
            let low = s.to_lowercase();
            let parts: Vec<&str> = low.split(" de ").collect();
            let d: i64 = parts[0].trim().parse().unwrap_or(0);
            let mname = if parts[1] == "setiembre" { "septiembre" } else { parts[1] };
            let mo = MONTH_NAMES.iter().position(|n| *n == mname).map(|i| i as i64 + 1).unwrap_or(0);
            let y = parts.get(2).and_then(|y| y.trim().parse().ok()).unwrap_or(year);
            ((1..=12).contains(&mo) && d >= 1 && d <= days_in_month(y, mo)).then(|| date_str(y, mo, d))
        } else {
            parse_date(s, year)
        };
        if let Some(date) = date {
            let a = text[..m.start()].chars().count();
            out.push((a, a + s.chars().count(), date));
        }
    }
    out
}

/// Una tarea (casilla) de una nota que lleva una fecha.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTask {
    pub path: PathBuf,
    /// El párrafo dentro de la nota.
    pub b: usize,
    pub text: String,
    pub date: String,
    pub done: bool,
    /// El título de la nota.
    pub note: String,
}

/// Las tareas con fecha de una nota.
pub fn note_tasks_of(path: &std::path::Path, html: &str, year: i64) -> Vec<NoteTask> {
    use crate::rich::model::{Block, Kind};
    let page = crate::rich::html::page_from_html(html);
    let title = page.title();
    let mut out = Vec::new();
    for (b, block) in page.blocks.iter().enumerate() {
        if let Block::Text(p) = block {
            if let Kind::Todo(done) = p.kind {
                let text = p.text();
                if let Some((_, _, date)) = find_dates(&text, year).into_iter().next() {
                    out.push(NoteTask { path: path.to_path_buf(), b, text: text.trim().to_string(), date, done, note: title.clone() });
                }
            }
        }
    }
    out
}

/// «9», «9:30», «9.30» o «09:30» → «09:30».
pub fn parse_time(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (h, m) = s.split_once([':', '.']).unwrap_or((s, "0"));
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

impl EventForm {
    /// El evento que sale del formulario, o por qué no vale.
    pub fn to_event(&self) -> Result<Event, String> {
        // Lo rápido de antes también vale: «10:30 Dentista» o «9-11 Reunión» en el título.
        let (qt, qe, qtitle) = parse_event(&self.title);
        let quick = !qt.is_empty();
        let title = if quick { qtitle.trim() } else { self.title.trim() };
        if title.is_empty() {
            return Err(tr("Falta el título").into_owned());
        }
        let year = civil_from_days(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64 / 86400).unwrap_or(0)).0;
        let from = parse_date(&self.from, year).ok_or_else(|| tr("La fecha de inicio no se entiende (p. ej. 8/12/2026)").into_owned())?;
        let fy = ymd(&from).map(|x| x.0).unwrap_or(year);
        let to = if self.to.trim().is_empty() { from.clone() } else { parse_date(&self.to, fy).ok_or_else(|| tr("La fecha de fin no se entiende (p. ej. 10/12/2026)").into_owned())? };
        if to < from {
            return Err(tr("El final es antes del principio").into_owned());
        }
        let (time, end) = if quick {
            (qt, qe)
        } else if self.all_day {
            (String::new(), String::new())
        } else {
            let t = parse_time(&self.from_time).ok_or_else(|| tr("La hora de inicio no se entiende (p. ej. 10:30)").into_owned())?;
            let e = if self.to_time.trim().is_empty() { String::new() } else { parse_time(&self.to_time).ok_or_else(|| tr("La hora de fin no se entiende (p. ej. 11:00)").into_owned())? };
            if to == from && !e.is_empty() && e < t {
                return Err(tr("El final es antes del principio").into_owned());
            }
            (t, e)
        };
        Ok(Event { id: self.id.unwrap_or(0), date: from.clone(), end_date: if to == from { String::new() } else { to }, time, end, title: title.to_string(), ..Default::default() })
    }
}

#[derive(Default)]
pub struct Agenda {
    pub events: Vec<Event>,
    /// Las tareas con fecha de las notas, por fichero (con la fecha del fichero al leerlo).
    tasks: std::collections::HashMap<PathBuf, (Option<SystemTime>, Vec<NoteTask>)>,
    tasks_check: Option<Instant>,
    mtime: Option<SystemTime>,
    last_check: Option<Instant>,
    /// El mes que se ve (año, mes) y el día elegido.
    pub month: Option<(i64, i64)>,
    pub day: Option<String>,
    /// Ver la agenda en vez de la lista de notas.
    pub show: bool,
    today: (String, String, Option<Instant>),
}

pub fn file() -> PathBuf {
    crate::notes::dir().join("agenda.json")
}

/// Días desde 1970 de una fecha civil.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn ymd(s: &str) -> Option<(i64, i64, i64)> {
    let mut it = s.split('-');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

pub fn date_str(y: i64, m: i64, d: i64) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// 0 lunes … 6 domingo.
pub fn weekday(y: i64, m: i64, d: i64) -> i64 {
    (days_from_civil(y, m, d) + 3).rem_euclid(7)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
}

const MONTHS: [&str; 12] = ["Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre"];
const DAYS: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];
const WEEKDAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];

/// «10:30 Dentista», «10:30-11:00 Reunión» o «Cumpleaños de Ana».
pub fn parse_event(text: &str) -> (String, String, String) {
    let text = text.trim();
    let hm = |s: &str| -> Option<String> {
        let (h, m) = s.split_once([':', '.']).unwrap_or((s, "0"));
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60 && !s.is_empty()).then(|| format!("{h:02}:{m:02}"))
    };
    if let Some((first, rest)) = text.split_once(char::is_whitespace) {
        let (a, b) = first.split_once('-').map(|(a, b)| (a, Some(b))).unwrap_or((first, None));
        if a.contains([':', '.']) || first.contains('-') {
            if let Some(start) = hm(a) {
                let end = b.and_then(hm).unwrap_or_default();
                return (start, end, rest.trim().to_string());
            }
        }
    }
    (String::new(), String::new(), text.to_string())
}

fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n")
}

pub fn to_ics(events: &[Event]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Cid Text Editor//Agenda//ES\r\n");
    for e in events {
        let d = e.date.replace('-', "");
        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&format!("UID:cid-{}@cid\r\n", e.id));
        let last = e.last_day().replace('-', "");
        if e.time.is_empty() {
            let next = ymd(e.last_day()).map(|(y, m, dd)| civil_from_days(days_from_civil(y, m, dd) + 1)).map(|(y, m, dd)| format!("{y:04}{m:02}{dd:02}")).unwrap_or(d.clone());
            out.push_str(&format!("DTSTART;VALUE=DATE:{d}\r\nDTEND;VALUE=DATE:{next}\r\n"));
        } else {
            out.push_str(&format!("DTSTART:{d}T{}00\r\n", e.time.replace(':', "")));
            let end = if e.end.is_empty() { if e.multi_day() { "23:59".to_string() } else { e.time.clone() } } else { e.end.clone() };
            out.push_str(&format!("DTEND:{last}T{}00\r\n", end.replace(':', "")));
        }
        out.push_str(&format!("SUMMARY:{}\r\nEND:VEVENT\r\n", ics_escape(&e.title)));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

impl Agenda {
    /// Vuelve a mirar (cada pocos segundos) las tareas con fecha de las notas.
    pub fn scan_tasks(&mut self, year: i64) {
        if self.tasks_check.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            return;
        }
        self.tasks_check = Some(Instant::now());
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![crate::notes::dir()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if p.extension().is_none_or(|x| x != "html") {
                    continue;
                }
                let m = e.metadata().and_then(|m| m.modified()).ok();
                seen.insert(p.clone());
                if self.tasks.get(&p).is_some_and(|(t, _)| *t == m) {
                    continue;
                }
                let list = std::fs::read_to_string(&p).map(|h| note_tasks_of(&p, &h, year)).unwrap_or_default();
                self.tasks.insert(p, (m, list));
            }
        }
        self.tasks.retain(|p, _| seen.contains(p));
    }

    /// Que se vuelvan a leer ya (tras cambiar una).
    pub fn tasks_dirty(&mut self) {
        self.tasks_check = None;
    }

    pub fn note_tasks(&self) -> impl Iterator<Item = &NoteTask> {
        self.tasks.values().flat_map(|(_, v)| v.iter())
    }

    fn load(&mut self) {
        let f = file();
        let m = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
        if m == self.mtime && self.mtime.is_some() {
            return;
        }
        self.mtime = m;
        self.events = match std::fs::read_to_string(&f) {
            Ok(t) => serde_json::from_str(&t).unwrap_or_else(|_| {
                // No se entiende (una errata, marcas de conflicto de la
                // sincronización): se aparta antes de que un cambio lo pise.
                let _ = crate::fsutil::keep_bad(&f);
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        self.sort();
    }

    fn sort(&mut self) {
        self.events.sort_by(|a, b| (&a.date, a.time.is_empty(), &a.time).cmp(&(&b.date, b.time.is_empty(), &b.time)));
    }

    fn save(&mut self) {
        self.sort();
        let dir = crate::notes::dir();
        let _ = std::fs::create_dir_all(&dir);
        let f = file();
        let tmp = f.with_extension("json.tmp");
        if let Ok(t) = serde_json::to_string_pretty(&self.events) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &f);
            }
        }
        let _ = std::fs::write(dir.join("agenda.ics"), to_ics(&self.events));
        self.mtime = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    }

    /// Hoy y la hora, de `date` (con la zona del sistema), cada medio minuto.
    pub fn now(&mut self) -> (String, String) {
        if self.today.2.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            let out = Command::new("date").arg("+%Y-%m-%d %H:%M").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            let (d, h) = out.split_once(' ').unwrap_or(("1970-01-01", "00:00"));
            self.today = (d.to_string(), h.to_string(), Some(Instant::now()));
        }
        (self.today.0.clone(), self.today.1.clone())
    }
}

impl App {
    pub fn agenda_tick(&mut self) {
        if !self.settings.notes || self.agenda.last_check.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.agenda.last_check = Some(Instant::now());
        self.agenda.load();
        // Los avisos: lo que empieza ahora (y no hace más de 10 minutos).
        let (today, hm) = self.agenda.now();
        let now_min = |s: &str| s.split_once(':').map(|(h, m)| h.parse::<i64>().unwrap_or(0) * 60 + m.parse::<i64>().unwrap_or(0)).unwrap_or(0);
        let mut changed = false;
        for e in &mut self.agenda.events {
            if e.notified || e.done || e.date != today || e.time.is_empty() {
                continue;
            }
            let diff = now_min(&hm) - now_min(&e.time);
            if (0..=10).contains(&diff) {
                e.notified = true;
                changed = true;
                let _ = Command::new("notify-send").args(["-a", "Cid", "-i", "x-office-calendar", &format!("{} · {}", e.time, e.title), &tr("Agenda de Cid")]).spawn();
            }
        }
        if changed {
            self.agenda.save();
        }
        self.ctx.request_repaint_after(Duration::from_secs(30));
    }

    pub fn ask_event(&mut self, date: String) {
        let d = date_human(&date);
        let form = EventForm { title: String::new(), all_day: false, from: d.clone(), from_time: "10:00".into(), to: d, to_time: "11:00".into(), first: true, ..Default::default() };
        self.dialog = Some(crate::dialogs::Dialog::Event(Box::new(form)));
    }

    /// Cambiar un evento: el mismo formulario, con lo que tiene.
    pub fn edit_event(&mut self, id: u64) {
        self.agenda.load();
        let Some(e) = self.agenda.events.iter().find(|e| e.id == id) else { return };
        let form = EventForm {
            id: Some(id),
            title: e.title.clone(),
            all_day: e.time.is_empty(),
            from: date_human(&e.date),
            from_time: if e.time.is_empty() { "10:00".into() } else { e.time.clone() },
            to: date_human(e.last_day()),
            to_time: if e.time.is_empty() { "11:00".into() } else { e.end.clone() },
            first: true,
            error: String::new(),
        };
        self.dialog = Some(crate::dialogs::Dialog::Event(Box::new(form)));
    }

    /// Guarda lo del formulario (nuevo o cambiado).
    pub fn save_event(&mut self, mut ev: Event) {
        self.agenda.load();
        if let Some(old) = self.agenda.events.iter_mut().find(|e| e.id == ev.id && ev.id != 0) {
            // Se queda con su nota y su casilla; si cambia la hora, avisará otra vez.
            ev.note = std::mem::take(&mut old.note);
            ev.done = old.done;
            ev.notified = old.notified && old.date == ev.date && old.time == ev.time;
            *old = ev.clone();
        } else {
            ev.id = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0);
            self.agenda.events.push(ev.clone());
        }
        self.agenda.events.sort_by(|a, b| (&a.date, &a.time).cmp(&(&b.date, &b.time)));
        self.agenda.save();
        self.agenda.day = Some(ev.date.clone());
        if let Some((y, m, _)) = ymd(&ev.date) {
            self.agenda.month = Some((y, m));
        }
    }

    /// El formulario del evento. Devuelve si hay que cerrarlo.
    #[allow(clippy::too_many_arguments)]
    pub fn event_form_ui(&mut self, ui: &mut Ui, full: Rect, f: &mut EventForm, lk: &Look, id: Id, enter: bool, bh: f32) -> bool {
        use crate::widgets::{checkbox, field, outline_button};
        let t = lk.t.clone();
        let s = lk.size;
        let title = if f.id.is_some() { "Cambiar el evento" } else { "Evento nuevo" };
        let rect = crate::dialogs::dialog_frame(ui, full, egui::vec2(520.0, 360.0), lk, id, title);
        let fh = (s * 2.5).round();
        let x0 = rect.left() + 26.0;
        let xl = x0 + 110.0;
        let mut y = rect.top() + 64.0;
        let label = |ui: &Ui, y: f32, text: &str| {
            ui.painter().text(pos2(x0, y + fh * 0.5), Align2::LEFT_CENTER, tr(text), ui_font(s), t.fg);
        };
        // El título.
        let tid = id.with("ev-title");
        label(ui, y, "Título");
        field(ui, Rect::from_min_size(pos2(xl, y), vec2(rect.right() - 26.0 - xl, fh)), tid, &mut f.title, "Dentista, reunión, viaje…", lk, false);
        if f.first {
            f.first = false;
            ui.memory_mut(|m| m.request_focus(tid));
        }
        y += fh + 14.0;
        checkbox(ui, pos2(xl, y), fh, id.with("ev-allday"), "Todo el día", &mut f.all_day, lk);
        y += fh + 12.0;
        // Empieza y termina: fecha y, si no es todo el día, hora.
        let dw = 150.0;
        let tw = 90.0;
        for (k, (name, date, time)) in [("Empieza", &mut f.from, &mut f.from_time), ("Termina", &mut f.to, &mut f.to_time)].into_iter().enumerate() {
            label(ui, y, name);
            field(ui, Rect::from_min_size(pos2(xl, y), vec2(dw, fh)), id.with(("ev-date", k)), date, "8/12/2026", lk, false);
            if !f.all_day {
                field(ui, Rect::from_min_size(pos2(xl + dw + 10.0, y), vec2(tw, fh)), id.with(("ev-time", k)), time, "10:30", lk, false);
            }
            y += fh + 10.0;
        }
        // Una ayuda, o lo que está mal.
        let (msg, color) = if f.error.is_empty() {
            (tr("Para varios días, pon otra fecha en «Termina».").into_owned(), t.muted)
        } else {
            (f.error.clone(), t.red)
        };
        ui.painter().text(pos2(xl, y + 8.0), Align2::LEFT_CENTER, msg, ui_font(s * 0.9), color);
        let yb = rect.bottom() - 24.0 - bh;
        let ok = Rect::from_min_size(pos2(rect.right() - 26.0 - 110.0, yb), vec2(110.0, bh));
        let cancel = Rect::from_min_size(pos2(ok.left() - 120.0, yb), vec2(110.0, bh));
        if outline_button(ui, cancel, id.with("ev-cancel"), "Cancelar", lk, false).clicked() {
            return true;
        }
        if outline_button(ui, ok, id.with("ev-ok"), "Guardar", lk, true).clicked() || enter {
            match f.to_event() {
                Ok(ev) => {
                    self.save_event(ev);
                    return true;
                }
                Err(e) => f.error = e,
            }
        }
        false
    }

    pub fn toggle_event(&mut self, id: u64) {
        self.agenda.load();
        if let Some(e) = self.agenda.events.iter_mut().find(|e| e.id == id) {
            e.done = !e.done;
        }
        self.agenda.save();
    }

    pub fn delete_event(&mut self, id: u64) {
        self.agenda.load();
        self.agenda.events.retain(|e| e.id != id);
        self.agenda.save();
    }

    /// La nota de un evento (la crea si no la tiene), en la carpeta «Agenda».
    pub fn event_note(&mut self, id: u64) {
        use crate::rich::model::{Block, Kind, Page, Para, Style};
        self.agenda.load();
        let Some(e) = self.agenda.events.iter().find(|e| e.id == id).cloned() else { return };
        let root = crate::notes::dir();
        let name = if e.note.is_empty() { format!("{}/evento-{}-{}.html", tr("Agenda"), e.date, e.id % 100000) } else { e.note.clone() };
        let p = root.join(&name);
        if !p.exists() {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let when = if e.multi_day() || e.time.is_empty() { format!("{} ({})", date_human(&e.date), e.when()) } else { format!("{} {}", date_human(&e.date), e.when()) };
            let mut page = Page::new(&e.title, &crate::rich::view::stamp_human());
            page.blocks.insert(1, Block::Text(Para::with_text(Kind::P, &format!("{} {when}", tr("Agenda:")), Style { i: true, ..Default::default() })));
            page.fix();
            let _ = std::fs::write(&p, crate::rich::html::page_html(&page));
        }
        if e.note != name {
            if let Some(x) = self.agenda.events.iter_mut().find(|x| x.id == id) {
                x.note = name;
            }
            self.agenda.save();
        }
        self.open_note(p);
    }

    /// La nota de diario de un día, con sus eventos como tareas.
    pub fn day_note(&mut self, date: String) {
        use crate::rich::model::{Block, Kind, Page, Para, Style};
        let root = crate::notes::dir();
        let p = root.join(tr("Agenda").as_ref()).join(format!("diario-{date}.html"));
        if !p.exists() {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let (y, m, d) = ymd(&date).unwrap_or((1970, 1, 1));
            let title = format!("{} {} {} {}", tr(WEEKDAYS[weekday(y, m, d) as usize]), d, tr("de"), tr(MONTHS[(m - 1).clamp(0, 11) as usize]).to_lowercase());
            let mut page = Page::new(&title, &crate::rich::view::stamp_human());
            page.blocks.truncate(1);
            for e in self.agenda.events.iter().filter(|e| e.covers(&date)) {
                let when = if e.time.is_empty() { String::new() } else { format!("{} ", e.time) };
                page.blocks.push(Block::Text(Para::with_text(Kind::Todo(false), &format!("{when}{}", e.title), Style::default())));
            }
            page.fix();
            let _ = std::fs::write(&p, crate::rich::html::page_html(&page));
        }
        self.open_note(p);
    }

    /// Las notas que cambiaron de nombre o de sitio (de Markdown a página, o movidas).
    pub fn agenda_renamed(&mut self, renamed: &[(String, String)]) {
        self.agenda.load();
        let mut changed = false;
        for e in &mut self.agenda.events {
            if let Some((_, b)) = renamed.iter().find(|(a, _)| *a == e.note) {
                e.note = b.clone();
                changed = true;
            }
        }
        if changed {
            self.agenda.save();
        }
    }

    /// La vista de la agenda, en el panel de las notas.
    pub fn agenda_ui(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        self.agenda.load();
        let (today, _) = self.agenda.now();
        self.agenda.scan_tasks(ymd(&today).map(|d| d.0).unwrap_or(2026));
        let (ty, tm, _) = ymd(&today).unwrap_or((1970, 1, 1));
        let (y, m) = *self.agenda.month.get_or_insert((ty, tm));
        let day = self.agenda.day.clone().unwrap_or_else(|| today.clone());
        let p = ui.painter_at(rect);
        // La cabecera del mes: ‹ Diciembre 2026 ›.
        let head = Rect::from_min_size(rect.min + vec2(8.0, 0.0), vec2(rect.width() - 16.0, (s * 2.2).round()));
        let b = head.height();
        let prev = Rect::from_min_size(head.min, vec2(b, b));
        let next = Rect::from_min_size(pos2(head.right() - b, head.top()), vec2(b, b));
        for (r, left) in [(prev, true), (next, false)] {
            let resp = ui.interact(r, Id::unique(("cal-move", left)), Sense::CLICK);
            if resp.hovered() {
                p.rect_filled(r.shrink(2.0), 5.0, t.raised);
            }
            if resp.clicked() {
                self.agenda.month = Some(match (left, m) {
                    (true, 1) => (y - 1, 12),
                    (true, _) => (y, m - 1),
                    (false, 12) => (y + 1, 1),
                    (false, _) => (y, m + 1),
                });
            }
            let c = r.center();
            let h = 4.0;
            let pts = if left { vec![c + vec2(h * 0.5, -h), c + vec2(-h * 0.5, 0.0), c + vec2(h * 0.5, h)] } else { vec![c + vec2(-h * 0.5, -h), c + vec2(h * 0.5, 0.0), c + vec2(-h * 0.5, h)] };
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.6, t.muted)));
        }
        let title = format!("{} {y}", tr(MONTHS[(m - 1).clamp(0, 11) as usize]));
        let tr_ = Rect::from_center_size(head.center(), vec2(head.width() - b * 2.0 - 8.0, b));
        let tresp = ui.interact(tr_, Id::unique("cal-today"), Sense::CLICK);
        p.text(head.center(), Align2::CENTER_CENTER, &title, ui_bold(s), if tresp.hovered() { t.accent } else { t.fg });
        if tresp.clicked() {
            self.agenda.month = Some((ty, tm));
            self.agenda.day = Some(today.clone());
        }
        tresp.on_hover_text(tr("Ir a hoy"));
        // La rejilla.
        let gx = rect.left() + 8.0;
        let cw = ((rect.width() - 16.0) / 7.0).floor();
        let ch = (s * 2.0).round();
        let mut yy = head.bottom() + 4.0;
        for (i, d) in DAYS.iter().enumerate() {
            p.text(pos2(gx + cw * (i as f32 + 0.5), yy + ch * 0.4), Align2::CENTER_CENTER, tr(d), ui_font(s * 0.8), if i >= 5 { t.red } else { t.muted });
        }
        yy += ch * 0.8;
        let first = weekday(y, m, 1);
        let n = days_in_month(y, m);
        let mut pick = None;
        let mut add = None;
        for k in 0..42 {
            let dnum = k - first + 1;
            if dnum < 1 || dnum > n {
                continue;
            }
            let row = k / 7;
            let col = k % 7;
            let r = Rect::from_min_size(pos2(gx + col as f32 * cw, yy + row as f32 * ch), vec2(cw, ch)).shrink(1.5);
            let ds = date_str(y, m, dnum);
            let resp = ui.interact(r, Id::unique(("cal", ds.as_str())), Sense::CLICK);
            let is_today = ds == today;
            let on = ds == day;
            if on {
                p.rect_filled(r, 5.0, t.accent);
            } else if resp.hovered() {
                p.rect_filled(r, 5.0, t.raised);
            }
            if is_today && !on {
                p.rect_stroke(r, 5.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
            }
            let color = if on { t.on_accent } else if col >= 5 { crate::theme::mix(t.fg, t.red, 0.45) } else { t.fg };
            p.text(r.center() - vec2(0.0, 2.0), Align2::CENTER_CENTER, dnum.to_string(), if is_today { ui_bold(s * 0.9) } else { ui_font(s * 0.9) }, color);
            let count = (self.agenda.events.iter().filter(|e| e.covers(&ds)).count() + self.agenda.note_tasks().filter(|n| n.date == ds && !n.done).count()).min(3);
            for i in 0..count {
                let cx = r.center().x + (i as f32 - (count as f32 - 1.0) * 0.5) * 5.0;
                p.circle_filled(pos2(cx, r.bottom() - 4.0), 1.8, if on { t.on_accent } else { t.accent });
            }
            if resp.clicked() {
                pick = Some(ds.clone());
            }
            if resp.double_clicked() {
                add = Some(ds.clone());
            }
            if resp.secondary_clicked() {
                let at = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
                self.menu = Some(crate::dialogs::Menu::new(
                    at,
                    vec![
                        crate::dialogs::MenuItem::new("Añadir un evento…", "", Action::AskEvent(ds.clone())),
                        crate::dialogs::MenuItem::new("Nota del día", "", Action::DayNote(ds.clone())),
                    ],
                ));
            }
        }
        if let Some(d) = pick {
            self.agenda.day = Some(d);
        }
        if let Some(d) = add {
            self.actions.push(Action::AskEvent(d));
        }
        yy += 6.0 * ch + 8.0;
        // El día elegido: sus eventos y botones.
        let (dy, dm, dd) = ymd(&day).unwrap_or((ty, tm, 1));
        let dtitle = format!("{} {dd} {} {}", tr(WEEKDAYS[weekday(dy, dm, dd) as usize]), tr("de"), tr(MONTHS[(dm - 1).clamp(0, 11) as usize]).to_lowercase());
        p.hline(rect.left() + 8.0..=rect.right() - 8.0, yy, egui::Stroke::new(1.0, t.border));
        yy += 8.0;
        let dh = (s * 2.0).round();
        p.text(pos2(rect.left() + 12.0, yy + dh * 0.5), Align2::LEFT_CENTER, &dtitle, ui_bold(s * 0.95), t.fg);
        let addr = Rect::from_min_size(pos2(rect.right() - 8.0 - dh, yy), vec2(dh, dh));
        let ar = icon_button(ui, addr, Id::unique("ev-add"), Icon::Plus, lk, false, true);
        if ar.clicked() {
            self.actions.push(Action::AskEvent(day.clone()));
        }
        ar.on_hover_text(tr("Añadir un evento (o doble clic en el día)"));
        let nr_ = Rect::from_min_size(pos2(addr.left() - dh - 4.0, yy), vec2(dh, dh));
        let nr = icon_button(ui, nr_, Id::unique("ev-daynote"), Icon::Note, lk, false, true);
        if nr.clicked() {
            self.actions.push(Action::DayNote(day.clone()));
        }
        nr.on_hover_text(tr("Nota del día"));
        yy += dh + 4.0;
        let row_h = (s * 2.3).round();
        let todays: Vec<Event> = self.agenda.events.iter().filter(|e| e.covers(&day)).cloned().collect();
        let mut day_tasks: Vec<NoteTask> = self.agenda.note_tasks().filter(|n| n.date == day).cloned().collect();
        day_tasks.sort_by(|a, b| (a.done, &a.note, a.b).cmp(&(b.done, &b.note, b.b)));
        if todays.is_empty() && day_tasks.is_empty() {
            p.text(pos2(rect.left() + 12.0, yy + row_h * 0.5), Align2::LEFT_CENTER, tr("Nada este día"), ui_font(s * 0.9), t.muted);
            yy += row_h;
        }
        let mut list: Vec<(Event, bool)> = todays.into_iter().map(|e| (e, false)).collect();
        // Y luego los próximos (14 días desde hoy).
        let t0 = ymd(&today).map(|(a, b, c)| days_from_civil(a, b, c)).unwrap_or(0);
        let upcoming: Vec<Event> = self
            .agenda
            .events
            .iter()
            .filter(|e| !e.covers(&day) && ymd(&e.date).map(|(a, b, c)| days_from_civil(a, b, c) - t0).is_some_and(|k| (0..=14).contains(&k)))
            .cloned()
            .collect();
        let up_start = list.len();
        list.extend(upcoming.into_iter().map(|e| (e, true)));
        // Las tareas de las notas: las del día, tras sus eventos; las próximas sin hacer, al final.
        let mut up_tasks: Vec<NoteTask> = self
            .agenda
            .note_tasks()
            .filter(|n| !n.done && n.date != day && ymd(&n.date).map(|(a, b, c)| days_from_civil(a, b, c) - t0).is_some_and(|k| (0..=14).contains(&k)))
            .cloned()
            .collect();
        up_tasks.sort_by(|a, b| a.date.cmp(&b.date));
        let task_row = |this: &mut App, ui: &mut Ui, yy: &mut f32, n: &NoteTask, other_day: bool| -> bool {
            let r = Rect::from_min_size(pos2(rect.left() + 8.0, *yy), vec2(rect.width() - 16.0, row_h));
            if r.bottom() > rect.bottom() {
                return false;
            }
            let resp = ui.interact(r, Id::unique(("ntask", n.path.as_path(), n.b)), Sense::CLICK);
            if resp.hovered() {
                p.rect_filled(r, 5.0, t.raised);
            }
            let cb = Rect::from_center_size(pos2(r.left() + 11.0, r.center().y), vec2(s * 0.95, s * 0.95));
            let cresp = ui.interact(cb.expand(3.0), Id::unique(("ntask-done", n.path.as_path(), n.b)), Sense::CLICK);
            let cstroke = if n.done { t.accent } else if cresp.hovered() { t.fg } else { t.muted };
            p.rect_stroke(cb, 3.0, egui::Stroke::new(1.4, cstroke), egui::StrokeKind::Inside);
            if n.done {
                p.rect_filled(cb.shrink(1.0), 3.0, t.accent);
                p.line(vec![cb.left_center() + vec2(2.5, 0.0), cb.center_bottom() + vec2(-1.0, -3.0), cb.right_top() + vec2(-2.5, 3.0)], egui::Stroke::new(1.7, t.on_accent));
            }
            if cresp.clicked() {
                this.actions.push(Action::ToggleNoteTask(n.path.clone(), n.b));
            }
            let when = if other_day {
                let (a, b, c) = ymd(&n.date).unwrap_or((1970, 1, 1));
                let k = days_from_civil(a, b, c) - t0;
                if k == 0 { tr("hoy").into_owned() } else if k == 1 { tr("mañana").into_owned() } else { format!("{} {c}", tr(DAYS[weekday(a, b, c) as usize])) }
            } else {
                tr("nota").into_owned()
            };
            let ww = crate::widgets::text_w(&p, &when, ui_font(s * 0.85)).max(40.0);
            let x0 = r.left() + 11.0 + s * 0.95;
            p.text(pos2(x0, r.center().y), Align2::LEFT_CENTER, &when, ui_font(s * 0.85), t.accent);
            let title = elide(&p, &n.text, ui_font(s * 0.92), r.width() - ww - 40.0 - s);
            let tr_ = p.text(pos2(x0 + 8.0 + ww, r.center().y), Align2::LEFT_CENTER, title, ui_font(s * 0.92), if n.done { t.muted } else { t.fg });
            if n.done {
                p.hline(tr_.x_range(), tr_.center().y, egui::Stroke::new(1.0, t.muted));
            }
            crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(s * 0.8, s * 0.8)), Icon::Note, t.muted, t.muted);
            if resp.clicked() {
                this.actions.push(Action::OpenPath(n.path.clone()));
            }
            resp.on_hover_text(format!("{} «{}»", tr("Tarea de la nota"), n.note));
            *yy += row_h + 2.0;
            true
        };
        let mut tasks_done = false;
        for (i, (e, other_day)) in list.iter().enumerate() {
            if i == up_start && !tasks_done {
                tasks_done = true;
                for n in &day_tasks {
                    if !task_row(self, ui, &mut yy, n, false) {
                        return;
                    }
                }
            }
            if i == up_start && *other_day {
                yy += 6.0;
                p.text(pos2(rect.left() + 12.0, yy + row_h * 0.45), Align2::LEFT_CENTER, tr("Próximos"), ui_bold(s * 0.85), t.muted);
                yy += row_h * 0.9;
            }
            let r = Rect::from_min_size(pos2(rect.left() + 8.0, yy), vec2(rect.width() - 16.0, row_h));
            if r.bottom() > rect.bottom() {
                break;
            }
            let resp = ui.interact(r, Id::unique(("ev", e.id)), Sense::CLICK);
            if resp.hovered() {
                p.rect_filled(r, 5.0, t.raised);
            }
            // La casilla de hecho, a la izquierda.
            let cb = Rect::from_center_size(pos2(r.left() + 11.0, r.center().y), vec2(s * 0.95, s * 0.95));
            let cresp = ui.interact(cb.expand(3.0), Id::unique(("ev-done", e.id)), Sense::CLICK);
            let cstroke = if e.done { t.accent } else if cresp.hovered() { t.fg } else { t.muted };
            p.rect_stroke(cb, 3.0, egui::Stroke::new(1.4, cstroke), egui::StrokeKind::Inside);
            if e.done {
                p.rect_filled(cb.shrink(1.0), 3.0, t.accent);
                p.line(vec![cb.left_center() + vec2(2.5, 0.0), cb.center_bottom() + vec2(-1.0, -3.0), cb.right_top() + vec2(-2.5, 3.0)], egui::Stroke::new(1.7, t.on_accent));
            }
            if cresp.clicked() {
                self.actions.push(Action::ToggleEvent(e.id));
            }
            cresp.on_hover_text(tr(if e.done { "Marcar como pendiente" } else { "Marcar como hecho" }));
            let when = if *other_day && !e.multi_day() {
                let (a, b, c) = ymd(&e.date).unwrap_or((1970, 1, 1));
                let k = days_from_civil(a, b, c) - t0;
                let d = if k == 0 { tr("hoy").into_owned() } else if k == 1 { tr("mañana").into_owned() } else { format!("{} {c}", tr(DAYS[weekday(a, b, c) as usize])) };
                format!("{d} {}", e.time)
            } else {
                e.when()
            };
            let ww = crate::widgets::text_w(&p, &when, ui_font(s * 0.85)).max(40.0);
            let x0 = r.left() + 11.0 + s * 0.95;
            p.text(pos2(x0, r.center().y), Align2::LEFT_CENTER, &when, ui_font(s * 0.85), t.muted);
            let title = elide(&p, &e.title, ui_font(s * 0.92), r.width() - ww - 40.0 - s);
            let tr_ = p.text(pos2(x0 + 8.0 + ww, r.center().y), Align2::LEFT_CENTER, title, ui_font(s * 0.92), if e.done { t.muted } else { t.fg });
            if e.done {
                p.hline(tr_.x_range(), tr_.center().y, egui::Stroke::new(1.0, t.muted));
            }
            if !e.note.is_empty() {
                crate::widgets::draw_icon(&p, Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(s * 0.8, s * 0.8)), Icon::Note, t.muted, t.muted);
            }
            if resp.clicked() {
                self.actions.push(Action::EventNote(e.id));
            }
            if resp.secondary_clicked() {
                let at = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
                self.menu = Some(crate::dialogs::Menu::new(
                    at,
                    vec![
                        crate::dialogs::MenuItem::new(if e.note.is_empty() { "Crear su nota" } else { "Abrir su nota" }, "", Action::EventNote(e.id)),
                        crate::dialogs::MenuItem::new("Cambiar…", "", Action::EditEvent(e.id)),
                        crate::dialogs::MenuItem::new(if e.done { "Marcar como pendiente" } else { "Marcar como hecho" }, "", Action::ToggleEvent(e.id)),
                        crate::dialogs::MenuItem::new("Borrar el evento", "", Action::DeleteEvent(e.id)).sep(),
                    ],
                ));
            }
            resp.on_hover_text(tr("Clic: su nota · clic derecho: más"));
            yy += row_h + 2.0;
        }
        if !tasks_done {
            for n in &day_tasks {
                if !task_row(self, ui, &mut yy, n, false) {
                    return;
                }
            }
        }
        if !up_tasks.is_empty() {
            if list.len() == up_start {
                yy += 6.0;
                p.text(pos2(rect.left() + 12.0, yy + row_h * 0.45), Align2::LEFT_CENTER, tr("Próximos"), ui_bold(s * 0.85), t.muted);
                yy += row_h * 0.9;
            }
            for n in &up_tasks {
                if !task_row(self, ui, &mut yy, n, true) {
                    return;
                }
            }
        }
    }

    /// Marca o desmarca una tarea de una nota (en la nota abierta, si lo está).
    pub fn toggle_note_task(&mut self, path: PathBuf, b: usize) {
        use crate::rich::model::{Block, Kind};
        let flip = |blocks: &mut Vec<Block>| {
            if let Some(Block::Text(p)) = blocks.get_mut(b) {
                if let Kind::Todo(d) = p.kind {
                    p.kind = Kind::Todo(!d);
                    return true;
                }
            }
            false
        };
        let real = path.canonicalize().unwrap_or(path.clone());
        if let Some(nv) = self.docs.iter_mut().filter_map(|d| d.note.as_mut()).find(|n| n.path == path || n.path == real) {
            if flip(&mut nv.page.blocks) {
                nv.touch();
                let _ = nv.save();
            }
        } else if let Ok(html) = std::fs::read_to_string(&path) {
            let mut page = crate::rich::html::page_from_html(&html);
            if flip(&mut page.blocks) {
                let tmp = path.with_extension("html.tmp");
                if std::fs::write(&tmp, crate::rich::html::page_html(&page)).and_then(|_| std::fs::rename(&tmp, &path)).is_err() {
                    self.say(tr("No se pudo cambiar la nota").into_owned(), true);
                }
            }
        }
        self.agenda.tasks_dirty();
    }

    /// Ver un día en la agenda (desde una fecha de una nota).
    pub fn agenda_day(&mut self, date: String) {
        if let Some((y, m, _)) = ymd(&date) {
            self.agenda.month = Some((y, m));
        }
        self.agenda.day = Some(date);
        self.agenda.show = true;
        self.settings.sidebar = true;
        self.side = crate::app::SideTab::Notes;
        self.settings_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_notes() {
        let d = find_dates("Preparar el recuento (11 de diciembre) y el 3/1/2027, no el 2026-13-40", 2026);
        assert_eq!(d.iter().map(|x| x.2.as_str()).collect::<Vec<_>>(), vec!["2026-12-11", "2027-01-03"]);
        assert_eq!(&"Preparar el recuento (11 de diciembre)".chars().skip(d[0].0).take(d[0].1 - d[0].0).collect::<String>(), "11 de diciembre");
        let html = "<h1 class=\"title\">Plan</h1><p data-todo=\"0\">Llamar el 12/12</p><p data-todo=\"1\">Hecho 2026-12-01</p><p data-todo=\"0\">Sin fecha</p><p>No es tarea 13/12</p>";
        let t = note_tasks_of(std::path::Path::new("/n/plan.html"), html, 2026);
        assert_eq!(t.iter().map(|n| (n.date.as_str(), n.done, n.note.as_str())).collect::<Vec<_>>(), vec![("2026-12-12", false, "Plan"), ("2026-12-01", true, "Plan")]);
    }

    #[test]
    fn iso_dates_are_checked() {
        assert_eq!(parse_date("2026-12-08", 2026), Some("2026-12-08".into()));
        assert_eq!(parse_date("2026-13-01", 2026), None);
        assert_eq!(parse_date("2026-00-10", 2026), None);
        assert_eq!(parse_date("2026-02-30", 2026), None);
        assert_eq!(parse_date("2028-02-29", 2026), Some("2028-02-29".into()));
    }

    #[test]
    fn dates_and_events() {
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 8)), (2026, 12, 8));
        assert_eq!(weekday(2026, 12, 8), 1); // martes
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(parse_event("10:30 Dentista"), ("10:30".into(), String::new(), "Dentista".into()));
        assert_eq!(parse_event("9-11 Reunión de equipo"), ("09:00".into(), "11:00".into(), "Reunión de equipo".into()));
        assert_eq!(parse_event("Cumpleaños de Ana"), (String::new(), String::new(), "Cumpleaños de Ana".into()));
        // El formulario: varios días, todo el día y lo rápido en el título.
        let f = EventForm { title: "Viaje".into(), all_day: true, from: "8/12/2026".into(), to: "10/12".into(), ..Default::default() };
        let e = f.to_event().unwrap();
        assert_eq!((e.date.as_str(), e.end_date.as_str(), e.time.as_str()), ("2026-12-08", "2026-12-10", ""));
        assert!(e.covers("2026-12-09") && !e.covers("2026-12-11") && e.multi_day());
        let ics = to_ics(&[e.clone()]);
        assert!(ics.contains("DTSTART;VALUE=DATE:20261208") && ics.contains("DTEND;VALUE=DATE:20261211"));
        let f = EventForm { title: "9-11 Reunión".into(), from: "2026-12-08".into(), from_time: "10:00".into(), ..Default::default() };
        let e = f.to_event().unwrap();
        assert_eq!((e.time.as_str(), e.end.as_str(), e.title.as_str()), ("09:00", "11:00", "Reunión"));
        let f = EventForm { title: "X".into(), from: "8/12/2026".into(), from_time: "12:00".into(), to: "8/12/2026".into(), to_time: "11:00".into(), ..Default::default() };
        assert!(f.to_event().is_err());
        assert_eq!(parse_date("31/2/2026", 2026), None);
        let ics = to_ics(&[Event { id: 1, date: "2026-12-08".into(), title: "A, b".into(), ..Default::default() }]);
        assert!(ics.contains("DTSTART;VALUE=DATE:20261208") && ics.contains("DTEND;VALUE=DATE:20261209") && ics.contains("SUMMARY:A\\, b"));
    }
}
