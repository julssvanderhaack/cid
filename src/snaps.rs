//! Antes y después: cómo se veía el programa antes de lo que ha hecho el
//! agente y cómo se ve ahora, en la tarjeta del turno y en grande.
//!
//! Las capturas salen de donde se ejecute: el agente con `run_app` (y al
//! usarlo), el usuario con «Probarlo» o, en los proyectos en que se pida, Cid
//! al acabar cada turno sin que se vea (`trial.rs`). De un programa sin
//! ventana vale lo que escribe. No salen de la memoria de Cid: a la IA solo le
//! llega la que el usuario señale y le mande.

use crate::app::App;
use crate::i18n::tr;
use crate::job::{self, Job};
use crate::theme::Theme;
use crate::trial::{End, Trial};
use crate::turn::State;
use egui::{pos2, vec2, Color32, ColorImage, FontId, Rect, RichText, TextureHandle, Vec2};
use std::path::PathBuf;
use std::sync::Arc;

/// Las que se guardan de cada vez que se ejecuta.
const MAX: usize = 8;
/// Los trozos distintos que se marcan, como mucho.
const SPOTS: usize = 6;

/// Cómo estaba el programa en un momento.
#[derive(Debug, PartialEq)]
enum Snap {
    /// Su ventana (PNG).
    Window(Vec<u8>),
    /// Lo que había escrito.
    Text(Vec<String>),
}

/// El programa que se ha lanzado, y lo que se espera de él.
struct Live {
    pid: u32,
    /// Si es el de antes de que el agente cambiara nada, cuando se sabe.
    old: Option<bool>,
    /// Cómo estaba el proyecto al empezar el turno y cómo está al lanzarlo.
    start: Option<String>,
    look: Option<Job<Option<String>>>,
    tree: Option<String>,
    /// Que enseñe su ventana.
    watch: Option<Job<Option<Vec<u8>>>>,
    /// Lo que hay, hasta saber si es de antes o de ahora.
    got: Vec<Snap>,
    first: bool,
    window: bool,
    over: bool,
}

/// Lo que ha lanzado Cid sin que se vea.
struct Hidden {
    run: Trial,
    /// Es lo de antes de que el agente cambiara nada.
    old: bool,
    /// Cómo está el proyecto con el programa ya compilado y en marcha.
    look: Option<Job<Option<String>>>,
    tree: Option<Option<String>>,
    end: Option<Result<End, String>>,
}

/// Lo que se enseña. Con las imágenes por subir o ya en la tarjeta gráfica.
enum View<I> {
    Window {
        before: Option<I>,
        after: I,
        /// Los trozos distintos (de 0 a 1); nada si no se pueden comparar o ha
        /// cambiado casi todo.
        spots: Option<Vec<Rect>>,
    },
    /// Las líneas, con `+` las nuevas y `-` las que ya no están.
    Text { lines: Vec<(char, String)>, before: bool },
}

impl<I> View<I> {
    fn same(&self) -> bool {
        match self {
            View::Window { spots, .. } => spots.as_ref().is_some_and(|s| s.is_empty()),
            View::Text { lines, before } => *before && lines.iter().all(|l| l.0 == ' '),
        }
    }
}

#[derive(Default)]
pub struct Snaps {
    root: PathBuf,
    before: Option<Arc<Snap>>,
    /// Cómo estaba el proyecto en esa (su árbol de git).
    from: Option<String>,
    /// Los turnos con cambios que han pasado desde esa.
    age: usize,
    /// Las de ahora, de la última vez que se ha ejecutado: la primera, recién
    /// arrancado.
    after: Vec<Arc<Snap>>,
    seen: Option<String>,
    live: Option<Live>,
    trial: Option<Hidden>,
    tried: String,
    /// El turno que se está viendo ha cambiado algo.
    changed: bool,
    /// La que se ha elegido de las de ahora (si no, la que más dice).
    at: Option<usize>,
    dirty: bool,
    work: Option<Job<(usize, View<ColorImage>)>>,
    shown: Option<(usize, View<TextureHandle>)>,
    /// En grande, y si aquí se puede ejecutar algo sin que se vea.
    big: Option<bool>,
}

impl Snaps {
    /// Una nueva, hecha con el proyecto como está en `tree`.
    fn put(&mut self, s: Snap, old: bool, first: bool, tree: &Option<String>) {
        if old {
            if first {
                (self.before, self.from, self.age, self.dirty) = (Some(Arc::new(s)), tree.clone(), 0, true);
            }
            return;
        }
        if first {
            self.after.clear();
            (self.at, self.seen) = (None, tree.clone());
        }
        if self.after.last().is_some_and(|l| **l == s) {
            return;
        }
        if self.after.len() == MAX {
            self.after.remove(1);
            self.at = None;
        }
        self.after.push(Arc::new(s));
        self.dirty = true;
    }

    /// Empieza otro turno: lo de ahora pasa a ser lo de antes.
    pub fn roll(&mut self) {
        if !self.after.is_empty() {
            (self.before, self.from, self.age) = (Some(self.after.swap_remove(0)), self.seen.take(), 0);
        } else if self.changed {
            self.age += 1;
        }
        // Lo que esté en marcha también es de antes.
        if let Some(l) = &mut self.live {
            l.old = Some(true);
        }
        if let Some(t) = &mut self.trial {
            t.old = true;
        }
        self.forget();
    }

