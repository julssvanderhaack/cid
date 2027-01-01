//! La aplicación: los ficheros abiertos, la carpeta del proyecto, la barra
//! lateral y la terminal. Lo que hace cada acción está por áreas en `app/`; el
//! dibujo de la ventana, en chrome.rs, y el de menús y diálogos, en dialogs.rs.

use crate::i18n::tr;
use crate::complete::{self, Item, Popup};
use crate::diag::{self, Area, Level, Val};
use crate::dialogs::{Dialog, FileMode, Menu, PromptKind};
use crate::doc::Doc;
use crate::explorer::Explorer;
use crate::fault::{Fault, SaveError, SaveWhy};
use crate::lsp::{self, Lsp};
use crate::search::{self, Match};
use crate::settings::Settings;
use crate::syntax::Syntaxes;
use crate::terminal::TermPane;
use crate::theme::{self, Theme};
use crate::widgets::Look;
use egui::{Key, Modifiers, Pos2, Rect, ViewportCommand};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

mod action;
mod agent;
mod code;
mod edit;
mod files;
mod launch;
mod notes;
mod pdf;
mod remote;
mod view;
mod windows;

pub use action::Action;
use action::missing;

pub const APP_NAME: &str = "Cid Text Editor";
/// La fecha de esta versión (la 0.6).
pub const RELEASE_DATE: &str = "28 de diciembre de 2026";
/// El aviso de la licencia, en «Acerca de».
pub const WARRANTY: &str = "Este programa es software libre: puede redistribuirlo y/o modificarlo bajo los términos de la Licencia Pública General de GNU publicada por la Free Software Foundation, versión 3 o (a su elección) cualquier versión posterior.\n\nEste programa no tiene ningún tipo de garantía de uso: se distribuye tal cual, con la esperanza de que sea útil, pero SIN NINGUNA GARANTÍA, ni siquiera la garantía implícita de COMERCIABILIDAD o de IDONEIDAD PARA UN PROPÓSITO PARTICULAR. El autor no se hace responsable de los daños que pueda causar su uso. Consulte la Licencia Pública General de GNU para más detalles.";
pub const DEFAULT_FONT: f32 = 14.0;
pub const DEFAULT_RADIUS: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SideTab {
    Explorer,
    Tabs,
    Outline,
    Snippets,
    Search,
    Git,
    Notes,
    Tests,
    /// Las páginas y los marcadores del PDF que se ve.
    Pdf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Editor,
    Terminal,
}

/// Lo que una ventana pide al conjunto de ventanas (main.rs), que es quien
/// puede tocar a las demás.
pub enum HostReq {
    NewWindow,
    /// El fichero (su id) se va a otra ventana, o a una nueva.
    MoveTab(u64, Option<u64>),
    /// Se ha soltado la pestaña fuera de la ventana: a la que esté debajo
    /// del ratón o, si no hay ninguna, a una nueva.
    TabOut(u64),
    Close,
    QuitAll,
}

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub replace: String,
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    /// En una nota: cada párrafo o celda con su texto (la «línea» de cada coincidencia).
    pub spots: Vec<(crate::rich::model::Pos, String)>,
    key: (u64, u64, String, bool),
    pub focus: u8, // 1: llevar el teclado a la caja de buscar; 2: a la de reemplazar
    pub scroll: f32,
    pub follow: bool, // llevar la lista al resultado actual
}

