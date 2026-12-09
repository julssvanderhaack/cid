//! Cid Text Editor: un editor de código ligero en Rust, con el aspecto de
//! SkyTermX. `cid [carpeta o fichero]` abre esa carpeta como proyecto (o la
//! actual) y, si es un fichero, lo abre. Si ya hay un Cid abierto, lo abre en
//! él, en otra ventana (`cid --new` arranca uno aparte).

// En Windows, sin la ventana de consola detrás (con `cargo run` sí, para ver los avisos).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agenda;
mod agent;
mod app;
mod run;
mod buffer;
mod chrome;
mod cliphist;
mod code;
mod complete;
mod dialogs;
mod debug;
mod decor;
mod crumbs;
mod diff;
mod doc;
mod editor;
mod explorer;
mod emmet;
mod filedialog;
#[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
mod filedrop;
#[cfg(not(all(unix, not(target_os = "macos"), feature = "wayland")))]
#[path = "nowayland.rs"]
mod filedrop;
mod files;
mod fold;
mod fonts;
mod fsutil;
#[cfg(all(unix, not(target_os = "macos"), feature = "wayland"))]
mod gestures;
#[cfg(not(all(unix, not(target_os = "macos"), feature = "wayland")))]
#[path = "nowayland.rs"]
mod gestures;
mod procs;
mod keys;
mod launch;
mod prof;
mod tags;
mod actions;
mod history;
mod winbtn;
mod git;
mod gitline;
mod i18n;
mod icon;
mod instance;
mod index;
mod logo;
mod lsp;
mod notes;
mod media;
mod palette;
mod preview;
mod print;
mod psearch;
mod remote;
mod rich;
mod search;
mod session;
mod settings;
mod snippets;
mod spell;
mod split;
mod syntax;
mod sys;
mod tasks;
mod templates;
mod testrun;
mod testpanel;
mod terminal;
mod theme;
mod tools;
mod viewsel;
mod widgets;


use std::time::{Duration, Instant};

/// Las ventanas de Cid, como las de SkyTermX: todas en el mismo proceso,
/// cada una con sus pestañas, su carpeta, su terminal y su panel de Claude.
/// La primera es la ventana del programa; las demás son ventanas hijas de
/// egui que se dibujan en el mismo fotograma. Las pestañas pasan de una a
/// otra tal como están (con sus cambios sin guardar y su deshacer).
struct Host {
    /// `wins[0]` es la ventana principal: la del sistema que no puede
    /// cerrarse sin acabar el programa, y la que lleva la sesión.
    wins: Vec<app::App>,
    next_win: u64,
    /// Lo que se suelta en Wayland (en X11 lo cuenta la propia ventana).
    drops: Option<std::sync::mpsc::Receiver<filedrop::Dropped>>,
    /// Ficheros soltados que esperan a saberse en qué ventana.
    file_drop: Option<(filedrop::Dropped, Instant)>,
    /// Una pestaña soltada fuera de su ventana: (ventana, fichero, cuándo).
    tab_out: Option<(u64, u64, Instant)>,
    /// Lo que había en las otras ventanas la última vez que se le pasó a la principal.
    guest_key: Vec<(u64, u64, u64, usize)>,
    /// Lo que piden los Cid que se lanzan después (instance.rs).
    inbox: Option<std::sync::mpsc::Receiver<instance::Open>>,
    /// El icono de las ventanas.
    icon: std::sync::Arc<egui::IconData>,
    /// El sitio de la ventana principal, el que hay guardado y cuándo se guardó.
    place: Option<Place>,
    place_saved: Option<Place>,
    place_at: Instant,
}

/// Dónde estaba la ventana principal la última vez: su esquina y su tamaño
/// (x, y, ancho, alto), si estaba maximizada y la escala de la pantalla.
#[derive(Clone, Copy, PartialEq, Default)]
struct Place {
    rect: [f32; 4],
    maximized: bool,
    scale: f32,
}

impl Place {
    fn file() -> Option<std::path::PathBuf> {
        sys::state_base().map(|d| d.join("cid").join("window.json"))
    }