    /// Ya hay algo con que comparar.
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.before.is_some()
    }

    /// Lo que se tiene por lo de antes, si es texto.
    #[cfg(test)]
    pub fn was(&self) -> String {
        match self.before.as_deref() {
            Some(Snap::Text(t)) => t.join(" "),
            _ => String::new(),
        }
    }

    /// Lo que se enseña, para las pruebas: «2 de 3 · -a +b», «1 de 1 · ventana, 2 trozos».
    #[cfg(test)]
    pub fn said(&self) -> String {
        let Some((i, v)) = &self.shown else { return String::new() };
        let what = match v {
            View::Text { lines, before } => {
                format!("{}{}", if *before { "" } else { "sin antes: " }, lines.iter().map(|l| format!("{}{}", l.0, l.1)).collect::<Vec<_>>().join(" ").trim())
            }
            View::Window { before, spots, .. } => format!(
                "ventana{}, {}",
                if before.is_some() { "" } else { " sola" },
                spots.as_ref().map_or("otra cosa".into(), |s| format!("{} trozos", s.len()))
            ),
        };
        format!("{} de {} · {what}", i + 1, self.after.len())
    }

    /// Lo de ahora ya no vale: se ha vuelto atrás.
    pub fn forget(&mut self) {
        self.after.clear();
        (self.at, self.dirty, self.work, self.shown, self.big, self.changed) = (None, false, None, None, None, false);
    }
}

// ---- compararlas ----

/// Lo que ha escrito el programa, sin lo que ha salido al compilarlo.
fn own(lines: &[String]) -> Vec<String> {
    let last = |f: &dyn Fn(&str) -> bool| lines.iter().rposition(|l| f(l.trim_start())).map(|i| i + 1);
    let cargo = lines.iter().position(|l| l.trim_start().starts_with("Running `")).map(|i| i + 1);
    let built = |l: &str| {
        l.starts_with("[100%] Built target ")
            || l.starts_with("[link] ")
            || (l.starts_with("gprbuild: \"") && l.ends_with("up to date"))
            || l.contains("Build finished successfully in ")
            || (l.starts_with("make") && (l.contains("Nothing to be done for") || l.ends_with("is up to date.")))
    };
    let rest = &lines[cargo.or_else(|| last(&built)).unwrap_or(0)..];
    let full = |l: &String| !l.trim().is_empty();
    let Some(a) = rest.iter().position(full) else { return vec![] };
    rest[a..=rest.iter().rposition(full).unwrap_or(a)].to_vec()
}

/// No ha llegado a compilarse: lo que ha salido no es del programa.
fn unbuilt(code: i32, lines: &[String]) -> bool {
    let bad = |l: &String| {
        l.contains(": error:")
            || l.contains(": fatal error:")
            || l.starts_with("error: could not compile")
            || l.starts_with("error[E")
            || l.starts_with("make: *** ")
            || l.contains("gprbuild: *** ")
            || l.starts_with("CMake Error")
    };
    code == 126 || code == 127 || (code != 0 && lines.iter().any(bad))
}

/// Dónde cambia, juntando lo que está cerca. Vacío si son iguales; `None` si no
/// se pueden comparar o cambia casi todo.
fn spots(a: &ColorImage, b: &ColorImage) -> Option<Vec<Rect>> {
    let [w, h] = b.resolution();
    if a.resolution() != b.resolution() || w * h == 0 {
        return None;
    }
    let cell = (w.max(h) / 100).max(6);
    let (cols, rows) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut grid = vec![false; cols * rows];
    for (i, (p, q)) in a.pixels().iter().zip(b.pixels()).enumerate() {
        if p != q && (0..3).map(|k| p[k].abs_diff(q[k]) as u32).sum::<u32>() > 40 {
            grid[i / w / cell * cols + i % w / cell] = true;
        }
    }
    let n = grid.iter().filter(|c| **c).count();
    if n * 5 > grid.len() * 3 {
        return None;
    }
    // Los que se tocan, o casi, son el mismo trozo: (izquierda, arriba, derecha, abajo).
    let mut list: Vec<[usize; 4]> = vec![];
    for i in 0..grid.len() {
        if !std::mem::take(&mut grid[i]) {
            continue;
        }
        let (mut todo, mut r) = (vec![i], [cols, rows, 0, 0]);
        while let Some(k) = todo.pop() {
            let (x, y) = (k % cols, k / cols);
            r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
            for y in y.saturating_sub(2)..=(y + 2).min(rows - 1) {
                for x in x.saturating_sub(2)..=(x + 2).min(cols - 1) {
                    if std::mem::take(&mut grid[y * cols + x]) {
                        todo.push(y * cols + x);
                    }
                }
            }
        }
        list.push(r);
    }
    let join = |a: [usize; 4], b: [usize; 4]| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
    let area = |r: [usize; 4]| (r[2] + 1 - r[0]) * (r[3] + 1 - r[1]);
    // Los que se pisan, juntos; y si son muchos, los que menos sobra al juntarlos.
    loop {
        let pairs = (0..list.len()).flat_map(|i| (i + 1..list.len()).map(move |j| (i, j)));
        let extra = |(i, j): (usize, usize)| area(join(list[i], list[j])) as i64 - area(list[i]) as i64 - area(list[j]) as i64;
        let Some((cost, (i, j))) = pairs.map(|p| (extra(p), p)).min() else { break };
        if cost > 0 && list.len() <= SPOTS {
            break;
        }
        let b = list.swap_remove(j);
        list[i] = join(list[i], b);
    }
    let at = |x: usize, y: usize| pos2(((x * cell) as f32 / w as f32).min(1.0), ((y * cell) as f32 / h as f32).min(1.0));
    Some(list.into_iter().map(|r| Rect::from_min_max(at(r[0], r[1]), at(r[2] + 1, r[3] + 1))).collect())
}