/// Lo copiado o cortado en el explorador, listo para pegar en otra carpeta.
#[derive(Clone, Debug)]
pub struct FileClip {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

pub struct App {
    pub settings: Settings,
    pub themes: Vec<Theme>,
    pub theme: Theme,
    pub syn: Syntaxes,
    pub docs: Vec<Doc>,
    pub active: usize,
    pub(crate) next_id: u64,
    pub untitled: usize,
    pub root: PathBuf,
    pub explorer: Explorer,
    /// Lo copiado o cortado en el explorador (solo en memoria).
    pub file_clip: Option<FileClip>,
    pub side: SideTab,
    pub focus: Focus,
    /// Las terminales (pestañas de abajo) y la que se ve.
    pub terms: Vec<TermPane>,
    pub term_cur: usize,
    /// La pestaña «Salida» de las tareas, y si es la que se ve.
    pub output: crate::tasks::Output,
    pub show_output: bool,
    pub term_open: bool,
    pub search: SearchState,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub popup: Option<Popup>,
    pub popup_rect: Option<Rect>,
    pub caret_screen: Option<Pos2>,
    pub lsps: HashMap<String, Lsp>,
    lsp_failed: HashSet<String>,
    pub note: String,
    pub note_bad: bool,
    /// Está guardando el autoguardado: si falla, sin abrir un diálogo.
    pub quiet_save: bool,
    /// El aviso es de un trabajo largo que ha acabado bien (se ve más rato, en verde).
    pub note_done: bool,
    pub note_at: Option<std::time::Instant>,
    pub actions: Vec<Action>,
    pub tabs: Vec<Modifiers>, // los Tab que egui no debe usar para cambiar de foco
    pub own_keys: bool,       // el teclado es del editor o de la terminal
    visuals_for: String,
    pub(crate) hypr_address: String,
    title: String,
    pub settings_dirty: bool,
    quitting: bool,
    pub page: usize,
    pub ctx: egui::Context,
    /// Las herramientas de PDF: lo que se hace en otro hilo y lo pendiente.
    pub pdft: crate::pdftools::PdfTools,
    /// Lo que define el fichero (panel Navegar), y de qué estado del fichero sale.
    pub symbols: Vec<crate::syntax::Symbol>,
    pub symbols_key: (u64, u64, usize),
    /// La página de Ajustes que se ve.
    pub settings_page: u8,
    /// La sección de Apariencia (la columna de la izquierda).
    pub settings_sub: u8,
    /// La sección de «Ajustes del editor» que se ve.
    pub settings_sub_ed: u8,
    /// Lo que se busca en Ajustes, lo que se ha bajado la página y la opción
    /// encontrada que se ilumina (y si aún hay que llevarla a la vista).
    pub settings_query: String,
    /// La orden a la que se está dando un atajo nuevo (Ajustes → Atajos).
    pub key_capture: Option<&'static str>,
    pub settings_scroll: f32,
    pub settings_flash: Option<(String, std::time::Instant, bool)>,
    pub theme_drop: bool,
    /// F11 en «solo el editor».
    pub zen: bool,
    /// En «solo el editor», la barra lateral abierta (empieza cerrada).
    pub zen_side: bool,
    /// Ctrl+rueda sobre el texto que aún no llega a un paso de zoom.
    pub zoom_acc: f32,
    /// Lo elegido para comparar después con otro (pestaña o fichero).
    pub compare_pick: Option<crate::diff::Side>,
    /// Lo que se hace cuando la tarea de «Salida» termina bien (p. ej. ejecutar lo compilado).
    pub after_task: Option<Action>,
    pub pending_run: Option<crate::tasks::PendingRun>,
    /// Las pruebas del fichero y lo que han dado.
    pub tests: crate::testrun::Tests,
    pub coverage: crate::coverage::Coverage,
    /// Lo último copiado (Ctrl+Alt+V).
    pub clips: crate::cliphist::Clips,
    /// El desplegable de los botones de la ventana, abierto (Ajustes).
    pub winbtn_drop: bool,
    /// Lo copiado de una nota (texto, con su formato, y de qué carpeta).
    pub note_clip: Option<(String, Vec<crate::rich::model::Block>, PathBuf)>,
    /// Las tipografías del sistema cargadas para las notas, y si tienen cursiva propia.
    pub note_fonts: Vec<String>,
    pub note_font_italic: std::collections::HashMap<String, bool>,
    /// La macro que se está grabando, y la última grabada.
    pub macro_rec: Option<Vec<egui::Event>>,
    /// El modo Vim del editor (si está puesto en los ajustes).
    pub vim: crate::vim::Vim,
    /// Las sugerencias de la IA al escribir código.
    pub ai: crate::aisuggest::AiSuggest,
    /// Lo que hace la IA desde los botones (ver `aiact.rs`).
    pub quick: crate::aiact::Quick,
    /// Lo que el agente le pide al editor (ver `edmcp.rs`).
    pub edmcp: crate::edmcp::EdMcp,
    /// Con qué cuenta el agente en este equipo (ver `kit.rs`).
    pub kit: crate::kit::Kit,
    /// Editar en el sitio (Ctrl+I), lo cambiado por el agente, la revisión de
    /// los cambios y los puntos de control; y dónde caen en la pantalla las
    /// líneas de todo ello.
    pub inline: Option<crate::aiedit::Inline>,
    pub marks: crate::aimarks::Marks,
    pub ai_review: crate::aireview::Review,
    pub points: crate::checkpoint::Points,
    pub ai_rows: crate::aiedit::Rows,
    /// El turno del agente que se acaba de ver, el programa que se está
    /// probando, la captura que se le enseña, la idea de la que sale el
    /// proyecto y lo que se ofrece apuntar.
    pub turn: Option<crate::turn::Turn>,
    pub runner: crate::turn::Runner,
    pub shot: Option<crate::shot::Shot>,
    /// Cómo se veía el programa antes y cómo se ve ahora.
    pub snaps: crate::snaps::Snaps,
    /// «¿Está listo para Cid?» (ver `ready.rs`).
    pub ready: Option<crate::ready::Ready>,
    pub shot_rx: Option<crate::job::Job<Result<Vec<u8>, String>>>,
    pub idea: crate::idea::Idea,
    /// El plan del proyecto y sus objetivos (`.cid/plan.md`).
    pub plan: crate::plan::Plan,
    pub memo: Option<String>,
    /// Dónde se abrió el menú «Mostrar» (para volver a abrirlo al cambiar algo).
    pub show_at: Option<egui::Pos2>,
    pub macro_last: Vec<egui::Event>,
    pub gitline: crate::gitline::GitLine,
    pub disk: crate::disk::Disk,
    /// Las pestañas con resultados de búsqueda: a dónde lleva cada línea y qué se marca.
    pub search_tabs: HashMap<u64, (Vec<Option<(PathBuf, usize, usize)>>, Vec<crate::search::Match>)>,
    pub watch: crate::files::Watch,
    pub agent: crate::agent::AgentState,
    pub remote: crate::remote::RemoteState,
    pub spell: crate::spell::Spell,
    pub print: crate::print::Printing,
    pub debug: crate::debug::Debug,
    pub notes: crate::notes::Notes,
    pub agenda: crate::agenda::Agenda,
    /// El selector de color abierto: (documento, desde, hasta, color, texto de antes, dónde).
    pub color_edit: Option<(u64, usize, usize, egui::Color32, String, egui::Pos2)>,
    pub outline_filter: String,
    pub panel_scroll: [f32; 5], // pestañas, navegar, esqueletos
    pub fonts: Option<Vec<crate::fonts::Family>>,
    pub pinch: Option<crate::gestures::Pinch>,
    pub code: crate::code::CodeState,
    /// «N referencias» de cada función.
    pub lens: crate::lens::Lens,
    pub session_saved: Vec<(u64, u64, usize)>,
    pub session_at: std::time::Instant,
    pub backups_written: Vec<(u64, u64)>,
    /// Lo que distingue las copias de esta ventana de las que dejó otra vida de
    /// Cid: así escribir una nueva nunca pisa una de antes.
    pub backups_tag: u128,
    /// Si esta ventana lleva la sesión de la carpeta (`None`: aún no se ha mirado).
    pub session_owner: Option<bool>,
    /// Los ficheros de las otras ventanas, para la sesión (solo en la principal).
    pub guests: Vec<crate::session::Guest>,
    /// Si se confía en la carpeta del proyecto (`None`: aún no se ha preguntado).
    pub trust: Option<bool>,
    pub pending_exit: Option<Action>,
    /// El texto que espera a que se elija el fichero con el que compararlo.
    pub compare_pending: Option<(String, String)>,
    pub psearch: crate::psearch::ProjectSearch,
    pub retest: crate::retest::Watch,
    pub split: crate::split::SplitState,
    pub user_snippets: crate::snippets::UserSnippets,
    pub git: crate::git::GitState,
    /// El número de esta ventana, y si no es la principal (la principal es
    /// la que lleva la sesión de la carpeta).
    pub win_id: u64,
    pub secondary: bool,
    /// Las demás ventanas abiertas: su número y su nombre.
    pub others: Vec<(u64, String)>,
    /// Lo que se pide al conjunto de ventanas.
    pub out: Vec<HostReq>,
    /// Dónde está el ratón en esta ventana, si está, y si tiene el teclado.
    pub pointer_in: Option<Pos2>,
    pub win_focused: bool,
    /// La pestaña (su fichero) que se está arrastrando.
    pub tab_drag: Option<u64>,
    /// Cuánto se ha desplazado la fila de pestañas (cuando no caben).
    pub tab_scroll: f32,
    /// La vista previa de LaTeX (compilada).
    pub tex: Option<Box<crate::latex::TexPreview>>,
    /// Las pestañas no caben en su fila (y el «+ Nuevo» sale arriba).
    pub tabs_overflow: bool,
    /// La pestaña que se hizo ver la última vez (al cambiar, se la lleva a la vista).
    pub tab_revealed: Option<u64>,
    /// Cuántas pestañas (las primeras) caben en el hueco de la barra de arriba;
    /// las demás van en la fila de debajo.
    pub top_tabs: usize,
    /// Dónde se dibujó cada pestaña en este fotograma (por su índice), para
    /// cambiarlas de sitio arrastrando.
    pub tab_rects: Vec<Rect>,
    /// Dónde se dibujó la barra del agente (soltar ficheros en ella se los da).
    pub agent_rect: Option<Rect>,
    /// Dónde se ven un PDF o una vista previa (llevan su propia inercia).
    pub momentum_skip: Vec<Rect>,
    /// Ficheros soltados que esperan a saberse dónde (X11 no lo dice al soltar).
    pending_drop: Option<(Vec<PathBuf>, std::time::Instant)>,
    settings_seen: u64,
}

impl App {
    /// La ventana principal, con lo que se le pasó a Cid: la primera carpeta
    /// es la del proyecto (si no hay, la actual) y cada fichero, una pestaña.
    pub fn new(cc: &eframe::CreationContext<'_>, args: Vec<PathBuf>) -> Self {
        Self::build(&cc.egui_ctx, crate::gestures::Pinch::new(cc), args, false)
    }

    /// Otra ventana en la misma carpeta, vacía y sin sesión propia.
    pub fn new_window(ctx: &egui::Context, root: PathBuf, win_id: u64) -> Self {
        let mut app = Self::build(ctx, None, vec![root], true);
        app.win_id = win_id;
        app
    }