    /// El sitio guardado, si todavía cae en algún monitor.
    fn load() -> Option<Place> {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Self::file()?).ok()?).ok()?;
        let n = |k: &str| v[k].as_f64().map(|x| x as f32);
        let p = Place { rect: [n("x")?, n("y")?, n("w")?, n("h")?], maximized: v["maximized"].as_bool().unwrap_or(false), scale: n("scale").unwrap_or(1.0) };
        // Que se vea, al menos, el centro de su barra de arriba.
        let seen = sys::on_screen((p.rect[0] + p.rect[2] * 0.5) * p.scale, (p.rect[1] + 16.0) * p.scale);
        (p.rect[2] >= 520.0 && p.rect[3] >= 320.0 && seen).then_some(p)
    }

    fn save(&self) {
        let Some(f) = Self::file() else { return };
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let [x, y, w, h] = self.rect;
        let v = serde_json::json!({ "x": x, "y": y, "w": w, "h": h, "maximized": self.maximized, "scale": self.scale });
        let _ = fsutil::write_atomic(&f, v.to_string().as_bytes());
    }
}

/// Cuántas ventanas puede haber a la vez.
const MAX_WINDOWS: usize = 16;

/// Lo que cada ventana hace después de dibujarse.
fn after_frame(app: &mut app::App, ctx: &egui::Context) {
    let _t = prof::t("after_frame");
    app.color_picker_ui(ctx);
    app.hunk_view_ui(ctx);
    app.gitline_tick(ctx);
    app.output_tick();
    app.files_tick(ctx);
    app.agent_tick();
    app.remote_tick();
    app.spell_tick(ctx);
    app.print_tick();
    app.debug_tick();
    app.notes_tick();
    app.agenda_tick();
    app.agent_usage_ui(ctx);
}

impl Host {
    fn index(&self, win: u64) -> Option<usize> {
        self.wins.iter().position(|a| a.win_id == win)
    }

