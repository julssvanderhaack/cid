//! Las pruebas que se repiten solas al guardar: las que el usuario elige en el
//! panel Pruebas (o con el botón derecho en el código). Van a la Salida sin
//! ponerla delante; lo que sale de cada una se ve en su marca.

use crate::app::App;
use crate::i18n::tr;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Lo que se espera tras guardar: «Guardar todo» son varios guardados seguidos.
const REST: Duration = Duration::from_millis(300);

#[derive(Default)]
pub struct Watch {
    /// Las elegidas: (fichero, nombre).
    pub chosen: BTreeSet<(PathBuf, String)>,
    due: Option<Instant>,
    /// Lo que hay en la Salida es de aquí: al volver a guardar, se corta.
    pub mine: bool,
}

/// La orden para esas pruebas de cada fichero, tal como está ahora en el
/// disco, y las que siguen existiendo.
fn command(chosen: &BTreeSet<(PathBuf, String)>, root: &Path) -> Option<(Vec<(PathBuf, String)>, String)> {
    let mut files: BTreeMap<&PathBuf, BTreeSet<&str>> = BTreeMap::new();
    for (p, n) in chosen.iter().filter(|c| c.0.starts_with(root)) {
        files.entry(p).or_default().insert(n);
    }
    let (mut which, mut cmds) = (Vec::new(), Vec::new());
    for (path, names) in files {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let (items, all) = crate::testrun::find(path, &text, root);
        let some: Vec<_> = items.iter().filter(|t| names.contains(t.name.as_str())).collect();
        match all.filter(|_| some.len() == items.len() && !some.is_empty()) {
            Some(all) => cmds.push(all),
            None => cmds.extend(some.iter().map(|t| t.cmd.clone())),
        }
        which.extend(some.iter().map(|t| (path.clone(), t.name.clone())));
    }
    (!cmds.is_empty()).then(|| (which, crate::testrun::chain(&cmds)))
}

impl App {
    /// Elige o deja una prueba (o, sin nombre, todas las de un fichero).
    pub fn retest_toggle(&mut self, path: PathBuf, name: Option<String>) {
        let names: Vec<String> = match name {
            Some(n) => vec![n],
            None => self.tests.project.iter().filter(|f| f.path == path).flat_map(|f| f.items.iter().map(|t| t.name.clone())).collect(),
        };
        let keys: Vec<(PathBuf, String)> = names.into_iter().map(|n| (path.clone(), n)).collect();
        let on = !keys.iter().all(|k| self.retest.chosen.contains(k));
        for k in keys {
            if on {
                self.retest.chosen.insert(k);
            } else {
                self.retest.chosen.remove(&k);
            }
        }
        let n = self.retest.chosen.len();
        let msg = if n == 0 { tr("Al guardar no se repite ninguna prueba").into_owned() } else { format!("{} {n}", tr("Pruebas que se repiten al guardar:")) };
        self.say(msg, false);
    }

    /// La prueba en la que está el cursor.
    pub fn retest_here(&mut self) -> Option<(PathBuf, String)> {
        let list = self.doc_tests();
        let d = self.doc()?;
        let line = d.buf.line_of(d.caret);
        let t = list.iter().rev().find(|t| t.line <= line)?;
        Some((d.path.clone()?, t.name.clone()))
    }

    /// Se ha guardado un fichero: si es del proyecto, a repetirlas.
    pub fn retest_saved(&mut self, path: &Path) {
        let text = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
        if !self.retest.chosen.is_empty() && path.starts_with(&self.root) && !text {
            self.retest.due = Some(Instant::now() + REST);
        }
    }