fn picture(png: &[u8]) -> ColorImage {
    let img = crate::shot::open(png).unwrap_or_default();
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

/// La pantalla aparte se captura entera, y lo que rodea a las ventanas es
/// negro: el trozo que no lo es en alguna, con un borde. (izquierda, arriba,
/// ancho, alto)
fn inside(pics: &[&ColorImage]) -> Option<[usize; 4]> {
    const EDGE: usize = 12;
    let (w, h) = (crate::screen::SIZE.0 as usize, crate::screen::SIZE.1 as usize);
    let mut r = [w, h, 0, 0];
    for p in pics {
        let px = p.pixels();
        if p.resolution() != [w, h] || [0, w - 1, w * (h - 1), w * h - 1].iter().any(|i| px[*i] != Color32::BLACK) {
            return None;
        }
        let shown = |c: &Color32| *c != Color32::BLACK;
        for (y, row) in px.chunks_exact(w).enumerate() {
            if let Some((a, b)) = row.iter().position(shown).zip(row.iter().rposition(shown)) {
                r = [r[0].min(a), r[1].min(y), r[2].max(b + 1), r[3].max(y + 1)];
            }
        }
    }
    let (x, y) = (r[0].saturating_sub(EDGE), r[1].saturating_sub(EDGE));
    (r[0] < r[2]).then(|| [x, y, (r[2] + EDGE).min(w) - x, (r[3] + EDGE).min(h) - y])
}

/// Las dos, sin lo negro de alrededor: el mismo trozo, para que cada cosa siga
/// en su sitio.
fn window(before: Option<ColorImage>, after: ColorImage) -> View<ColorImage> {
    let spots = before.as_ref().and_then(|b| spots(b, &after));
    let cut = |i: ColorImage, r: Option<[usize; 4]>| match r {
        Some([x, y, w, h]) => i.region_by_pixels([x, y], [w, h]),
        None => i,
    };
    let Some(b) = before else {
        let r = inside(&[&after]);
        return View::Window { before: None, after: cut(after, r), spots };
    };
    if b.resolution() != after.resolution() {
        let (r, q) = (inside(&[&b]), inside(&[&after]));
        return View::Window { before: Some(cut(b, r)), after: cut(after, q), spots };
    }
    let r = inside(&[&b, &after]);
    let spots = match r {
        Some([x, y, w, h]) => {
            let size2 = |[w, h]: [usize; 2]| vec2(w as f32, h as f32);
            let (full, from, size) = (size2(b.resolution()), size2([x, y]), size2([w, h]));
            let to = |p: egui::Pos2| ((p.to_vec2() * full - from) / size).clamp(Vec2::ZERO, Vec2::splat(1.0)).to_pos2();
            spots.map(|v| v.into_iter().map(|s| Rect::from_min_max(to(s.min), to(s.max))).collect())
        }
        None => spots,
    };
    View::Window { before: Some(cut(b, r)), after: cut(after, r), spots }
}

fn compare(before: Option<&Snap>, after: &Snap) -> View<ColorImage> {
    match after {
        Snap::Window(png) => window(before.and_then(|b| if let Snap::Window(p) = b { Some(picture(p)) } else { None }), picture(png)),
        Snap::Text(new) => {
            let old = before.and_then(|b| if let Snap::Text(t) = b { Some(t) } else { None });
            let from: Vec<&str> = old.unwrap_or(new).iter().map(String::as_str).collect();
            let to: Vec<&str> = new.iter().map(String::as_str).collect();
            let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(300)).diff_slices(&from, &to);
            let sign = |t| match t {
                similar::ChangeTag::Equal => ' ',
                similar::ChangeTag::Insert => '+',
                similar::ChangeTag::Delete => '-',
            };
            View::Text { lines: diff.iter_all_changes().map(|c| (sign(c.tag()), c.value().to_string())).collect(), before: old.is_some() }
        }
    }
}

/// Lo que se enseña: la de recién arrancado o, si se ve como antes, la última
/// (el cambio puede estar en un sitio al que hay que llegar).
fn choose(before: Option<&Snap>, after: &[Arc<Snap>], at: Option<usize>) -> (usize, View<ColorImage>) {
    let i = at.unwrap_or(0).min(after.len() - 1);
    let v = compare(before, &after[i]);
    if at.is_none() && after.len() > 1 && v.same() {
        let last = compare(before, &after[after.len() - 1]);
        if !last.same() {
            return (after.len() - 1, last);
        }
    }
    (i, v)
}