    /// Apunta dónde está la ventana principal, para que la próxima vez nazca ahí.
    fn track_place(&mut self, ctx: &egui::Context) {
        let (outer, inner, max, hidden) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false) || v.fullscreen.unwrap_or(false))
        });
        let (Some(o), Some(i)) = (outer, inner) else { return };
        if hidden {
            return;
        }
        let mut p = match (self.place, max) {
            (Some(p), _) => p,
            (None, false) => Place::default(),
            (None, true) => return, // maximizada desde el principio: no se sabe su sitio
        };
        p.maximized = max;
        p.scale = ctx.pixels_per_point();
        if !max {
            p.rect = [o.left(), o.top(), i.width(), i.height()];
        }
        self.place = Some(p);
        if self.place != self.place_saved {
            if self.place_at.elapsed() > Duration::from_secs(1) {
                p.save();
                self.place_saved = self.place;
                self.place_at = Instant::now();
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// La ventana del sistema de la que ocupa ese sitio de la lista.
    fn viewport(&self, i: usize) -> egui::ViewportId {
        if i == 0 {
            egui::ViewportId::ROOT
        } else {
            egui::ViewportId::from_hash_of(("cid-ventana", self.wins[i].win_id))
        }
    }

    /// Lo que pide un Cid lanzado después (`cid carpeta`, `cid fichero`): un
    /// fichero de una carpeta que ya tiene ventana se abre en ella, en una
    /// pestaña; lo demás, en una ventana nueva sobre su carpeta.
    fn open(&mut self, ctx: &egui::Context, open: instance::Open) {
        let arg = open.arg.map(|p| if p.is_absolute() { p } else { open.cwd.join(p) });
        let root = match &arg {
            Some(p) if p.is_dir() => p.clone(),
            _ => open.cwd.clone(),
        };
        let root = sys::canon(&root);
        let file = arg.filter(|p| !p.is_dir());
        let there = self.wins.iter().position(|a| a.root == root).filter(|_| file.is_some());
        let k = match there {
            Some(k) => k,
            None if self.wins.len() >= MAX_WINDOWS => {
                let k = self.wins.iter().position(|a| a.win_focused).unwrap_or(0);
                self.wins[k].say("No caben más ventanas", true);
                if file.is_none() {
                    return;
                }
                k
            }
            None => self.spawn(ctx, root),
        };
        if let Some(p) = &file {
            self.wins[k].open_arg(p);
        }
        // Delante, aunque estuviera minimizada.
        let vp = self.viewport(k);
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn spawn(&mut self, ctx: &egui::Context, root: std::path::PathBuf) -> usize {
        let id = self.next_win;
        self.next_win += 1;
        self.wins.push(app::App::new_window(ctx, root, id));
        self.wins.len() - 1
    }

    /// Antes de dibujar: quién más hay, el pellizco para la ventana del
    /// ratón y los ficheros soltados.
    fn before(&mut self, ctx: &egui::Context) {
        let labels: Vec<(u64, String)> = self.wins.iter().map(|a| (a.win_id, a.window_label())).collect();
        for a in self.wins.iter_mut() {
            let me = a.win_id;
            a.others = labels.iter().filter(|(id, _)| *id != me).cloned().collect();
        }
        // El pellizco del touchpad es uno para todo el programa: va con el ratón.
        if let Some(to) = self.wins.iter().position(|a| a.pointer_in.is_some()) {
            if self.wins[to].pinch.is_none() {
                if let Some(from) = self.wins.iter().position(|a| a.pinch.is_some()) {
                    let pinch = self.wins[from].pinch.take();
                    self.wins[to].pinch = pinch;
                }
            }
        }
        // La sesión la guarda la principal, con lo de las demás ventanas.
        let key: Vec<(u64, u64, u64, usize)> =
            self.wins.iter().skip(1).flat_map(|a| a.docs.iter().map(move |d| (a.win_id, d.id, d.buf.state(), d.caret))).collect();
        if key != self.guest_key {
            let (first, rest) = self.wins.split_at_mut(1);
            first[0].guests = rest.iter().flat_map(|a| a.docs.iter().filter_map(|d| session::Guest::of(a.win_id, d, &a.syn))).collect();
            self.guest_key = key;
        }
        if let Some(rx) = &self.drops {
            if let Ok(d) = rx.try_recv() {
                self.file_drop = Some((d, Instant::now()));
            }
        }
        let Some((d, at)) = &self.file_drop else { return };
        // Con varias ventanas, es la que recibe el ratón justo donde se soltó;
        // si ninguna lo dice a tiempo, la que tiene el teclado.
        let target = if self.wins.len() == 1 {
            Some(0)
        } else if let Some(k) = self.wins.iter().position(|a| a.pointer_in.is_some_and(|p| p.distance(d.pos) < 48.0)) {
            Some(k)
        } else if at.elapsed() > Duration::from_millis(400) {
            Some(self.wins.iter().position(|a| a.win_focused).unwrap_or(0))
        } else {
            None
        };
        match target {
            Some(k) => {
                if let Some((d, _)) = self.file_drop.take() {
                    self.wins[k].drop_files(d.paths, Some(d.pos));
                }
            }
            None => ctx.request_repaint_after(Duration::from_millis(40)),
        }
    }

    /// Después de dibujar: lo que las ventanas han pedido.
    fn after(&mut self, ctx: &egui::Context) {
        let mut reqs: Vec<(u64, app::HostReq)> = Vec::new();
        for a in self.wins.iter_mut() {
            let me = a.win_id;
            reqs.extend(a.out.drain(..).map(|r| (me, r)));
        }
        for (from, req) in reqs {
            match req {
                app::HostReq::NewWindow => {
                    if let Some(i) = self.index(from) {
                        let root = self.wins[i].root.clone();
                        self.spawn(ctx, root);
                    }
                }
                app::HostReq::MoveTab(doc, to) => self.move_tab(ctx, from, doc, to),
                app::HostReq::TabOut(doc) => self.tab_out = Some((from, doc, Instant::now())),
                app::HostReq::Close => self.close_window(from),
                app::HostReq::QuitAll => self.quit_all(ctx),
            }
            ctx.request_repaint();
        }
        // La pestaña soltada fuera: al soltar, el ratón entra en la ventana que
        // tiene debajo; si es otra de Cid, se va a ella, y si no, a una nueva.
        if let Some((from, doc, at)) = self.tab_out {
            if let Some(to) = self.wins.iter().find(|a| a.win_id != from && a.pointer_in.is_some()).map(|a| a.win_id) {
                self.tab_out = None;
                self.move_tab(ctx, from, doc, Some(to));
            } else if at.elapsed() > Duration::from_millis(350) {
                self.tab_out = None;
                self.move_tab(ctx, from, doc, None);
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
    }

    fn move_tab(&mut self, ctx: &egui::Context, from: u64, doc: u64, to: Option<u64>) {
        let Some(si) = self.index(from) else { return };
        if to == Some(from) {
            return;
        }
        let ti = match to {
            Some(win) => match self.index(win) {
                Some(i) => i,
                None => return,
            },
            None => {
                // A una ventana nueva; con una sola pestaña no hay nada que separar.
                if self.wins[si].docs.len() <= 1 {
                    return;
                }
                let root = self.wins[si].root.clone();
                self.spawn(ctx, root)
            }
        };
        let Some(d) = self.wins[si].take_doc(doc) else { return };
        self.wins[ti].adopt_doc(d);
        // Una ventana secundaria que se queda sin pestañas se cierra.
        if si != 0 && self.wins[si].docs.is_empty() {
            self.wins.remove(si);
        }
        ctx.request_repaint();
    }

    fn close_window(&mut self, win: u64) {
        let Some(i) = self.index(win) else { return };
        if self.wins.len() < 2 {
            return;
        }
        let mut old = self.wins.remove(i);
        if i == 0 {
            // Se cierra la principal: la siguiente ocupa su ventana del sistema
            // (la suya propia desaparece) y pasa a llevar la sesión.
            let next = &mut self.wins[0];
            next.rehome();
            if next.pinch.is_none() {
                next.pinch = old.pinch.take();
            }
        }
    }

    /// Salir: lo de las demás ventanas pasa a la principal, que lo guarda
    /// en la sesión o pregunta por lo que está sin guardar.
    fn quit_all(&mut self, ctx: &egui::Context) {
        while self.wins.len() > 1 {
            let Some(mut w) = self.wins.pop() else { break };
            let ids: Vec<u64> = w.docs.iter().filter(|d| !d.temp && d.diff.is_none()).map(|d| d.id).collect();
            for id in ids {
                if let Some(d) = w.take_doc(id) {
                    if d.path.is_some() || d.buf.dirty() || d.buf.len_chars() > 0 {
                        self.wins[0].adopt_doc(d);
                    }
                }
            }
        }
        self.wins[0].others.clear();
        // Ya están en la principal: no van dos veces.
        self.wins[0].guests.clear();
        self.guest_key.clear();
        self.wins[0].run(app::Action::Quit, ctx);
    }
}

/// Las letras: Ubuntu en la interfaz y JetBrains Mono en el texto, como
/// SkyTermX; detrás, las de egui (símbolos y emojis) y, si está instalada,
/// la JetBrains Mono Nerd Font para los iconos del prompt de la terminal.
impl eframe::App for Host {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut asked = Vec::new();
        if let Some(rx) = &self.inbox {
            while let Ok(open) = rx.try_recv() {
                asked.push(open);
            }
        }
        if asked.is_empty() {
            return;
        }
        for open in asked {
            self.open(ctx, open);
        }
        // Con todo minimizado no se dibuja nada: la ventana nueva no llegaría a nacer.
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let _t = prof::t("FOTOGRAMA");
        self.track_place(&ctx);
        self.before(&ctx);
        self.wins[0].frame(ui);
        after_frame(&mut self.wins[0], &ctx);
        let icon = self.icon.clone();
        for app in self.wins.iter_mut().skip(1) {
            let id = egui::ViewportId::from_hash_of(("cid-ventana", app.win_id));
            let builder = egui::ViewportBuilder::default()
                .with_title(app::APP_NAME)
                .with_app_id("cid")
                .with_icon(icon.clone())
                .with_inner_size([1100.0, 720.0])
                .with_min_inner_size([520.0, 320.0])
                .with_decorations(false);
            ctx.show_viewport_immediate(id, builder, |ui, _class| {
                let ctx = ui.ctx().clone();
                let tab = app.tab_hook(&ctx);
                app.frame(ui);
                after_frame(app, &ctx);
                if tab {
                    app.tab_hook_end(&ctx);
                }
            });
        }
        self.after(&ctx);
    }

    /// Con el teclado en el editor o en la terminal, Tab es suyo: egui no
    /// debe usarlo para pasar el foco a otro control. (Esto es de la primera
    /// ventana; las demás lo hacen con `App::tab_hook`.)
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        let Some(first) = self.wins.first_mut() else { return };
        if !first.own_keys {
            return;
        }
        let tabs = &mut first.tabs;
        raw.events.retain(|ev| match ev {
            egui::Event::Key { key: egui::Key::Tab, pressed, modifiers, .. } => {
                if *pressed {
                    tabs.push(*modifiers);
                }
                false
            }
            _ => true,
        });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.wins[0].theme.bg.to_normalized_gamma_f32()
    }
}

fn main() -> eframe::Result {
    // El primer argumento que no sea «--» (omarchy-launch-editor lanza «cid -- fichero»).
    // Un solo Cid (si se compila con la característica `una-instancia`).
    let mut single = cfg!(feature = "una-instancia") && std::env::var_os("CID_NEW_INSTANCE").is_none();
    let mut arg: Option<std::path::PathBuf> = None;
    for a in std::env::args_os().skip(1) {
        if a == "--" {
            continue;
        }
        if a == "--new" && arg.is_none() {
            single = false;
        } else if arg.is_none() {
            arg = Some(a.into());
        }
    }
    // Si ya hay un Cid abierto, se lo queda él.
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    if single && instance::hand_over(arg.as_deref(), &cwd) {
        return Ok(());
    }
    let icon = std::sync::Arc::new(egui::IconData { rgba: icon::rgba(256), width: 256, height: 256 });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(app::APP_NAME)
        .with_app_id("cid")
        .with_icon(icon.clone())
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([520.0, 320.0])
        .with_decorations(false);
    // Donde estaba la última vez (si ese sitio sigue en la pantalla).
    let place = Place::load();
    if let Some(p) = place {
        viewport = viewport.with_position([p.rect[0], p.rect[1]]).with_inner_size([p.rect[2], p.rect[3]]);
        if p.maximized {
            viewport = viewport.with_maximized(true);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    // El bucle de eventos es nuestro para engancharse a soltar ficheros antes
    // de que egui cree la ventana y su portapapeles (ver filedrop.rs).
    let event_loop = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    let (drops, ctx_slot) = match filedrop::listen(&event_loop) {
        Some((rx, slot)) => (Some(rx), Some(slot)),
        None => (None, None),
    };
    let mut winit_app = eframe::create_native(
        app::APP_NAME,
        options,
        Box::new(move |cc| {
            if let Some(slot) = &ctx_slot {
                let _ = slot.set(cc.egui_ctx.clone());
            }
            let first = app::App::new(cc, arg);
            let inbox = if single { instance::listen(cc.egui_ctx.clone()) } else { None };
            Ok(Box::new(Host { wins: vec![first], next_win: 1, drops, file_drop: None, tab_out: None, guest_key: Vec::new(), inbox, icon, place, place_saved: place, place_at: Instant::now() }))
        }),
        &event_loop,
    );
    let res = event_loop.run_app(&mut winit_app);
    // Primero lo de las ventanas (los LSP y las terminales se cierran al
    // soltarlos), con la conexión de Wayland aún abierta.
    drop(winit_app);
    instance::forget();
    if let Err(e) = res {
        eprintln!("cid: {e}");
        std::process::exit(1);
    }
    // Y se sale sin cerrar la conexión de Wayland: la comparte el hilo de
    // soltar ficheros (filedrop.rs), y cerrarla con él vivo lo tumbaba
    // (SIGSEGV al cerrar con Super+W).
    std::process::exit(0);
}