    pub fn retest_tick(&mut self, ctx: &egui::Context) {
        let Some(due) = self.retest.due else { return };
        let left = due.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        // Lo que haya lanzado el usuario va antes: se espera a que acabe.
        if (self.output.running && !self.retest.mine) || self.pending_run.is_some() {
            return;
        }
        if !self.trusted() {
            // (con la pregunta a la vista, a lo que se conteste)
            if self.dialog.is_none() {
                self.retest.due = None;
            }
            return;
        }
        self.retest.due = None;
        let Some((which, cmd)) = command(&self.retest.chosen, &self.root) else { return };
        if self.output.running {
            self.stop_task();
            self.tests_dropped();
        }
        for k in &which {
            self.tests.results.insert(k.clone(), None);
        }
        let (shown, open, last) = (self.show_output, self.term_open, self.output.last.take());
        let title = format!("{} ({})", tr("Pruebas al guardar"), which.len());
        self.launch_task(title, cmd, ctx);
        // Sin ponerse delante, y «la última tarea» sigue siendo la del usuario.
        (self.show_output, self.term_open) = (shown, open);
        self.output.last = last;
        if self.output.running {
            self.tests.running = Some(which);
            self.retest.mine = true;
        } else {
            self.tests.running = Some(which);
            self.tests_dropped();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repite_las_pruebas_al_guardar() {
        let Some(_) = ["python3", "python"].into_iter().find(|p| crate::lsp::in_path(p)).filter(|_| cfg!(unix)) else { return };
        let dir = std::env::temp_dir().join(format!("cid-retest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (code, tests) = (dir.join("cuenta.py"), dir.join("test_cuenta.py"));
        std::fs::write(&code, "def suma(a, b):\n    return a + b\n").unwrap();
        std::fs::write(
            &tests,
            "import unittest\nfrom cuenta import suma\n\n\nclass Cuenta(unittest.TestCase):\n    def test_uno(self):\n        self.assertEqual(suma(1, 2), 3)\n\n    def test_dos(self):\n        self.assertEqual(suma(2, 2), 4)\n\n    def test_otra(self):\n        self.assertTrue(True)\n",
        )
        .unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, dir.clone(), 1);
        app.settings.ask_trust = false;
        app.settings.format_on_save = false;
        app.open_path(&code);
        let key = |n: &str| (tests.clone(), format!("Cuenta::{n}"));
        let edit = |app: &mut App, text: &str| {
            let d = app.doc_mut().unwrap();
            let end = d.buf.len_chars();
            d.replace_range(0, end, text);
            assert!(app.save_doc_pub(app.active));
        };
        let wait = |app: &mut App| {
            let began = Instant::now();
            while app.retest.due.is_some() || app.output.running {
                app.output_tick();
                app.retest_tick(&ctx);
                assert!(began.elapsed().as_secs() < 60);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // Sin elegir ninguna, guardar no lanza nada.
        edit(&mut app, "def suma(a, b):\n    return b + a\n");
        assert!(app.retest.due.is_none());

        for n in ["test_uno", "test_dos"] {
            app.retest_toggle(tests.clone(), Some(key(n).1));
        }
        edit(&mut app, "def suma(a, b):\n    return a * b\n");
        wait(&mut app);
        let got = |app: &App, n: &str| app.tests.results.get(&key(n)).copied();
        assert_eq!(
            (got(&app, "test_uno"), got(&app, "test_dos"), got(&app, "test_otra")),
            (Some(Some(false)), Some(Some(true)), None),
            "{:?}",
            app.output.lines
        );
        // Sin ponerse delante de lo que hubiera.
        assert!(!app.show_output && !app.term_open && app.output.last.is_none());

        // Si se guarda otra vez con las pruebas en marcha, vale lo último.
        edit(&mut app, "import time\ntime.sleep(30)\n");
        let began = Instant::now();
        while !app.output.running {
            app.retest_tick(&ctx);
        }
        edit(&mut app, "def suma(a, b):\n    return a + b\n");
        wait(&mut app);
        assert!(began.elapsed().as_secs() < 25);
        assert_eq!((got(&app, "test_uno"), got(&app, "test_dos")), (Some(Some(true)), Some(Some(true))));

        // Con otra tarea del usuario, espera; y si él corta las suyas, no fallan.
        app.run_task("lenta".into(), "sleep 1".into(), &ctx);
        edit(&mut app, "def suma(a, b):\n    return a + b + 0\n");
        std::thread::sleep(REST);
        app.retest_tick(&ctx);
        assert_eq!(app.output.title, "lenta");
        wait(&mut app);
        assert_ne!(app.output.title, "lenta");
        edit(&mut app, "import time\ntime.sleep(30)\n");
        while !app.output.running {
            app.retest_tick(&ctx);
        }
        app.run_task("otra".into(), "exit 3".into(), &ctx);
        wait(&mut app);
        assert_eq!(got(&app, "test_uno"), None);

        // Una que ya no existe no se lanza, ni tras guardar un texto.
        assert!(command(&[key("test_borrada")].into(), &dir).is_none());
        app.retest_saved(&dir.join("LEEME.md"));
        assert!(app.retest.due.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