/// De un texto largo, las líneas de alrededor del primer cambio; si no hay con
/// qué comparar, las últimas, como en la terminal.
fn glimpse(lines: &[(char, String)], max: usize) -> std::ops::Range<usize> {
    let last = lines.len().saturating_sub(max);
    let from = lines.iter().position(|l| l.0 != ' ').map_or(last, |i| i.saturating_sub(2).min(last));
    from..(from + max).min(lines.len())
}

impl App {
    /// Si el agente aún no ha cambiado nada en este turno, que se sepa (lo que
    /// cambian las órdenes que lanza solo se ve en el árbol de git).
    fn snaps_untouched(&self) -> bool {
        let Some(t) = &self.turn else { return true };
        t.state == State::Working && t.tries == 0 && !self.agent.changes.iter().any(|c| c.turn >= t.start)
    }

    /// Cómo estaba el proyecto al empezar el turno, si se sabe.
    fn snaps_start(&self) -> Option<String> {
        self.points.tree(self.turn.as_ref()?.start).map(str::to_string)
    }

    /// Mira cómo está ahora; nada, donde no hay puntos de control.
    fn snaps_look(&self, ctx: &egui::Context) -> Option<Job<Option<String>>> {
        let dir = self.root.clone();
        self.checkpoint_on().then(|| Job::start("cómo está el proyecto", ctx, move |_| crate::checkpoint::take(&dir).ok().map(|p| p.tree)))
    }

    /// Las de otra carpeta no valen.
    fn snaps_here(&mut self) {
        if self.snaps.root != self.root {
            self.snaps = Snaps { root: self.root.clone(), ..Default::default() };
        }
    }

    /// Se acaba de lanzar el programa (el agente o el usuario).
    pub fn snaps_launched(&mut self, ctx: &egui::Context) {
        self.snaps_here();
        let Some(pid) = self.runner.pid else { return };
        let (stage, root) = (self.runner.stage.clone(), self.root.clone());
        let (start, look) = (self.snaps_start(), self.snaps_look(ctx));
        // (sabiendo cómo estaba, se compara)
        let old = if !self.snaps_untouched() { Some(false) } else { start.is_none().then_some(true) };
        let watch = Some(Job::start("captura", ctx, move |stop| crate::trial::watch(&stage, pid, &root, stop)));
        self.snaps.trial = None;
        self.snaps.live = Some(Live { pid, old, start, look, tree: None, watch, got: vec![], first: true, window: false, over: false });
    }

    /// Una captura del programa en marcha hecha para otra cosa: la que ve el
    /// agente o la que hace el usuario para señalar algo.
    pub fn snaps_add(&mut self, png: Vec<u8>) {
        if let Some(l) = self.snaps.live.as_mut().filter(|l| Some(l.pid) == self.runner.pid) {
            l.window = true;
            l.got.push(Snap::Window(png));
        }
    }

