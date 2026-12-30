//! Lo que cambia en el disco sin pasar por el editor (el agente, un
//! `git checkout`, un script), para contárselo a los servidores de lenguaje.
//! Se mira cada poco en otro hilo y solo si hay alguno en marcha.

use crate::app::App;
use crate::job::{self, Job};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Qué le ha pasado a un fichero, con el número que le da LSP.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Created = 1,
    Changed = 2,
    Deleted = 3,
}

type Seen = HashMap<PathBuf, (Option<SystemTime>, u64)>;

const EVERY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Disk {
    /// Cómo estaba cada fichero la última vez (None: aún no se ha mirado).
    known: Option<Seen>,
    scan: Option<Job<(Seen, Duration)>>,
    next: Option<Instant>,
}

fn stamp(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok(), m.len()))
}

fn look(root: &Path) -> Seen {
    crate::index::project_files(root).into_iter().filter_map(|p| stamp(&p).map(|s| (p, s))).collect()
}

fn compare(old: &Seen, new: &Seen) -> Vec<(PathBuf, Change)> {
    let mut out: Vec<(PathBuf, Change)> = new
        .iter()
        .filter_map(|(p, s)| match old.get(p) {
            None => Some((p.clone(), Change::Created)),
            Some(o) if o != s => Some((p.clone(), Change::Changed)),
            _ => None,
        })
        .collect();
    out.extend(old.keys().filter(|p| !new.contains_key(*p)).map(|p| (p.clone(), Change::Deleted)));
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

impl Disk {
    /// Esto lo ha guardado Cid, y ya se ha contado: no es un cambio de fuera.
    pub fn ours(&mut self, path: &Path) {
        // Lo que se estuviera mirando puede ser de antes de guardar.
        self.scan = None;
        if let (Some(known), Some(s)) = (self.known.as_mut(), stamp(path)) {
            known.insert(path.to_path_buf(), s);
        }
    }
}

impl App {
    pub fn disk_tick(&mut self, ctx: &egui::Context) {
        if self.lsps.is_empty() {
            self.disk = Disk::default();
            return;
        }
        if let Some((_, r)) = job::take(&mut self.disk.scan) {
            let Ok((now, took)) = r else {
                self.disk.next = Some(Instant::now() + EVERY * 15);
                return;
            };
            // En un proyecto enorme se mira menos a menudo.
            self.disk.next = Some(Instant::now() + EVERY.max(took * 30));
            // Con el tope de ficheros, los que entran pueden no ser los mismos.
            let whole = now.len() < crate::index::MAX_FILES;
            let changes = self.disk.known.as_ref().filter(|_| whole).map(|old| compare(old, &now)).unwrap_or_default();
            self.disk.known = Some(now);
            if !changes.is_empty() {
                self.lsp_disk_changed(&changes);
            }
        }
        if self.disk.scan.is_none() && self.disk.next.is_none_or(|t| Instant::now() >= t) {
            let root = self.root.clone();
            self.disk.scan = Some(Job::start("cambios en el disco", ctx, move |_| {
                let began = Instant::now();
                (look(&root), began.elapsed())
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Doc;

    #[test]
    fn que_ha_cambiado_en_el_disco() {
        let s = |n| (None, n);
        let old: Seen = [("a".into(), s(1)), ("b".into(), s(1)), ("c".into(), s(1))].into();
        let new: Seen = [("a".into(), s(1)), ("b".into(), s(2)), ("d".into(), s(1))].into();
        assert_eq!(compare(&old, &new), vec![("b".into(), Change::Changed), ("c".into(), Change::Deleted), ("d".into(), Change::Created)]);
        assert!(compare(&new, &new).is_empty());
    }

    fn wait(app: &mut App, ctx: &egui::Context, what: &str, ok: impl Fn(&App) -> bool) {
        let began = Instant::now();
        while !ok(app) {
            assert!(began.elapsed() < Duration::from_secs(30), "no llega: {what}");
            app.poll_lsp();
            app.files_tick(ctx);
            app.disk_tick(ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Con clangd de verdad: main.c no se toca, pero su cabecera cambia; al
    /// guardarla en Cid, y al cambiarla otro, los errores se ponen al día.
    #[test]
    fn el_servidor_se_entera_de_lo_guardado_y_de_lo_de_fuera() {
        if !crate::lsp::in_path("clangd") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("cid-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (main, head) = (dir.join("main.c"), dir.join("suma.h"));
        std::fs::write(&head, "int suma(int a);\n").unwrap();
        std::fs::write(&main, "#include \"suma.h\"\nint main(void) { return suma(1); }\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.ask_trust = false;
        app.settings.format_on_save = false;
        app.settings.local_history = false;
        app.docs = vec![Doc::open(1, &main, &app.syn).unwrap(), Doc::open(2, &head, &app.syn).unwrap()];
        app.active = 0;
        wait(&mut app, &ctx, "los primeros avisos", |a| a.code.diag_at.contains_key(&main) && a.disk.known.is_some());
        let bad = |a: &App| a.code.diags.get(&main).is_some_and(|d| d.iter().any(|d| d.severity == 1));
        assert!(!bad(&app));

        // Guardada en Cid.
        app.docs[1].replace_range(0, 16, "int suma(int a, int b);");
        assert!(app.save_doc_pub(1));
        wait(&mut app, &ctx, "el error al guardar", bad);

        // Cambiada por otro, con su pestaña abierta.
        std::fs::write(&head, "int suma(int a); // otra vez\n").unwrap();
        wait(&mut app, &ctx, "que se quite al cambiarla otro", |a| !bad(a));

        // Y sin tenerla abierta.
        app.docs.remove(1);
        for l in app.lsps.values_mut() {
            l.close(&head);
        }
        std::fs::write(&head, "int suma(int a, int b, int c);\n").unwrap();
        wait(&mut app, &ctx, "el error de una cabecera cerrada", bad);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