    fn build(ctx: &egui::Context, pinch: Option<crate::gestures::Pinch>, args: Vec<PathBuf>, secondary: bool) -> Self {
        let settings = Settings::load();
        if !secondary {
            // Las letras y el idioma son de todo el programa: los pone la primera ventana.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            crate::i18n::set_lang(&settings.lang);
            crate::fonts::install(ctx, &settings.font, &settings.ui_font, &[]);
        }
        let syn = Syntaxes::new();
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let args: Vec<PathBuf> = args.iter().map(|p| cwd.join(p)).collect();
        let root = args.iter().find(|p| p.is_dir()).cloned().unwrap_or(cwd);
        let root = crate::sys::canon(&root);
        let mut explorer = Explorer::new(root.clone());
        explorer.set_sort(crate::explorer::SortBy::from_key(&settings.explorer_sort), settings.explorer_sort_reverse);
        let mut app = Self {
            theme: theme::find(&settings.theme),
            themes: theme::all(),
            settings,
            syn,
            docs: vec![],
            active: 0,
            next_id: 1,
            untitled: 0,
            explorer,
            file_clip: None,
            root,
            side: SideTab::Explorer,
            focus: Focus::Editor,
            terms: Vec::new(),
            term_cur: 0,
            output: Default::default(),
            show_output: false,
            term_open: false,
            search: SearchState::default(),
            menu: None,
            dialog: None,
            popup: None,
            popup_rect: None,
            caret_screen: None,
            lsps: HashMap::new(),
            lsp_failed: HashSet::new(),
            note: String::new(),
            note_bad: false,
            quiet_save: false,
            note_done: false,
            note_at: None,
            actions: vec![],
            tabs: vec![],
            own_keys: true,
            visuals_for: String::new(),
            hypr_address: String::new(),
            title: String::new(),
            settings_dirty: false,
            quitting: false,
            page: 20,
            ctx: ctx.clone(),
            pdft: Default::default(),
            symbols: vec![],
            symbols_key: (0, 0, 0),
            settings_page: 0,
            settings_sub: 0,
            settings_sub_ed: 0,
            settings_query: String::new(),
            key_capture: None,
            settings_scroll: 0.0,
            settings_flash: None,
            theme_drop: false,
            zen: false,
            zen_side: false,
            zoom_acc: 0.0,
            compare_pick: None,
            after_task: None,
            pending_run: None,
            tests: Default::default(),
            coverage: Default::default(),
            clips: Default::default(),
            winbtn_drop: false,
            note_clip: None,
            note_fonts: vec![],
            note_font_italic: Default::default(),
            macro_rec: None,
            vim: Default::default(),
            ai: Default::default(),
            quick: Default::default(),
            edmcp: Default::default(),
            kit: Default::default(),
            inline: None,
            marks: Default::default(),
            ai_review: Default::default(),
            points: Default::default(),
            ai_rows: Default::default(),
            turn: None,
            runner: Default::default(),
            shot: None,
            snaps: Default::default(),
            ready: None,
            plan: Default::default(),
            shot_rx: None,
            idea: Default::default(),
            memo: None,
            show_at: None,
            macro_last: Vec::new(),
            gitline: Default::default(),
            disk: Default::default(),
            search_tabs: HashMap::new(),
            watch: Default::default(),
            agent: Default::default(),
            remote: Default::default(),
            spell: Default::default(),
            print: Default::default(),
            debug: Default::default(),
            notes: Default::default(),
            agenda: Default::default(),
            color_edit: None,
            outline_filter: String::new(),
            panel_scroll: [0.0; 5],
            fonts: None,
            pinch,
            code: Default::default(),
            lens: Default::default(),
            session_saved: vec![],
            session_at: std::time::Instant::now(),
            backups_written: vec![],
            backups_tag: std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis()),
            session_owner: None,
            guests: Vec::new(),
            trust: None,
            pending_exit: None,
            compare_pending: None,
            psearch: Default::default(),
            retest: Default::default(),
            split: Default::default(),
            user_snippets: Default::default(),
            git: Default::default(),
            win_id: 0,
            secondary,
            others: Vec::new(),
            out: Vec::new(),
            pointer_in: None,
            win_focused: false,
            tab_drag: None,
            tab_scroll: 0.0,
            tex: None,
            tabs_overflow: false,
            tab_revealed: None,
            top_tabs: 0,
            tab_rects: Vec::new(),
            agent_rect: None,
            momentum_skip: Vec::new(),
            pending_drop: None,
            settings_seen: Settings::saves(),
        };
        app.start_index();
        if !secondary {
            app.restore_session();
            app.diag_tell();
        }
        app.open_args(&args);
        // La carpeta de esta vez, para abrir en ella la próxima (ver `main`).
        let here = app.root.to_string_lossy().into_owned();
        if app.settings.last_root != here && !cfg!(test) {
            app.settings.last_root = here;
            app.settings.save();
        }
        app
    }

    /// Abre los ficheros que se pasaron al lanzar Cid, cada uno en su pestaña
    /// y en su orden (las carpetas no: esas dicen dónde). Queda delante el
    /// primero que se pudo abrir.
    pub fn open_args(&mut self, ps: &[PathBuf]) {
        let mut first = None;
        for p in ps.iter().filter(|p| !p.is_dir()) {
            let before = (self.docs.len(), self.doc().map(|d| d.id));
            self.open_arg(p);
            let now = self.doc().map(|d| d.id);
            // Abierto, o ya lo estaba y delante (si falla, no cambia nada).
            let here = self.doc().and_then(|d| d.path.as_deref()).is_some_and(|q| q == p.as_path() || q == crate::sys::canon(p));
            if first.is_none() && (before != (self.docs.len(), now) || here) {
                first = now;
            }
        }
        if let Some(i) = first.and_then(|id| self.docs.iter().position(|d| d.id == id)) {
            self.active = i;
            if let Some(p) = self.docs[i].path.clone() {
                self.explorer.reveal(&p);
            }
        }
    }

    /// Abre un fichero que se pasó al lanzar Cid, o uno que aún no existe.
    fn open_arg(&mut self, p: &Path) {
        if p.is_file() {
            self.open_path(p);
        } else if !p.exists() && p.parent().is_some_and(|d| d.is_dir()) {
            // Un fichero que aún no existe: se abre vacío con ese nombre.
            self.new_doc();
            let syn = &self.syn;
            if let Some(d) = self.docs.last_mut() {
                d.set_path(p.to_path_buf(), syn);
            }
        }
    }

    pub fn look(&self) -> Look {
        Look { t: self.theme.clone(), size: self.settings.ui_font_size, radius: self.settings.corner_radius }
    }