    pub fn snaps_tick(&mut self, ctx: &egui::Context) {
        self.snaps_here();
        self.snaps_live();
        self.snaps_trial(ctx);
        let sn = &mut self.snaps;
        if let Some((_, r)) = job::take(&mut sn.work) {
            let up =
                |img: ColorImage| ctx.load_texture("antes y después", img, egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)));
            sn.shown = r.ok().map(|(i, v)| {
                (
                    i,
                    match v {
                        View::Window { before, after, spots } => View::Window { before: before.map(up), after: up(after), spots },
                        View::Text { lines, before } => View::Text { lines, before },
                    },
                )
            });
        }
        if sn.dirty && sn.work.is_none() {
            sn.dirty = false;
            if !sn.after.is_empty() {
                let (before, after, at) = (sn.before.clone(), sn.after.clone(), sn.at);
                sn.work = Some(Job::start("antes y después", ctx, move |_| choose(before.as_deref(), &after, at)));
            }
        }
    }

    /// Lo que va dando el programa lanzado.
    fn snaps_live(&mut self) {
        // (si es otro, o lo han cerrado, se deja de esperar)
        let Some(mut l) = self.snaps.live.take().filter(|l| Some(l.pid) == self.runner.pid) else { return };
        if let Some((_, r)) = job::take(&mut l.look) {
            l.tree = r.ok().flatten();
        }
        if l.look.is_none() {
            l.old.get_or_insert(l.tree.is_some() && l.tree == l.start);
        }
        if let Some((_, r)) = job::take(&mut l.watch) {
            match r.ok().flatten() {
                Some(png) => {
                    l.window = true;
                    l.got.insert(0, Snap::Window(png));
                }
                // No tiene ventana: lo que lleva escrito.
                None if !l.window && self.runner.code.is_none() => l.got.push(Snap::Text(own(&self.runner.out))),
                None => {}
            }
        }
        if let Some(code) = self.runner.code.filter(|_| !std::mem::replace(&mut l.over, true)) {
            l.watch = None;
            if !l.window && !unbuilt(code, &self.runner.out) {
                l.got.push(Snap::Text(own(&self.runner.out)));
            }
        } else if self.runner.code.is_none() {
            l.over = false;
        }
        if let Some(old) = l.old.filter(|_| l.look.is_none()) {
            for s in std::mem::take(&mut l.got) {
                if s != Snap::Text(vec![]) {
                    self.snaps.put(s, old, std::mem::take(&mut l.first), &l.tree);
                }
            }
        }
        self.snaps.live = Some(l);
    }

    /// Lo que lanza Cid sin que se vea, donde se ha pedido.
    fn snaps_trial(&mut self, ctx: &egui::Context) {
        self.snaps.changed |= self.turn.as_ref().is_some_and(|t| matches!(t.state, State::Passed | State::Unchecked | State::Failed) && !t.files.is_empty());
        if let Some(mut h) = self.snaps.trial.take() {
            if h.end.is_none() {
                h.end = h.run.poll(ctx);
            }
            if h.tree.is_none() && h.look.is_none() && (h.end.is_some() || h.run.started()) {
                h.look = self.snaps_look(ctx);
                h.tree = h.look.is_none().then_some(None);
            }
            if let Some((_, r)) = job::take(&mut h.look) {
                h.tree = Some(r.ok().flatten());
            }
            let (Some(_), Some(tree)) = (&h.end, h.tree.clone()) else {
                self.snaps.trial = Some(h);
                return;
            };
            let (Some(end), old) = (h.end, h.old) else { return };
            // Mientras se compilaba, el agente puede haber empezado a cambiarlo.
            let still = || self.snaps_start().map_or_else(|| self.snaps_untouched(), |s| tree.as_ref() == Some(&s));
            if old && !still() {
                return;
            }
            let snap = match end {
                Ok(End::Up(Some(png), _)) if !png.is_empty() => Snap::Window(png),
                Ok(End::Over(code, out)) => {
                    if !old && crate::check::crashed(code, &out) {
                        self.runner.since = Some(std::time::Instant::now());
                        self.runner_over(code, out.clone(), ctx);
                    }
                    Snap::Text(if unbuilt(code, &out) { vec![] } else { own(&out) })
                }
                Ok(End::Up(_, out)) => Snap::Text(own(&out)),
                _ => return,
            };
            if snap != Snap::Text(vec![]) {
                self.snaps.put(snap, old, true, &tree);
            }
            return;
        }
        let Some(old) = self.snaps_due() else { return };
        // (la del proyecto: no la del fichero que esté abierto)
        let own = self.project().run_cmd;
        let cmd = if own.trim().is_empty() { crate::check::run_command(&self.root) } else { Some(own.trim().to_string()) };
        self.snaps.trial = cmd.map(|c| Hidden { run: Trial::start(c, self.root.clone(), &self.root, ctx), old, look: None, tree: None, end: None });
    }

    /// Si toca ahora, y si lo que saldría es lo de antes: al acabar un turno que
    /// ha cambiado algo o, si no hay con qué comparar, al empezarlo.
    fn snaps_due(&mut self) -> Option<bool> {
        let t = self.turn.as_ref()?;
        let (key, old) = match t.state {
            State::Passed | State::Unchecked if !t.files.is_empty() && !self.agent.running => (format!("{} {}", t.start, t.mark), false),
            // (cuando ya se sabe cómo estaba el proyecto)
            State::Working if t.tries == 0 && !self.points.taking(t.start) => (format!("antes {}", t.start), true),
            _ => return None,
        };
        let p = self.settings.projects.get(self.root.to_string_lossy().as_ref())?;
        if !p.shots || key == self.snaps.tried {
            return None;
        }
        if old {
            // Solo en el primer momento: luego puede haber cambiado algo.
            self.snaps.tried = key.clone();
            // Lo último que se vio vale, si desde entonces nadie ha tocado nada.
            let start = self.snaps_start();
            if start.is_some() && start != self.snaps.from {
                self.snaps.before = None;
            }
            if self.snaps.before.is_some() || !self.snaps_untouched() || (start.is_none() && self.checkpoint_on()) {
                return None;
            }
        }
        let trusted = self.turn_trust();
        let free = !self.runner_live() && self.ready.as_ref().is_none_or(|r| r.done());
        if !trusted || !free || !crate::screen::can_hide() {
            return None;
        }
        self.snaps.tried = key;
        Some(old)
    }

    /// En grande.
    pub fn snaps_open(&mut self) {
        self.snaps.big = Some(crate::screen::can_hide());
    }

    pub fn snaps_ui(&mut self, ctx: &egui::Context) {
        let Some(can) = self.snaps.big else { return };
        let (Some((at, view)), n) = (&self.snaps.shown, self.snaps.after.len()) else { return };
        let (mut at, lk) = (*at, self.look());
        let (t, s) = (lk.t.clone(), lk.size);
        let full = ctx.content_rect();
        let (mut close, mut mark, mut shots) = (false, false, self.project().shots);
        let had = shots;
        let frame = egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(10.0).inner_margin(14.0);
        let modal = egui::Modal::new(egui::Id::unique("snaps")).frame(frame).show(ctx, |ui| {
            let small = |text: String, c: Color32| egui::Label::new(RichText::new(text).font(crate::widgets::ui_font(s * 0.92)).color(c)).wrap();
            let (w, h) = (full.width() * 0.9, full.height() * 0.7);
            match view {
                View::Window { before, after, spots } => {
                    let gap = 14.0;
                    let sides = [
                        before.as_ref().map(|b| (b, before_name(self.snaps.age), &[][..])),
                        Some((after, if before.is_some() { tr("Después") } else { tr("Así se ve ahora") }.into_owned(), spots.as_deref().unwrap_or_default())),
                    ];
                    let count = sides.iter().flatten().count() as f32;
                    ui.set_width(w.min(sides.iter().flatten().map(|x| x.0.resolution_vec2().x).sum::<f32>().max(s * 38.0) + gap));
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let col = (ui.available_width() - gap * (count - 1.0)) / count;
                        for (tex, name, spots) in sides.into_iter().flatten() {
                            ui.vertical(|ui| {
                                ui.set_width(col);
                                ui.label(RichText::new(name).font(crate::widgets::ui_bold(s)).color(t.fg));
                                let r = thumb(ui, tex, vec2(col, h), spots, &t);
                                // Pulsada, la de antes en su sitio: salta a la vista lo que cambia.
                                if let Some(b) = before.as_ref().filter(|b| r.is_pointer_button_down_on() && b.id() != tex.id()) {
                                    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                                    ui.painter().image(b.id(), r.rect, whole, Color32::WHITE);
                                }
                            });
                        }
                    });
                    ui.add_space(6.0);
                    if view.same() {
                        ui.add(small(tr("Se ve igual que antes").into_owned(), t.muted));
                    } else if before.is_some() {
                        ui.add(small(tr("Mantén pulsada la de después para ver en su sitio la de antes").into_owned(), t.muted));
                    }
                }
                View::Text { lines, before } => {
                    ui.set_width(w.min(s * 60.0));
                    let name = if *before { tr("Lo que escribe: antes (−) y después (+)") } else { tr("Lo que escribe ahora") };
                    ui.label(RichText::new(name).font(crate::widgets::ui_bold(s)).color(t.fg));
                    ui.add_space(4.0);
                    egui::ScrollArea::both().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                        for l in lines {
                            line(ui, l, &t, s * 0.92, false);
                        }
                    });
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                use crate::aiedit::cbtn;
                if n > 1 {
                    let step = |ui: &egui::Ui, k: egui::Key| ui.input(|i| i.key_pressed(k));
                    if cbtn(ui, "Anterior", &t, s, false, at > 0) || (at > 0 && step(ui, egui::Key::ArrowLeft)) {
                        at -= 1;
                    }
                    ui.label(RichText::new(format!("{} / {n}", at + 1)).font(crate::widgets::ui_font(s)).color(t.muted));
                    if cbtn(ui, "Siguiente", &t, s, false, at + 1 < n) || (at + 1 < n && step(ui, egui::Key::ArrowRight)) {
                        at += 1;
                    }
                }
                if matches!(view, View::Window { .. }) && self.agent.is_cli() {
                    mark = cbtn(ui, "Señalar algo y pedir un cambio", &t, s, false, true);
                }
                close = cbtn(ui, "Cerrar", &t, s, true, true);
            });
            if can {
                ui.add_space(4.0);
                ui.checkbox(
                    &mut shots,
                    RichText::new(tr("En este proyecto, hacerlo solo al acabar cada turno (ejecuta el programa sin que se vea)"))
                        .font(crate::widgets::ui_font(s * 0.95))
                        .color(t.fg),
                );
            }
        });
        close |= modal.should_close();
        if at != self.snaps.shown.as_ref().map_or(0, |x| x.0) {
            (self.snaps.at, self.snaps.dirty) = (Some(at), true);
        }
        if shots != had {
            self.set_project(|p| p.shots = shots);
        }
        if mark {
            if let Some(Snap::Window(png)) = self.snaps.after.get(at).map(|a| &**a) {
                let cut = inside(&[&picture(png)]).and_then(|r| crate::shot::crop(png, r).ok());
                if let Err(e) = self.shot_open(cut.unwrap_or_else(|| png.clone()), ctx) {
                    self.say(e, true);
                }
            }
        }
        if close || mark {
            self.snaps.big = None;
        }
    }
}

fn before_name(age: usize) -> String {
    match age {
        // («Antes», en la lista de conversaciones, es «Earlier».)
        0 if crate::i18n::english() => "Before".into(),
        0 => "Antes".into(),
        1 => tr("Antes (de hace dos turnos)").into_owned(),
        n => tr(&format!("Antes (de hace {} turnos)", n + 1)).into_owned(),
    }
}

/// Una captura encogida a lo que quepa, con lo que ha cambiado señalado.
fn thumb(ui: &mut egui::Ui, tex: &TextureHandle, max: Vec2, spots: &[Rect], t: &Theme) -> egui::Response {
    let full = tex.resolution_vec2().max(Vec2::splat(1.0));
    let (r, resp) = ui.allocate_exact_size(full * (max.x / full.x).min(max.y / full.y).min(1.0), egui::Sense::click_and_drag());
    let p = ui.painter();
    p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Outside);
    for b in spots {
        let b = Rect::from_min_max(r.min + b.min.to_vec2() * r.size(), r.min + b.max.to_vec2() * r.size()).expand(2.0).intersect(r);
        p.rect_stroke(b, 3.0, egui::Stroke::new(1.5, t.warn), egui::StrokeKind::Inside);
    }
    resp
}

/// Una línea de lo que escribe.
fn line(ui: &mut egui::Ui, (sign, text): &(char, String), t: &Theme, s: f32, cut: bool) {
    let (mark, col) = match sign {
        '+' => ("+ ", t.green),
        '-' => ("− ", t.red),
        _ => ("  ", t.fg),
    };
    let l = egui::Label::new(RichText::new(format!("{mark}{text}")).font(FontId::monospace(s)).color(col));
    ui.add(if cut { l.truncate() } else { l.extend() });
}