    pub fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.note = tr(&text.into()).into_owned();
        self.note_bad = bad;
        self.note_done = false;
        self.note_at = (!self.note.is_empty()).then(std::time::Instant::now);
    }

    pub fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.active)
    }

    pub fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    pub fn syntax_name(&self, doc: &Doc) -> String {
        // Un volcado de visor_pv no está en la lista de lenguajes: solo se ve con uno abierto.
        if doc.syn.fp {
            return "Dump FP".into();
        }
        self.syn.name(doc.syn.syntax).to_string()
    }

    // ---- el tema de egui (para sus cajas de texto) ----

    pub fn apply_visuals(&mut self, ctx: &egui::Context) {
        let key = format!("{}/{}", self.theme.name, self.settings.ui_font_size);
        if self.visuals_for == key {
            return;
        }
        self.visuals_for = key;
        let t = &self.theme;
        let mut v = if t.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.override_text_color = Some(t.fg);
        v.selection.bg_fill = theme::alpha(t.accent, 0.35);
        v.selection.stroke = egui::Stroke::new(1.0, t.fg);
        v.text_cursor.stroke = egui::Stroke::new(2.0, t.accent);
        v.panel_fill = t.bg;
        v.window_fill = t.surface;
        v.extreme_bg_color = t.surface;
        ctx.set_visuals(v);
    }

    // ---- ficheros ----

    // ---- varias ventanas ----

    /// Con varias ventanas, los ajustes que guarda una los recogen las demás.
    pub fn sync_settings(&mut self) {
        let n = Settings::saves();
        if n == self.settings_seen {
            return;
        }
        self.settings_seen = n;
        if self.others.is_empty() {
            return; // los ha guardado esta misma ventana
        }
        if let Some(s) = Settings::latest() {
            if !s.theme.eq_ignore_ascii_case(&self.settings.theme) {
                self.theme = self.themes.iter().find(|t| t.name.eq_ignore_ascii_case(&s.theme)).cloned().unwrap_or_else(|| theme::find(&s.theme));
            }
            if s.font_size != self.settings.font_size || s.font != self.settings.font {
                for d in self.docs.iter_mut() {
                    d.max_w = 0.0;
                }
            }
            self.settings = s;
        }
    }

    /// Lo primero de cada fotograma: los ajustes de las otras ventanas, dónde
    /// está el ratón y lo que se haya soltado encima.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.sync_settings();
        let (pointer, focused, dropped) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            (i.pointer.hover_pos(), i.viewport().focused.unwrap_or(false), dropped)
        });
        self.pointer_in = pointer;
        self.win_focused = focused;
        if !dropped.is_empty() {
            self.pending_drop = Some((dropped, std::time::Instant::now()));
        }
        // Al soltar aún no se sabe dónde: el ratón vuelve a la ventana enseguida.
        let waited = self.pending_drop.as_ref().map(|(_, at)| at.elapsed().as_millis());
        if let Some(ms) = waited {
            if pointer.is_some() || ms > 150 {
                if let Some((paths, _)) = self.pending_drop.take() {
                    self.drop_files(paths, pointer);
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
    }

    /// Ficheros soltados en la ventana: en la barra de Claude van a su
    /// contexto; en cualquier otro sitio se abren en pestañas.
    pub fn drop_files(&mut self, paths: Vec<PathBuf>, pos: Option<Pos2>) {
        if paths.is_empty() {
            return;
        }
        let on_agent = self.settings.agent_panel && self.agent.open && pos.is_some_and(|p| self.agent_rect.is_some_and(|r| r.contains(p)));
        if on_agent {
            self.agent_attach(paths);
            return;
        }
        let mut opened = 0;
        let mut folder = None;
        for p in &paths {
            if p.is_dir() {
                folder = Some(p.clone());
            } else if p.is_file() {
                self.open_path(p);
                opened += 1;
            }
        }
        // Una carpeta sola se abre como proyecto.
        match folder {
            Some(dir) if opened == 0 => self.open_folder(&dir),
            _ if opened == 0 => self.say("Lo que se ha soltado no es un fichero", true),
            _ => {}
        }
    }

    /// En las ventanas que no son la primera, egui ya ha visto el Tab cuando
    /// llega aquí (a la primera se lo aparta `raw_input_hook`): se recoge
    /// para el editor o la terminal, y al acabar el fotograma se deshace el
    /// cambio de foco que egui haya hecho con él (`tab_hook_end`).
    pub fn tab_hook(&mut self, ctx: &egui::Context) -> bool {
        if !self.own_keys {
            return false;
        }
        let tabs = &mut self.tabs;
        let mut got = false;
        ctx.input_mut(|i| {
            i.events.retain(|ev| match ev {
                egui::Event::Key { key: Key::Tab, pressed, modifiers, .. } => {
                    if *pressed {
                        tabs.push(*modifiers);
                        got = true;
                    }
                    false
                }
                _ => true,
            });
        });
        got
    }

    pub fn tab_hook_end(&mut self, ctx: &egui::Context) {
        release_focus(ctx);
        self.own_keys = self.menu.is_none() && self.dialog.is_none();
    }

    // ---- las órdenes ----

    /// Colorea un documento sin nombre según lo que parece su texto.
    pub fn guess_language(&mut self) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let text = d.buf.slice(0, d.buf.len_chars().min(20_000));
        let Some(ext) = crate::langguess::guess(&text) else { return };
        let idx = self.syn.detect(&format!("x.{ext}"), "");
        if idx == self.syn.plain {
            return;
        }
        d.syn.set_syntax(idx);
        let name = self.syn.name(idx).to_string();
        self.say(format!("{} {name}", crate::i18n::tr("Parece")), false);
    }

    pub(crate) fn edit(&mut self, f: impl FnOnce(&mut Doc)) {
        if let Some(d) = self.doc_mut() {
            if !d.is_media() {
                f(d);
            }
        }
        self.popup = None;
    }

    /// Lo que hace el diálogo de pedir un texto al aceptar.
    pub fn prompt_done(&mut self, kind: PromptKind, value: String) {
        let value = value.trim().to_string();
        if value.is_empty() {
            return;
        }
        match kind {
            PromptKind::RenameSymbol => self.rename_to(&value),
            PromptKind::Layout => self.save_layout(value),
            PromptKind::NewProject => self.new_project_at(&value),
            PromptKind::PdfAuthor => {
                self.settings.pdf_author = value;
                self.settings_dirty = true;
            }
            PromptKind::PdfScale => {
                let n = value.trim_start_matches("1:").replace(',', ".").parse::<f32>().unwrap_or(1.0).max(0.0001);
                if let Some(p) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    p.scale = n;
                }
            }
            PromptKind::Git(ask) => self.git_ask_done(ask, value),
            PromptKind::NoteLink => self.note_cmd(crate::rich::Cmd::SetLink(value)),
            PromptKind::NoteFolder(parent) => self.make_note_folder(parent, value),
            PromptKind::RenameNoteFolder(p) => self.rename_note_folder(p, value),
            PromptKind::Debug => {
                if !value.trim().is_empty() {
                    self.start_debug(value.trim().to_string(), &self.ctx.clone());
                }
            }
            PromptKind::Task => {
                if !value.trim().is_empty() {
                    let v = value.trim().to_string();
                    self.run_task(v.clone(), v, &self.ctx.clone());
                }
            }
            PromptKind::GotoLine => {
                if let (Ok(n), Some(d)) = (value.parse::<usize>(), self.doc_mut()) {
                    d.goto_line(n.saturating_sub(1));
                    self.focus = Focus::Editor;
                }
            }
            PromptKind::NewFile(_) | PromptKind::NewFileFrom(..) => {
                let (dir, given) = match kind {
                    PromptKind::NewFileFrom(dir, body) => (dir, Some(body)),
                    PromptKind::NewFile(dir) => (dir, None),
                    _ => unreachable!(),
                };
                let p = dir.join(&value);
                if p.exists() {
                    self.say(format!("Ya existe {}", p.display()), true);
                } else {
                    if let Some(parent) = p.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let tpl = if given.is_some() || self.settings.templates { crate::templates::for_new_with(&p, &self.settings.license, given) } else { None };
                    match std::fs::write(&p, tpl.as_ref().map(|t| t.0.as_str()).unwrap_or("")) {
                        Ok(()) => {
                            self.explorer.refresh();
                            self.index_changed(&p);
                            self.explorer.expanded.insert(dir);
                            self.open_path(&p);
                            if let (Some((_, at)), Some(d)) = (tpl, self.doc_mut()) {
                                d.set_caret(at.min(d.buf.len_chars()), false);
                            }
                        }
                        Err(e) => self.say(format!("No se pudo crear: {e}"), true),
                    }
                }
            }
            PromptKind::NewFolder(dir) => {
                let p = dir.join(&value);
                match std::fs::create_dir_all(&p) {
                    Ok(()) => {
                        self.explorer.expanded.insert(dir);
                        self.explorer.refresh();
                    }
                    Err(e) => self.say(format!("No se pudo crear: {e}"), true),
                }
            }
            PromptKind::Rename(old) => {
                if let Err(e) = self.rename_path(&old, &old.with_file_name(&value)) {
                    self.say(e, true);
                }
            }
        }
    }

    // ---- buscar y reemplazar ----

    pub fn search_active(&self) -> bool {
        self.settings.sidebar && self.side == SideTab::Search && !self.search.query.is_empty()
    }

    pub fn refresh_search(&mut self) {
        self.search_again(false);
    }

    /// Pone al día lo encontrado. `lazy`: si solo ha cambiado el texto de un
    /// documento grande, puede esperar a que se deje de escribir.
    pub fn search_again(&mut self, lazy: bool) {
        let ignore = self.settings.ignore_case;
        let Some(doc) = self.docs.get(self.active) else {
            self.search.matches.clear();
            self.search.current = None;
            return;
        };
        let query = if self.settings.sidebar && self.side == SideTab::Search { self.search.query.clone() } else { String::new() };
        // Una nota se busca en sus párrafos y celdas; lo demás, en su texto.
        let version = doc.note.as_ref().map_or(doc.buf.version(), |nv| nv.version);
        let key = (doc.id, version, query, ignore);
        if key == self.search.key {
            return;
        }
        // Al escribir en un documento grande no se vuelve a buscar en cada tecla.
        let typing = lazy && doc.big() && (key.0, &key.2, key.3) == (self.search.key.0, &self.search.key.2, self.search.key.3);
        if typing && doc.buf.idle_for() < std::time::Duration::from_millis(400) {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(410));
            return;
        }
        match doc.note.as_ref() {
            Some(nv) => {
                self.search.spots = nv.texts();
                self.search.matches = search::find_in(self.search.spots.iter().map(|s| s.1.chars()), &key.2, ignore);
            }
            None => {
                self.search.spots.clear();
                self.search.matches = search::find_all(&doc.buf, &key.2, ignore);
                // En un Word se busca en lo que se lee, no en las etiquetas del HTML.
                if doc.office {
                    self.search.matches.retain(|m| !crate::office::in_markup(&doc.buf.line_text(m.line), m.start));
                }
            }
        }
        // En un documento, lo que se busca se ve de corrido (las páginas no lo marcan).
        if !key.2.is_empty() {
            if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.office && d.pdf.is_some()) {
                d.reading = true;
                d.pages_off = d.pdf.take();
            }
        }
        self.search.key = key;
        // El actual: el que está elegido, o el primero desde el cursor.
        let at = self.matches_before(true);
        self.search.current = if self.search.matches.is_empty() { None } else { Some(at.min(self.search.matches.len() - 1)) };
        self.search.follow = true;
    }

    fn match_range(doc: &Doc, m: &Match) -> (usize, usize) {
        let ls = doc.buf.line_start(m.line);
        (ls + m.start, ls + m.end)
    }

    /// En una nota: de dónde a dónde va una coincidencia.
    fn note_span(&self, m: &Match) -> Option<(crate::rich::model::Pos, crate::rich::model::Pos)> {
        let (p, _) = self.search.spots.get(m.line)?;
        Some((crate::rich::model::Pos { c: m.start, ..*p }, crate::rich::model::Pos { c: m.end, ..*p }))
    }

    /// Cuántas coincidencias hay antes del cursor (o del principio de lo elegido).
    fn matches_before(&self, sel_start: bool) -> usize {
        let Some(doc) = self.docs.get(self.active) else { return 0 };
        let ms = &self.search.matches;
        match doc.note.as_ref() {
            Some(nv) => {
                let at = if sel_start { nv.selection().0 } else { nv.cur };
                ms.partition_point(|m| self.note_span(m).is_some_and(|(a, _)| a < at))
            }
            None => {
                let caret = if sel_start { doc.caret.min(doc.anchor) } else { doc.caret };
                ms.partition_point(|m| doc.buf.line_start(m.line) + m.start < caret)
            }
        }
    }

    /// La coincidencia actual, si es justo lo que está elegido.
    fn selected_match(&self) -> Option<usize> {
        let i = self.search.current?;
        let m = self.search.matches.get(i)?;
        let doc = self.docs.get(self.active)?;
        let same = match doc.note.as_ref() {
            Some(nv) => self.note_span(m).is_some_and(|span| nv.selection() == span),
            None => doc.selection() == Some(Self::match_range(doc, m)),
        };
        same.then_some(i)
    }

    /// Elige la coincidencia `i` y la lleva a la vista: en el código, en la
    /// nota y en la vista previa (la de en lugar del código o la de al lado).
    pub fn select_match(&mut self, i: usize) {
        self.show_match(i);
        self.seek_previews(i);
    }

    /// Elige la coincidencia `i` (en el texto o en la nota), sin tocar la vista previa.
    fn show_match(&mut self, i: usize) {
        let Some(m) = self.search.matches.get(i).copied() else { return };
        let span = self.note_span(&m);
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        match doc.note.as_mut() {
            Some(nv) => {
                if let Some((a, b)) = span {
                    nv.show(a, b, false);
                }
            }
            None => {
                let (a, b) = Self::match_range(doc, &m);
                doc.set_caret(a, false);
                doc.set_caret(b, true);
            }
        }
        self.search.current = Some(i);
        self.search.follow = true;
    }

    /// Que la vista previa (la de en lugar del código o la de al lado) vaya a
    /// la coincidencia `i`: la que sale de su línea y su columna del fuente.
    fn seek_previews(&mut self, i: usize) {
        let Some(m) = self.search.matches.get(i).copied() else { return };
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let id = doc.id;
        if let Some(pv) = doc.preview.as_mut() {
            pv.seek = Some((m.line, m.start));
        }
        if matches!(self.split.view, Some(crate::split::Split::Preview)) {
            if let Some((pid, pv)) = self.split.preview.as_mut() {
                if *pid == id {
                    pv.seek = Some((m.line, m.start));
                }
            }
        }
    }

    /// En la vista previa se ha ido a otra coincidencia (F3, ↑ ↓): la lista de
    /// Buscar marca la misma, la de esa línea y esa columna del fuente (o la más cercana).
    pub fn preview_picked(&mut self, line: usize, col: usize) {
        self.refresh_search();
        let ms = &self.search.matches;
        if ms.is_empty() {
            return;
        }
        let first = ms.partition_point(|m| m.line < line);
        let here = ms[first..].iter().take_while(|m| m.line == line).count();
        let i = (first..first + here).min_by_key(|&k| ms[k].start.abs_diff(col)).unwrap_or(first.min(ms.len() - 1));
        self.show_match(i);
    }

    pub fn find_step(&mut self, forward: bool) {
        // En la vista previa, la siguiente coincidencia de lo que se ve.
        if let Some(pv) = self.docs.get_mut(self.active).and_then(|d| d.preview.as_mut()) {
            pv.step = Some(forward);
            return;
        }
        self.step_match(forward);
    }

    /// A la coincidencia siguiente (o la anterior) de la lista, dando la vuelta.
    fn step_match(&mut self, forward: bool) {
        self.refresh_search();
        let n = self.search.matches.len();
        if n == 0 {
            return;
        }
        let next = match self.selected_match() {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => {
                let at = self.matches_before(false);
                if forward {
                    at % n
                } else {
                    (at + n - 1) % n
                }
            }
        };
        self.select_match(next);
    }

    pub fn replace_one(&mut self) {
        if self.doc().is_some_and(|d| d.office) {
            return;
        }
        self.refresh_search();
        let ignore = self.settings.ignore_case;
        // La primera vez se elige la coincidencia; la siguiente, se cambia.
        if let Some(i) = self.selected_match() {
            let m = self.search.matches[i];
            match self.note_span(&m) {
                Some((a, b)) => {
                    let found: String = self.search.spots[m.line].1.chars().skip(m.start).take(m.end - m.start).collect();
                    let new = search::adapt_case(&found, &self.search.replace, ignore);
                    if let Some(nv) = self.docs.get_mut(self.active).and_then(|d| d.note.as_mut()) {
                        nv.replace_spans(&[(a, b.c, new.clone())]);
                        let after = crate::rich::model::Pos { c: a.c + new.chars().count(), ..a };
                        nv.anchor = after;
                        nv.cur = after;
                    }
                }
                None => {
                    if let Some(doc) = self.docs.get_mut(self.active) {
                        let (a, b) = Self::match_range(doc, &m);
                        let found = doc.buf.slice(a, b);
                        let new = search::adapt_case(&found, &self.search.replace, ignore);
                        doc.buf.break_group();
                        doc.replace_range(a, b, &new);
                        doc.buf.break_group();
                    }
                }
            }
        }
        // A la siguiente de la lista (también con la vista previa: la busca ella).
        self.step_match(true);
    }

    pub fn replace_all(&mut self) {
        if self.doc().is_some_and(|d| d.office) {
            return;
        }
        self.refresh_search();
        let ignore = self.settings.ignore_case;
        let n = self.search.matches.len();
        if n == 0 {
            return;
        }
        let in_note = self.docs.get(self.active).is_some_and(|d| d.note.is_some());
        if in_note {
            let spans: Vec<(crate::rich::model::Pos, usize, String)> = self
                .search
                .matches
                .iter()
                .filter_map(|m| {
                    let (a, b) = self.note_span(m)?;
                    let found: String = self.search.spots[m.line].1.chars().skip(m.start).take(m.end - m.start).collect();
                    Some((a, b.c, search::adapt_case(&found, &self.search.replace, ignore)))
                })
                .collect();
            if let Some(nv) = self.docs.get_mut(self.active).and_then(|d| d.note.as_mut()) {
                nv.replace_spans(&spans);
            }
        } else {
            let Some(doc) = self.docs.get_mut(self.active) else { return };
            doc.buf.break_group();
            for m in self.search.matches.iter().rev() {
                let (a, b) = Self::match_range(doc, m);
                let found = doc.buf.slice(a, b);
                let new = search::adapt_case(&found, &self.search.replace, ignore);
                doc.replace_range(a, b, &new);
            }
            doc.buf.break_group();
        }
        self.say(format!("{n} reemplazados"), false);
    }

    /// Lo encontrado en la nota activa, para marcarlo en ella: dónde empieza
    /// cada coincidencia, dónde acaba y si es la actual.
    pub fn note_finds(&self) -> Vec<(crate::rich::model::Pos, usize, bool)> {
        let Some(doc) = self.docs.get(self.active) else { return vec![] };
        if doc.note.is_none() || !self.search_active() || self.psearch.on || self.search.key.0 != doc.id {
            return vec![];
        }
        let cur = self.search.current;
        self.search.matches.iter().enumerate().filter_map(|(i, m)| self.note_span(m).map(|(a, b)| (a, b.c, cur == Some(i)))).collect()
    }

    // ---- autocompletar ----

    /// Si se puede arrancar lo que ejecuta código de la carpeta (un servidor
    /// de lenguaje lee la configuración del proyecto y puede compilarlo).
    /// La primera vez se pregunta; mientras tanto, no.
    pub fn trusted(&mut self) -> bool {
        if !self.settings.ask_trust {
            return true;
        }
        if let Some(t) = self.trust {
            return t;
        }
        let root = self.root.to_string_lossy().into_owned();
        let inside = |f: &String| root == *f || root.starts_with(&format!("{}/", f.trim_end_matches('/'))) || root.starts_with(&format!("{}\\", f.trim_end_matches('\\')));
        if self.settings.trusted_folders.iter().any(inside) {
            self.trust = Some(true);
            return true;
        }
        if self.dialog.is_none() {
            self.trust = Some(false); // hasta que se conteste
            let name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(root);
            self.dialog = Some(Dialog::confirm(
                format!("¿Confías en la carpeta «{name}»?\n\nSi confías, Cid arranca sus servidores de lenguaje (autocompletado, errores, ir a la definición) y le da formato al guardar. Esas herramientas leen la configuración del proyecto y pueden ejecutar código suyo. Si no, se edita igual, pero sin ellas."),
                vec![("No, sin ellas".into(), Action::TrustFolder(false), false), ("Confiar".into(), Action::TrustFolder(true), true)],
            ));
        }
        false
    }

    pub fn lsp_key(&mut self, syntax: &str, ctx: &egui::Context) -> Option<(String, &'static str)> {
        let (cmds, lang) = lsp::server_for(syntax)?;
        if !cmds.iter().any(|c| lsp::in_path(c[0])) || !self.trusted() {
            return None;
        }
        for cmd in cmds {
            let key = cmd[0].to_string();
            if self.lsps.contains_key(&key) {
                return Some((key, lang));
            }
            if self.lsp_failed.contains(&key) {
                continue;
            }
            if lsp::in_path(cmd[0]) {
                if let Some(l) = Lsp::start(cmd, &self.root, ctx) {
                    self.lsps.insert(key.clone(), l);
                    return Some((key, lang));
                }
            }
            self.lsp_failed.insert(key);
        }
        None
    }

    /// Cuánto zoom tiene lo que se ve, como lo cambia `Action::Zoom`: la
    /// imagen o el PDF, la vista previa de al lado (si es la que tiene el
    /// teclado), la nota, la vista previa o la letra del editor.
    pub fn zoom_label(&self) -> Option<String> {
        let d = self.doc()?;
        let pct = |z: f32| format!("{} %", (z * 100.0).round() as i32);
        if let Some(pdf) = &d.pdf {
            return Some(pct(pdf.zoom));
        }
        if let Some(sh) = &d.sheet {
            return Some(pct(sh.zoom));
        }
        if let Some(img) = &d.image {
            return Some(img.zoom_percent().map(|z| format!("{z} %")).unwrap_or_else(|| crate::i18n::tr("Ajustada").into_owned()));
        }
        if self.split.keys && self.split.view == Some(crate::split::Split::Preview) {
            if let Some((id, pv)) = &self.split.preview {
                if *id == d.id {
                    return Some(pct(pv.zoom()));
                }
            }
        }
        if let Some(nv) = &d.note {
            return Some(pct(nv.zoom()));
        }
        if let Some(pv) = &d.preview {
            return Some(pct(pv.zoom()));
        }
        Some(pct(self.settings.font_size / DEFAULT_FONT))
    }

    pub fn lsp_name(&self, syntax: &str) -> Option<&str> {
        let (cmds, _) = lsp::server_for(syntax)?;
        cmds.iter().find_map(|c| self.lsps.get(c[0]).map(|l| l.name.as_str()))
    }

    pub fn update_completion(&mut self, ctx: &egui::Context, manual: bool) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let (start, prefix) = doc.word_prefix();
        let syntax = self.syn.set.syntaxes()[doc.syn.syntax].name.clone();
        let before = start.checked_sub(1).and_then(|p| doc.buf.char_at(p));
        let trigger = matches!(before, Some('.' | ':' | '>')) && doc.caret == start;
        if (prefix.is_empty() && !manual && !trigger) || (!manual && !self.settings.suggest_words && !self.settings.suggest_snippets) {
            self.popup = None;
            return;
        }
        let has_path = doc.path.is_some() && !doc.big() && doc.buf.len_chars() < 2_000_000;
        // Sin las palabras, solo los esqueletos (salvo con Ctrl+Espacio).
        let words_on = manual || self.settings.suggest_words;
        let key = if has_path && words_on { self.lsp_key(&syntax, ctx) } else { None };
        let doc = &self.docs[self.active];
        let mut words = if words_on { complete::word_items(doc, &prefix, &syntax) } else { vec![] };
        if words_on {
            words.extend(self.index_items(&prefix));
        }
        let old = self.popup.take();
        let snippets = if self.settings.suggest_snippets { complete::snippet_items(&prefix, &syntax, &self.user_snippets.for_lang(&syntax)) } else { vec![] };
        let mut popup = Popup { start, prefix, items: vec![], sel: 0, scroll: 0, lsp_req: None, lsp_items: vec![], snippets };
        if let Some(old) = old {
            if old.start == start {
                popup.lsp_items = old.lsp_items; // mientras llega la respuesta nueva
            }
        }
        if let (Some((key, lang)), Some(path)) = (key, doc.path.as_ref()) {
            if let Some(l) = self.lsps.get_mut(&key) {
                l.sync(path, lang, doc.buf.version(), || doc.buf.text());
                let (line, col) = doc.buf.line_col(doc.caret);
                let col16: usize = doc.buf.line_text(line).chars().take(col).map(|c| c.len_utf16()).sum();
                popup.lsp_req = Some(l.complete(path, line, col16));
            }
        }
        popup.merge(words);
        self.popup = (!popup.items.is_empty() || popup.lsp_req.is_some()).then_some(popup);
    }

    pub fn completion_arrived(&mut self, id: i64, items: Vec<lsp::Completion>) {
        let extra = match self.popup.as_ref() {
            Some(p) if p.lsp_req == Some(id) => self.index_items(&p.prefix),
            _ => return,
        };
        let Some(popup) = self.popup.as_mut() else { return };
        let Some(doc) = self.docs.get(self.active) else { return };
        popup.lsp_req = None;
        popup.lsp_items = items
            .into_iter()
            .map(|c| Item { label: c.label, insert: c.insert, detail: if c.detail.is_empty() { kind_name(c.kind).to_string() } else { c.detail }, snippet: None })
            .collect();
        let syntax = self.syn.set.syntaxes()[doc.syn.syntax].name.clone();
        let mut words = complete::word_items(doc, &popup.prefix, &syntax);
        words.extend(extra);
        popup.merge(words);
        if popup.items.is_empty() && popup.lsp_req.is_none() {
            self.popup = None;
        }
    }

    pub fn accept_completion(&mut self) {
        let Some(popup) = self.popup.take() else { return };
        let Some(item) = popup.items.get(popup.sel) else { return };
        if let Some(doc) = self.docs.get_mut(self.active) {
            if popup.start <= doc.caret {
                doc.buf.break_group();
                doc.replace_range(popup.start, doc.caret, &item.insert);
                if let Some(body) = &item.snippet {
                    doc.insert_snippet(body);
                }
                doc.buf.break_group();
            }
        }
    }

    // ---- el teclado ----

    fn shortcut(key: Key, m: Modifiers, term: bool, note: bool) -> Option<Action> {
        let ctrl = m.ctrl || m.command;
        // Los interruptores del menú «Mostrar» (Ctrl+Alt+letra), de su lista.
        if ctrl && m.alt && !term {
            if let Some(c) = crate::keys::combo(key, m) {
                if let Some(cmd) = crate::keys::COMMANDS.iter().find(|cmd| cmd.keys == c && matches!((cmd.action)(), Action::ToggleShow(..))) {
                    return Some((cmd.action)());
                }
            }
        }
        if m.alt && !ctrl && !m.shift && !term {
            match key {
                Key::Z => return Some(Action::ToggleWrap),
                Key::K if !note => return Some(Action::AgentAsk(crate::agent::AiAsk::Add)),
                Key::ArrowUp => return Some(Action::Tool(crate::tools::Tool::MoveUp)),
                Key::ArrowDown => return Some(Action::Tool(crate::tools::Tool::MoveDown)),
                _ => {}
            }
        }
        if m.alt && m.shift && !ctrl && !term && key == Key::H {
            return Some(Action::CallHierarchy(true));
        }
        if m.alt && m.shift && !ctrl && !term && matches!(key, Key::ArrowLeft | Key::ArrowRight) {
            return Some(Action::ExpandSel(key == Key::ArrowRight));
        }
        if ctrl && m.alt && !m.shift && key == Key::N {
            return Some(Action::NewWindow);
        }
        if ctrl && m.alt && !m.shift && key == Key::V && !term {
            return Some(Action::PasteHistory);
        }
        if key == Key::F5 && ctrl && !term {
            return Some(Action::RunFile(if m.shift { crate::run::RunKind::PrimaryDebug } else { crate::run::RunKind::Primary }));
        }
        if key == Key::F5 && !term && !ctrl {
            return Some(Action::KeyF5(m.shift));
        }
        if key == Key::F11 && !ctrl {
            return Some(Action::KeyF11(m.shift));
        }
        if key == Key::F9 && !term && !ctrl && !m.shift {
            return Some(Action::ToggleBreakpoint(None));
        }
        if key == Key::F9 && !term && !ctrl && m.shift {
            return Some(Action::EditBreakpoint);
        }
        if key == Key::F10 && !term && !ctrl && !m.shift {
            return Some(Action::DebugCmd("next"));
        }
        if key == Key::F12 && !term {
            use crate::code::Goto;
            return Some(Action::Goto(if m.alt { Goto::Peek } else if m.shift { Goto::References } else if ctrl { Goto::Declaration } else { Goto::Definition }));
        }
        if key == Key::F2 && !term && ctrl && !m.shift {
            return Some(Action::ToggleBookmark);
        }
        if key == Key::F2 && !term && m.shift && !ctrl {
            return Some(Action::NextBookmark(true));
        }
        if key == Key::F2 && !term && !m.shift && !ctrl {
            return Some(Action::RenameSymbol);
        }
        if key == Key::I && !term && !note && ctrl && !m.shift && !m.alt {
            return Some(Action::AiInline);
        }
        if key == Key::Period && !term && ctrl && !m.shift && !m.alt {
            return Some(Action::CodeActions);
        }
        if ctrl && m.shift {
            return match key {
                Key::ArrowUp | Key::ArrowDown if term => Some(Action::TermJump(key == Key::ArrowUp)),
                Key::B => Some(Action::ToggleSidebar),
                Key::E => Some(Action::ShowSide(SideTab::Explorer)),
                Key::O if !term => Some(Action::OpenFolderDialog),
                Key::S if !term => Some(Action::SaveAs),
                Key::F if !term => Some(Action::FindInProject),
                Key::Slash | Key::Num7 if !term => Some(Action::Tool(crate::tools::Tool::ToggleComment)),
                Key::V if !term => Some(Action::TogglePreview),
                Key::K if !term => Some(Action::Tool(crate::tools::Tool::DeleteLine)),
                Key::U if !term => Some(Action::Tool(crate::tools::Tool::Upper)),
                Key::L if !term => Some(Action::Tool(crate::tools::Tool::Lower)),
                Key::T => Some(Action::ShowSide(SideTab::Tabs)),
                Key::G => Some(Action::ShowSide(SideTab::Git)),
                Key::P => Some(Action::Palette),
                Key::R if !term => Some(Action::MacroRecord),
                Key::Y if !term => Some(Action::MacroPlay),
                Key::I if !term => Some(Action::FormatDoc),
                Key::A if !term => Some(Action::ToggleAgent),
                Key::OpenBracket if !term => Some(Action::Fold(true)),
                Key::CloseBracket if !term => Some(Action::Fold(false)),
                Key::F2 if !term => Some(Action::NextBookmark(false)),
                Key::N if !term => Some(Action::ShowSide(SideTab::Outline)),
                _ => None,
            };
        }
        if ctrl && !m.alt {
            if matches!(key, Key::J | Key::Backtick) {
                return Some(Action::ToggleTerminal);
            }
            if key == Key::PageDown {
                return Some(Action::NextTab);
            }
            if key == Key::PageUp {
                return Some(Action::PrevTab);
            }
            if term {
                return None; // lo demás es de la terminal (Ctrl+W, Ctrl+S, Ctrl+F...)
            }
            return match key {
                Key::N => Some(Action::NewFile),
                Key::O => Some(Action::OpenFileDialog),
                Key::S => Some(Action::Save),
                Key::W => Some(Action::CloseTab(usize::MAX)),
                Key::F => Some(Action::Find),
                Key::H => Some(Action::Replace),
                Key::G => Some(Action::GotoLine),
                // En una nota, Ctrl+B es la negrita y Ctrl+/ la numeración.
                Key::B if !note => Some(Action::ToggleSidebar),
                Key::Comma => Some(Action::Settings),
                Key::Slash if !note => Some(Action::Tool(crate::tools::Tool::ToggleComment)),
                Key::P => Some(Action::QuickOpen),
                Key::Backslash => Some(Action::ToggleSplit),
                Key::Q => Some(Action::Quit),
                Key::Plus | Key::Equals => Some(Action::Zoom(1)),
                Key::Minus => Some(Action::Zoom(-1)),
                Key::Num0 => Some(Action::Zoom(0)),
                Key::Space => Some(Action::Complete),
                _ => None,
            };
        }
        if !term && key == Key::F3 {
            return Some(if m.shift { Action::FindPrev } else { Action::FindNext });
        }
        None
    }

    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        let modal = self.dialog.is_some() || self.menu.is_some();
        if !modal && self.doc().is_some_and(|d| d.format.is_some())
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.docs[self.active].format = None;
            self.pending_run = None;
            self.pending_exit = None;
            self.say("Formato cancelado. No se ha escrito el archivo.", false);
            return;
        }
        let term = self.focus == Focus::Terminal && self.term_open && self.own_keys;
        let note = !term && self.doc().is_some_and(|d| d.note.is_some());
        // Grabando un atajo en Ajustes: la combinación es para eso.
        if !matches!(self.dialog, Some(crate::dialogs::Dialog::Settings)) {
            self.key_capture = None;
        }
        if let Some(name) = self.key_capture {
            let mut got = None;
            ctx.input_mut(|i| {
                i.events.retain(|ev| match ev {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        got.get_or_insert((*key, *modifiers));
                        false
                    }
                    egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => false,
                    _ => true,
                })
            });
            let Some((key, m)) = got else { return };
            let default = crate::keys::COMMANDS.iter().find(|c| c.name == name).map(|c| c.keys).unwrap_or("");
            let plain = !(m.ctrl || m.command || m.alt);
            match key {
                Key::Escape => {}
                Key::Backspace | Key::Delete if plain => {
                    self.settings.keys.insert(name.to_string(), String::new());
                    self.settings.save();
                }
                _ => match crate::keys::combo(key, m) {
                    Some(c) => {
                        if c == default {
                            self.settings.keys.remove(name);
                        } else {
                            self.settings.keys.insert(name.to_string(), c);
                        }
                        self.settings.save();
                    }
                    // Una letra sola no vale: se sigue esperando.
                    None => return,
                },
            }
            self.key_capture = None;
            return;
        }
        let files = matches!(self.dialog, Some(crate::dialogs::Dialog::File(_)));
        let mut acts = Vec::new();
        let mut alt_hit = false;
        ctx.input_mut(|i| {
            i.events.retain(|ev| {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                    // Crear y renombrar carpetas, en el diálogo de ficheros.
                    if files && crate::filedialog::own_key(*key, *modifiers) {
                        return true;
                    }
                    // Los atajos cambiados mandan.
                    if let Some(c) = crate::keys::combo(*key, *modifiers) {
                        match crate::keys::lookup(&c, term) {
                            Some(Some(a)) => {
                                if !modal {
                                    acts.push(a);
                                }
                                if modifiers.alt && !(modifiers.ctrl || modifiers.command) {
                                    alt_hit = true;
                                }
                                return false;
                            }
                            Some(None) => return true,
                            None => {}
                        }
                    }
                    if let Some(a) = Self::shortcut(*key, *modifiers, term, note) {
                        if !modal || matches!(a, Action::ToggleFullscreen) {
                            acts.push(a);
                        }
                        if modifiers.alt && !(modifiers.ctrl || modifiers.command) {
                            alt_hit = true;
                        }
                        return false;
                    }
                }
                true
            });
            // Alt+letra también llega como texto («k»): no es para escribirlo.
            if alt_hit {
                i.events.retain(|ev| !matches!(ev, egui::Event::Text(t) if t.chars().count() == 1));
            }
        });
        // Ctrl+Tab cambia de pestaña (los Tab los aparta raw_input_hook).
        self.tabs.retain(|m| {
            if m.ctrl {
                acts.push(if m.shift { Action::PrevTab } else { Action::NextTab });
                false
            } else {
                true
            }
        });
        for a in acts {
            let a = match a {
                Action::CloseTab(usize::MAX) => Action::CloseTab(self.active),
                a => a,
            };
            self.run(a, ctx);
        }
        // Ctrl+rueda: el tamaño de la letra. En un visor (también el de al
        // lado, con el ratón encima) o en una nota, el pellizco y Ctrl+rueda son suyos.
        let z = ctx.input(|i| i.zoom_delta());
        let viewing = self.doc().is_some_and(|d| d.is_media() || d.preview.is_some() || d.note.is_some()) || self.split.over;
        if (z - 1.0).abs() > 0.001 && !modal {
            if !viewing {
                // A pasos de un punto, como el pellizco y Ctrl++ / Ctrl+-.
                self.zoom_acc += z.ln();
                let n = crate::preview::steps_of(&mut self.zoom_acc);
                if n != 0 {
                    self.settings.font_size = (self.settings.font_size + n as f32).clamp(8.0, 40.0);
                    self.settings_dirty = true;
                }
            }
        } else if self.settings_dirty {
            self.settings.font_size = (self.settings.font_size * 2.0).round() / 2.0;
            self.settings_dirty = false;
            self.settings.save();
        }
    }

    /// Cerrar la ventana con cambios sin guardar pregunta antes; y el título.
    pub fn window_state(&mut self, ctx: &egui::Context) {
        let closing = ctx.input(|i| i.viewport().close_requested()) && !self.quitting;
        if closing {
            // Las notas se guardan solas, también al cerrar desde el gestor de ventanas.
            for i in 0..self.docs.len() {
                self.save_note_doc(i);
            }
        }
        if closing && !self.others.is_empty() {
            // Hay más ventanas: se cierra solo esta, y eso lo hace el conjunto
            // (la primera no puede cerrarse sin acabar el programa).
            if !self.secondary {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            self.run(Action::CloseWindow, ctx);
        } else if closing && !self.docs.iter().any(Doc::needs_explicit_save) && self.save_session(true) {
            self.session_release();
            self.quitting = true;
        } else if closing && self.docs.iter().any(|d| d.dirty()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.run(Action::Quit, ctx);
        }
        let title = match self.doc() {
            Some(d) => format!("{}{} — {APP_NAME}", if d.dirty() { "● " } else { "" }, d.name),
            None => APP_NAME.to_string(),
        };
        if title != self.title {
            self.title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
    }
}

pub fn release_focus(ctx: &egui::Context) {
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

fn kind_name(kind: u64) -> &'static str {
    match kind {
        2 => "método",
        3 => "función",
        4 => "constructor",
        5 => "campo",
        6 => "variable",
        7 => "clase",
        8 => "interfaz",
        9 => "módulo",
        10 => "propiedad",
        13 => "enum",
        14 => "palabra clave",
        15 => "plantilla",
        20 => "valor",
        21 => "constante",
        22 => "struct",
        _ => "",
    }
}