/// Lo de la tarjeta del turno. Devuelve si se quiere ver en grande.
pub fn turn_part(sn: &Snaps, ui: &mut egui::Ui, t: &Theme, s: f32) -> bool {
    let note = |ui: &mut egui::Ui, text: &str| drop(ui.label(RichText::new(tr(text)).font(FontId::proportional(s * 0.9)).color(t.muted)));
    let Some((_, view)) = &sn.shown else {
        if sn.trial.is_some() {
            note(ui, "Ejecutándolo sin que se vea, para enseñarte cómo queda…");
        }
        return false;
    };
    let mut open = false;
    let hint = |r: egui::Response| r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Verlo en grande")).clicked();
    match view {
        View::Window { before, after, spots } => {
            let gap = 8.0;
            let count = if before.is_some() { 2.0 } else { 1.0 };
            let col = (ui.available_width() - gap * (count - 1.0)) / count;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let mut side = |tex: &TextureHandle, name: &str, spots: &[Rect]| {
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(RichText::new(name).font(FontId::proportional(s * 0.9)).color(t.muted));
                        open |= hint(thumb(ui, tex, vec2(col, s * 14.0), spots, t));
                    });
                };
                if let Some(b) = before {
                    side(b, &before_name(sn.age), &[]);
                }
                side(after, &if before.is_some() { tr("Después") } else { tr("Así se ve ahora") }, spots.as_deref().unwrap_or_default());
            });
        }
        View::Text { lines, before } => {
            note(ui, if *before { "Lo que escribe: antes (−) y después (+)" } else { "Lo que escribe ahora" });
            let r = egui::Frame::new().fill(t.bg).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.0;
                for l in &lines[glimpse(lines, 9)] {
                    line(ui, l, t, s * 0.8, true);
                }
            });
            open |= hint(ui.interact(r.response.rect, ui.scope_id().with("snaps-text"), egui::Sense::click()));
        }
    }
    if view.same() {
        note(ui, "Se ve igual que antes");
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(t: &str) -> Vec<String> {
        t.lines().map(str::to_string).collect()
    }

    #[test]
    fn solo_lo_del_programa() {
        assert_eq!(
            own(&l("   Compiling suma v0.1.0\n    Finished `dev` profile in 0.42s\n     Running `target/debug/suma`\nHola\n\nRunning `x`\n\n")),
            l("Hola\n\nRunning `x`")
        );
        assert_eq!(own(&l("-- Configuring done\n[ 50%] Building C object\n[100%] Built target suma\n10\n20")), l("10\n20"));
        assert_eq!(own(&l("Compile\n   [Ada]          main.adb\nLink\n   [link]         main.adb\n\nHola")), l("Hola"));
        assert_eq!(own(&l("gprbuild: \"main\" up to date\nHola")), l("Hola"));
        assert_eq!(own(&l("Hola")), l("Hola"));
        assert!(own(&l("\n \n")).is_empty());
        assert!(
            unbuilt(2, &l("a.c:3:1: error: falta algo\nmake: *** [a.o] Error 1"))
                && !unbuilt(1, &l("no existe el fichero"))
                && !unbuilt(0, &l("aviso: error: no"))
        );
    }

    #[test]
    fn dónde_cambia() {
        let img = |spots: &[(usize, usize, usize, usize)]| {
            let mut i = vec![Color32::BLACK; 600 * 400];
            for (x, y, w, h) in spots {
                for y in *y..y + h {
                    for x in *x..x + w {
                        i[y * 600 + x] = Color32::WHITE;
                    }
                }
            }
            ColorImage::new([600, 400], i)
        };
        let none = img(&[]);
        assert_eq!(spots(&none, &img(&[])), Some(vec![]));
        // Dos cosas juntas y otra lejos: dos trozos, que las cogen enteras.
        let v = spots(&none, &img(&[(60, 60, 20, 10), (84, 62, 20, 10), (400, 300, 50, 50)])).unwrap();
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v.iter().any(|r| r.contains(pos2(61.0 / 600.0, 61.0 / 400.0)) && r.contains(pos2(103.0 / 600.0, 71.0 / 400.0)) && r.width() < 0.2));
        assert!(v.iter().any(|r| r.contains(pos2(0.7, 0.8)) && r.width() < 0.15));
        // Muchas: no más de las que se pueden mirar.
        let many: Vec<_> = (0..8).flat_map(|i| (0..5).map(move |j| (i * 70 + 10, j * 75 + 10, 8, 8))).collect();
        assert!((1..=SPOTS).contains(&spots(&none, &img(&many)).unwrap().len()));
        // Todo, o de otro tamaño: no se señala nada.
        assert_eq!(spots(&none, &img(&[(0, 0, 600, 390)])), None);
        assert_eq!(spots(&none, &ColorImage::filled([600, 401], Color32::BLACK)), None);
    }

    /// De la pantalla aparte se quita lo negro, igual en las dos.
    #[test]
    fn sin_lo_que_sobra() {
        let (w, h) = (crate::screen::SIZE.0 as usize, crate::screen::SIZE.1 as usize);
        let img = |win: [usize; 4], dot: usize| {
            let mut i = ColorImage::filled([w, h], Color32::BLACK);
            for y in win[1]..win[1] + win[3] {
                for x in win[0]..win[0] + win[2] {
                    let on = x >= win[0] + dot && x < win[0] + dot + 30 && y >= win[1] + 50 && y < win[1] + 80;
                    i[(x, y)] = if on { Color32::WHITE } else { Color32::from_rgb(30, 36, 48) };
                }
            }
            i
        };
        let win = [430, 270, 420, 260];
        let View::Window { before, after, spots } = window(Some(img(win, 100)), img(win, 300)) else { panic!() };
        assert_eq!((before.unwrap().resolution(), after.resolution()), ([444, 284], [444, 284]));
        // Los trozos, en su sitio dentro de lo que queda.
        let spots = spots.unwrap();
        assert!(
            spots.len() == 2
                && spots.iter().any(|r| r.contains(pos2((12.0 + 115.0) / 444.0, (12.0 + 65.0) / 284.0)))
                && spots.iter().any(|r| r.contains(pos2((12.0 + 315.0) / 444.0, (12.0 + 65.0) / 284.0))),
            "{spots:?}"
        );
        // Una más grande que la otra: lo que cogen las dos.
        let View::Window { before, after, .. } = window(Some(img(win, 100)), img([400, 200, 500, 400], 100)) else { panic!() };
        assert_eq!((before.unwrap().resolution(), after.resolution()), ([524, 424], [524, 424]));
        // La ventana suelta (la del escritorio del usuario) se deja como está.
        let own = ColorImage::filled([600, 400], Color32::BLACK);
        let View::Window { before, after, spots } = window(Some(own.clone()), img(win, 100)) else { panic!() };
        assert_eq!((before.unwrap().resolution(), after.resolution(), spots), ([600, 400], [444, 284], None));
        assert_eq!((inside(&[&own]), inside(&[&img([0, 0, w, h], 9)]), inside(&[&img([5, 5, 0, 0], 9)])), (None, None, None));
    }

    #[test]
    fn cuál_se_compara() {
        let t = |x: &str| Snap::Text(l(x));
        let mut s = Snaps::default();
        // Lo de antes, solo la primera de cada vez.
        let tree = |x: &str| Some(x.to_string());
        s.put(t("a"), true, true, &tree("1"));
        s.put(t("a b"), true, false, &tree("1"));
        assert_eq!((s.before.as_deref(), s.from.as_deref()), (Some(&t("a")), Some("1")));
        s.put(t("viejo"), false, true, &None);
        s.put(t("b"), false, true, &tree("2"));
        s.put(t("b"), false, false, &tree("2"));
        s.put(t("c"), false, false, &tree("2"));
        assert_eq!(s.after.iter().map(|x| &**x).collect::<Vec<_>>(), [&t("b"), &t("c")]);
        let signs = |v: &View<ColorImage>| {
            if let View::Text { lines, .. } = v {
                lines.iter().map(|l| format!("{}{}", l.0, l.1)).collect::<Vec<_>>().join(" ")
            } else {
                String::new()
            }
        };
        let (i, v) = choose(s.before.as_deref(), &s.after, None);
        assert_eq!((i, signs(&v).as_str()), (0, "-a +b"));
        // Al arrancar está igual: la última.
        assert_eq!(choose(Some(&t("b")), &s.after, None).0, 1);
        assert_eq!(choose(Some(&t("b")), &s.after, Some(0)).0, 0);
        assert!(!choose(None, &s.after, None).1.same());
        // Otro turno: con lo de ahora recién arrancado.
        s.changed = true;
        s.roll();
        assert!(s.before.as_deref() == Some(&t("b")) && s.from.as_deref() == Some("2") && s.after.is_empty() && s.age == 0);
        s.changed = true;
        s.roll();
        assert_eq!((s.age, before_name(s.age).as_str()), (1, "Antes (de hace dos turnos)"));
        for i in 0..20 {
            s.put(t(&i.to_string()), false, i == 0, &None);
        }
        assert!(s.after.len() == MAX && *s.after[0] == t("0") && *s.after[MAX - 1] == t("19"));
    }

    #[test]
    fn lo_que_cabe_en_la_tarjeta() {
        let v: Vec<(char, String)> = (0..40).map(|i| (if i == 30 { '+' } else { ' ' }, i.to_string())).collect();
        assert_eq!((glimpse(&v, 9), glimpse(&v[..5], 9), glimpse(&[], 9)), (28..37, 0..5, 0..0));
        assert_eq!((glimpse(&v[..32], 9), glimpse(&v[..30], 9)), (23..32, 21..30));
    }
}
