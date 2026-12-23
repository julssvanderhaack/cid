//! La aplicación: los ficheros abiertos, la carpeta del proyecto, la barra
//! lateral, la terminal y lo que hace cada orden. El dibujo de la ventana
//! está en chrome.rs y el de menús y diálogos en dialogs.rs.

use crate::i18n::tr;
use crate::complete::{self, Item, Popup};
use crate::dialogs::{Dialog, FileMode, Menu, PromptKind};
use crate::doc::Doc;
use crate::explorer::Explorer;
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

pub const APP_NAME: &str = "Cid Text Editor";
/// La fecha de esta versión (la 0.6).
pub const RELEASE_DATE: &str = "23 de diciembre de 2026";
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

#[derive(Clone, Debug)]
pub enum Action {
    NewFile,
    /// Plantillas… (menú de Cid).
    Templates,
    OpenFileDialog,
    OpenFolderDialog,
    OpenPath(PathBuf),
    OpenFolder(PathBuf),
    Save,
    SaveAs,
    SaveAsPath(u64, PathBuf, bool),
    SaveAll,
    Reload,
    LocalHistory,
    HistoryPick(PathBuf),
    HistoryCompare(PathBuf),
    HistoryRestore(PathBuf),
    CloseTab(usize),
    /// Por el id del fichero, no por su sitio: mientras se pregunta, otra
    /// pestaña puede cerrarse o moverse y el sitio sería el de otro.
    ForceClose(u64),
    SaveAndClose(u64),
    CloseOthers(usize),
    /// Lo de dentro, con el sitio que tenga ahora la pestaña de ese id (los
    /// menús de una pestaña: mientras están abiertos las pestañas pueden
    /// cerrarse o moverse, y el sitio de entonces sería el de otra).
    ForTab(u64, Box<Action>),
    NextTab,
    PrevTab,
    Settings,
    About,
    ToggleSidebar,
    ShowSide(SideTab),
    ToggleTerminal,
    ToggleFullscreen,
    Find,
    Replace,
    FindNext,
    FindPrev,
    GotoLine,
    Zoom(i32),
    /// En un PDF: dos páginas una al lado de la otra, y ver la página entera.
    PdfTwoPages,
    PdfFitPage,
    /// En un PDF: leer a pantalla completa (dos páginas, sin nada más), o salir.
    PdfReadMode,
    /// La imagen de la firma, elegida para ponerla en el PDF.
    PdfSignature(PathBuf),
    /// Elegir la imagen de la firma (el diálogo de ficheros).
    PdfPickSignature,
    /// Las herramientas de PDF (anotar, páginas, firmar con certificado…).
    Pdf(crate::pdftools::PdfCmd),
    PdfFiles(crate::pdftools::PdfPick, Vec<PathBuf>),
    PdfSaveTo(crate::pdftools::PdfSave, PathBuf),
    Complete,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    PickLanguage,
    SetLanguage(usize),
    SetTheme(String),
    ExNewFile(PathBuf),
    ExNewFolder(PathBuf),
    ExRename(PathBuf),
    ExDelete(PathBuf),
    ExDeleteNow(PathBuf),
    /// Copiar o cortar un fichero o una carpeta del explorador.
    ExCopy(PathBuf),
    ExCut(PathBuf),
    /// Pegar lo copiado o cortado dentro de esa carpeta.
    ExPaste(PathBuf),
    /// Abrir su carpeta en el explorador de archivos del sistema.
    Reveal(PathBuf),
    CopyText(String),
    /// Seleccionar todo en un visor.
    ViewSelectAll(crate::viewsel::Target),
    /// La imagen del visor, al portapapeles.
    CopyImage(PathBuf),
    Quit,
    ForceQuit,
    SaveAllAndQuit,
    ClearRecent,
    Activate(usize),
    TogglePreview,
    ToggleWrap,
    /// Encender o apagar las sugerencias de la IA al escribir código.
    ToggleAiSuggest,
    /// Encender o apagar algo del menú «Mostrar» (y si viene del menú, que
    /// vuelva a abrirse para seguir).
    ToggleShow(crate::show::Show, bool),
    /// Fusionar a tres bandas los conflictos del fichero.
    Merge,
    /// Las disposiciones con nombre.
    LayoutApply(usize),
    LayoutSave,
    LayoutDelete(usize),
    /// La jerarquía de llamadas: true, quién llama; false, a quién llama.
    CallHierarchy(bool),
    /// La línea de tiempo del fichero.
    Timeline,
    TimelineCommit(String),
    TimelineCompare(String),
    TimelineRestore(String),
    /// Los resultados de Buscar en el proyecto, en una pestaña.
    SearchTab,
    /// El explorador de procesos.
    Procs,
    /// Ampliar (true) o reducir la selección.
    ExpandSel(bool),
    ToggleHidden,
    /// El orden del explorador (por nombre, fecha o tipo).
    SetExplorerSort(crate::explorer::SortBy),
    ToggleExplorerSortReverse,
    /// Qué información se ve en cada fila del explorador.
    SetExplorerInfo(crate::explorer::ExplorerInfo),
    /// Vuelve a leer las carpetas del explorador (lo cambiado desde fuera).
    RefreshExplorer,
    InsertSnippet(String),
    GotoLineN(usize),
    /// En la nota abierta, ir a ese bloque (un título, desde Navegar).
    NoteGoto(usize),
    OpenLink(String),
    /// Un enlace de la conversación con el agente (ver `links.rs`).
    OpenAgentLink(String),
    /// Confiar (o no) en la carpeta del proyecto.
    TrustFolder(bool),
    SetFont(bool, String),
    PickFont(bool),
    Goto(crate::code::Goto),
    OpenAt(PathBuf, usize, usize),
    RenameSymbol,
    CodeActions,
    RunCodeAction(usize),
    ShowProblems,
    Tool(crate::tools::Tool),
    Stats,
    FindInProject,
    ToggleSplit,
    SplitWith(usize),
    SplitPreview,
    EditSnippets,
    SetLang(String),
    QuickOpen,
    Palette,
    Fold(bool),
    FoldAll(bool),
    ToggleBookmark,
    NextBookmark(bool),
    ClearBookmarks,
    MacroRecord,
    MacroPlay,
    Tasks,
    RunTask(String, String),
    RerunTask,
    AskTask,
    StopTask,
    NewTerminal,
    KeepMine(u64),
    CompareDisk(u64),
    ReloadDoc(u64),
    SetEol(bool),
    SetEncoding(u8),
    ReopenLatin1,
    HexView,
    EncodingMenu(Pos2),
    ToggleAgent,
    AgentUsage(Pos2),
    PickAgentModel,
    SetAgentModel(String),
    SetAgentMode(String),
    SetAgentEffort(String),
    /// Exportar la conversación: a una nota (true) o a Markdown.
    AgentExport(bool),
    AgentSessionDiff,
    /// Elegir el agente de la barra; pasar a uno («» Claude); abrir agentes.json.
    PickAgent,
    SetAgent(String),
    OpenAgentsFile,
    RemoteMenu,
    RemoteConnect(usize),
    RemoteConnectHost(String),
    RemoteConnectWith(crate::remote::RemoteConn),
    RemoteBrowse(crate::remote::RemoteConn, String),
    RemoteOpen(crate::remote::RemoteConn, String),
    RemoteTerminal(crate::remote::RemoteConn, String),
    RemoteSettings,
    CloseDialog,
    SpellReplace(usize, usize, String),
    SpellAdd(String),
    Export(crate::print::Export),
    /// Exportar a ese fichero (elegido en la ventanita).
    ExportTo(crate::print::Export, PathBuf),
    AskDebug,
    RunFile(crate::run::RunKind),
    RunInTerminal(String, std::path::PathBuf),
    DebugStart(String),
    /// Ejecutar la prueba de esa línea (o la del cursor) / las del fichero.
    RunTest(Option<usize>),
    RunFileTests,
    /// El panel Pruebas: todas, las que fallaron, las de un fichero o una.
    RunAllTests,
    RunFailedTests,
    /// Pasar las pruebas midiendo la cobertura (con la herramienta n, o
    /// preguntando si hay varias), mostrarla u ocultarla, y el nivel de gnatcov.
    RunCoverage(Option<usize>),
    /// Instalar la herramienta de cobertura que falta, y medir.
    ToggleCoverage,
    /// El informe de cobertura en HTML, en el navegador.
    OpenCoverageHtml,
    SetCoverageLevel(String),
    RunTestIn(PathBuf, Option<String>),
    RescanTests,
    NewTests,
    ToggleTestFile(PathBuf),
    /// El historial de lo copiado / pegar uno de él.
    PasteHistory,
    /// Una tarea de una nota, desde la agenda: marcar o desmarcar.
    ToggleNoteTask(PathBuf, usize),
    /// Ver ese día en la agenda.
    AgendaDay(String),
    PasteClip(String),
    /// Depurar con esta configuración (de launch.json), quizá tras una tarea.
    DebugWith(Box<crate::debug::DebugCfg>, Option<String>),
    DebugStop,
    DebugCmd(&'static str),
    ToggleBreakpoint(Option<usize>),
    KeyF5(bool),
    NewNote,
    AskEvent(String),
    EventNote(u64),
    DeleteEvent(u64),
    ToggleEvent(u64),
    EditEvent(u64),
    DayNote(String),
    OpenNote(PathBuf),
    DeleteNote(PathBuf),
    KeyF11(bool),
    FormatDoc,
    Git(crate::git::GitOp),
    Compare,
    CompareWith(crate::diff::Compare),
    PickCompare(crate::diff::Side),
    NoteCmd(crate::rich::Cmd),
    NewNoteFolder(PathBuf),
    /// Elegir ficheros que importar a esa carpeta de notas, e importarlos.
    AskImportNotes(PathBuf),
    ImportNotes(Vec<PathBuf>),
    RenameNoteFolder(PathBuf),
    DeleteNoteFolder(PathBuf),
    MoveNote(PathBuf, PathBuf),
    NewNoteIn(PathBuf),
    CompareSides(crate::diff::Side, crate::diff::Side),
    SavePatch(String),
    /// Preguntar a Claude por lo elegido en el editor.
    AgentAsk(crate::agent::AiAsk),
    /// El mensaje del commit, con la IA (true: el de enmendar).
    AiCommitMessage(bool),
    /// Lo que ha fallado en la Salida, una prueba o la terminal (explicar o arreglar).
    AiFixOutput,
    AiFixTest(PathBuf, String),
    AiTerminal(bool),
    /// Editar lo elegido con la IA, aquí mismo.
    AiInline,
    /// Revisar los cambios que van al commit, y qué hacer con una nota.
    AiReview,
    NewProject,
    /// Lo de la tarjeta del turno, desde la paleta.
    RunProject,
    ShotProgram,
    AiNote(crate::aireview::NoteAct),
    /// Conservar, deshacer o recorrer lo que ha cambiado el agente.
    AiMark(crate::aimarks::MarkAct),
    TermCopy,
    TermPaste,
    /// Deshacer lo que Claude cambió desde ese mensaje de la conversación.
    AgentRewind(usize),
    /// La pestaña de los cambios del agente, en ese fichero.
    AgentShowChange(PathBuf),
    /// Añadir un fichero a la conversación con Claude.
    AgentAttach(PathBuf),
    /// En la revisión de un cambio de Claude se ha decidido algo.
    ReviewDecided,
    /// Otra ventana de Cid, con la misma carpeta.
    NewWindow,
    /// Lleva la pestaña a otra ventana (la del número) o a una nueva.
    MoveTab(usize, Option<u64>),
    CloseWindow,
    ForceCloseWindow,
    SaveAllAndCloseWindow,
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
    /// El aviso es de un trabajo largo que ha acabado bien (se ve más rato, en verde).
    pub note_done: bool,
    pub note_at: Option<std::time::Instant>,
    pub actions: Vec<Action>,
    pub tabs: Vec<Modifiers>, // los Tab que egui no debe usar para cambiar de foco
    pub own_keys: bool,       // el teclado es del editor o de la terminal
    visuals_for: String,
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
    #[allow(clippy::type_complexity)]
    pub shot_rx: Option<std::sync::mpsc::Receiver<Result<Vec<u8>, String>>>,
    pub idea: crate::idea::Idea,
    pub memo: Option<String>,
    /// Dónde se abrió el menú «Mostrar» (para volver a abrirlo al cambiar algo).
    pub show_at: Option<egui::Pos2>,
    pub macro_last: Vec<egui::Event>,
    pub gitline: crate::gitline::GitLine,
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
    /// Dónde se ve un PDF (su desplazamiento lleva su propia inercia).
    pub momentum_skip: Option<Rect>,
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
            note_done: false,
            note_at: None,
            actions: vec![],
            tabs: vec![],
            own_keys: true,
            visuals_for: String::new(),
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
            inline: None,
            marks: Default::default(),
            ai_review: Default::default(),
            points: Default::default(),
            ai_rows: Default::default(),
            turn: None,
            runner: Default::default(),
            shot: None,
            shot_rx: None,
            idea: Default::default(),
            memo: None,
            show_at: None,
            macro_last: Vec::new(),
            gitline: Default::default(),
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
            session_owner: None,
            guests: Vec::new(),
            trust: None,
            pending_exit: None,
            compare_pending: None,
            psearch: Default::default(),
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
            momentum_skip: None,
            pending_drop: None,
            settings_seen: Settings::saves(),
        };
        app.start_index();
        if !secondary {
            app.restore_session();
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

    /// Si un fichero o una carpeta abiertos se han movido, que la pestaña siga
    /// ese mismo fichero en su sitio nuevo.
    /// Cambia el nombre de un fichero o una carpeta, sin pisar nada, y pone al
    /// día lo que lo usa: los documentos abiertos, el índice y el explorador.
    pub fn rename_path(&mut self, old: &Path, new: &Path) -> Result<(), String> {
        let used = crate::sys::canon(&self.root).starts_with(old) || crate::notes::dir().starts_with(old);
        if used {
            return Err("Cid está usando esa carpeta (es la del proyecto o la de las notas, o las contiene)".into());
        }
        // En Windows, cambiar solo mayúsculas encuentra el mismo fichero.
        let same = cfg!(windows) && old.to_string_lossy().to_lowercase() == new.to_string_lossy().to_lowercase();
        if new.symlink_metadata().is_ok() && !same {
            return Err(format!("Ya existe {}", new.display()));
        }
        std::fs::rename(old, new).map_err(|e| format!("No se pudo renombrar: {e}"))?;
        self.index_changed(old);
        self.index_changed(new);
        self.retarget_open_docs(old, new);
        self.explorer.refresh();
        self.psearch.rerun = true;
        Ok(())
    }

    fn retarget_open_docs(&mut self, old: &Path, new: &Path) {
        let syn = &self.syn;
        for d in self.docs.iter_mut() {
            if let Some(p) = d.path.clone() {
                if let Ok(rest) = p.strip_prefix(old) {
                    let np = if rest.as_os_str().is_empty() { new.to_path_buf() } else { new.join(rest) };
                    if let Some(nv) = d.note.as_mut() {
                        nv.path = np.clone();
                    }
                    d.set_path(np, syn);
                }
            }
        }
    }

    /// Pegar en `dest` lo copiado o cortado en el explorador. Al copiar, si el
    /// nombre ya está, se pone «(copia)»; al cortar, no se pisa nada.
    fn paste_files(&mut self, dest: &Path) {
        let Some(clip) = self.file_clip.clone() else {
            self.say("No hay nada que pegar", false);
            return;
        };
        if !dest.is_dir() {
            self.say(format!("No existe la carpeta {}", dest.display()), true);
            return;
        }
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut done = 0usize;
        let mut error: Option<String> = None;
        for src in &clip.paths {
            if !src.exists() {
                error = Some(format!("No existe {}", src.display()));
                break;
            }
            let is_dir = src.is_dir();
            if is_dir && dest.starts_with(src) {
                error = Some(if clip.cut { "No se puede mover una carpeta dentro de sí misma".into() } else { "No se puede copiar una carpeta dentro de sí misma".into() });
                break;
            }
            if clip.cut && src.parent() == Some(dest) {
                done += 1;
                continue;
            }
            let Some(name) = src.file_name() else {
                error = Some(format!("No se pudo copiar: {}", src.display()));
                break;
            };
            let base = dest.join(name);
            if clip.cut {
                if base.exists() {
                    error = Some(format!("Ya existe {}", base.display()));
                    break;
                }
                if let Err(e) = crate::fsutil::move_path(src, &base) {
                    error = Some(format!("No se pudo mover: {e}"));
                    break;
                }
                self.index_changed(src);
                self.index_changed(&base);
                moved.push((src.clone(), base));
            } else {
                let dst = crate::fsutil::unique_copy_dest(&base, is_dir);
                if let Err(e) = crate::fsutil::copy_path(src, &dst) {
                    let _ = crate::fsutil::remove_path(&dst);
                    error = Some(format!("No se pudo copiar: {e}"));
                    break;
                }
                self.index_changed(&dst);
            }
            done += 1;
        }
        for (old, new) in &moved {
            self.retarget_open_docs(old, new);
        }
        if done > 0 {
            self.explorer.refresh();
            if dest.starts_with(&self.root) {
                self.explorer.expanded.insert(dest.to_path_buf());
            }
            self.psearch.rerun = true;
        }
        if let Some(err) = error {
            self.say(err, true);
        } else if clip.cut {
            self.file_clip = None;
            self.say(format!("Movido a {}", dest.display()), false);
        } else {
            self.say(format!("Pegado en {}", dest.display()), false);
        }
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

    pub fn new_doc(&mut self) {
        self.untitled += 1;
        let doc = Doc::untitled(self.next_id, self.untitled, &self.syn);
        self.next_id += 1;
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        self.focus = Focus::Editor;
        self.popup = None;
    }

    pub fn open_path(&mut self, path: &Path) {
        let path = crate::sys::canon(path);
        if let Some((name, text)) = self.compare_pending.take() {
            // Se había pedido un fichero con el que comparar, no abrirlo.
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let other = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.open_diff(&name, &text, &other, &String::from_utf8_lossy(&bytes));
                }
                Err(e) => self.say(format!("No se pudo leer {}: {e}", path.display()), true),
            }
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(&path)) {
            self.active = i;
        } else {
            let opened = if crate::media::is_image(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.image = Some(Box::new(crate::media::ImageView::open(&path, &self.ctx)));
                Ok(doc)
            } else if crate::sheet::is_sheet(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.sheet = Some(Box::new(crate::sheet::SheetView::open(&path, &self.ctx)));
                Ok(doc)
            } else if crate::media::is_pdf(&path) {
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                doc.pdf = Some(Box::new(crate::media::PdfView::open(&path)));
                Ok(doc)
            } else if crate::notes::is_note(&path) {
                // Una página de las notas: con formato.
                let mut doc = Doc::media(self.next_id, &path, &self.syn);
                let nv = crate::rich::NoteView::open(&path);
                doc.name = nv.title();
                doc.note = Some(Box::new(nv));
                Ok(doc)
            } else {
                Doc::open(self.next_id, &path, &self.syn).map(|mut d| {
                    // Un Word se ve con el tamaño de las vistas previas.
                    if d.office {
                        d.preview = d.preview.take().map(|pv| Box::new(pv.with_zoom(self.settings.preview_zoom)));
                        // Y en páginas, en cuanto estén.
                        d.pages_rx = Some(crate::office::start_pages(&path, &self.ctx));
                    }
                    d
                })
            };
            match opened {
                Ok(mut doc) => {
                    self.next_id += 1;
                    let big = doc.big();
                    let note = doc.enc_note.take();
                    // Una pestaña «sin título» vacía y sin tocar deja su sitio.
                    let replace = self.docs.len() == 1
                        && self.docs[0].path.is_none()
                        && self.docs[0].buf.len_chars() == 0
                        && !self.docs[0].buf.dirty();
                    if replace {
                        self.docs[0] = doc;
                        self.active = 0;
                    } else {
                        self.docs.push(doc);
                        self.active = self.docs.len() - 1;
                    }
                    Settings::add_recent(&mut self.settings.recent_files, &path.to_string_lossy());
                    self.settings.save();
                    // (al final: antes, el «» de abajo borraba el aviso)
                    match (note, big) {
                        (Some(note), _) => self.say(note, true),
                        (None, true) => self.say(crate::chrome::BIG_NOTE, false),
                        _ => self.say("", false),
                    }
                }
                Err(e) if e.contains("bytes nulos") => {
                    // Un fichero binario: en hexadecimal.
                    self.open_hex(&path);
                    return;
                }
                Err(e) => {
                    self.say(format!("No se pudo abrir {}: {e}", path.display()), true);
                    return;
                }
            }
        }
        self.explorer.reveal(&path);
        self.focus = Focus::Editor;
        self.popup = None;
    }

    pub fn open_folder(&mut self, dir: &Path) {
        let dir = crate::sys::canon(dir);
        if !dir.is_dir() {
            self.say(format!("No es una carpeta: {}", dir.display()), true);
            return;
        }
        // La sesión de la carpeta que se deja, antes de cambiar de raíz.
        self.save_session(true);
        self.session_release();
        self.explorer.set_root(dir.clone());
        self.pending_run = None;
        self.pending_exit = None;
        self.root = dir.clone();
        self.terms.clear(); // la próxima terminal se abre en la carpeta nueva
        self.term_cur = 0;
        self.term_open = false;
        self.lsps.clear();
        self.lsp_failed.clear();
        self.trust = None;
        self.code = Default::default();
        Settings::add_recent(&mut self.settings.recent_folders, &dir.to_string_lossy());
        self.settings.last_root = dir.to_string_lossy().into_owned();
        self.settings.sidebar = true;
        self.side = SideTab::Explorer;
        self.settings.save();
        self.start_index();
        self.git_op(crate::git::GitOp::Refresh);
    }

    pub fn save_for_command(&mut self, i: usize) -> bool {
        self.save_doc(i, true, false)
    }

    pub fn save_doc_pub(&mut self, i: usize) -> bool {
        // Autoguardado y operaciones que necesitan el archivo en disco ya.
        self.save_doc(i, false, false)
    }

    fn save_doc(&mut self, i: usize, format: bool, close: bool) -> bool {
        let Some(doc) = self.docs.get(i) else { return false };
        if doc.note.is_some() {
            let saved = self.save_note_doc(i);
            if saved && close {
                self.close_doc(i);
            }
            return saved;
        }
        if doc.temp || doc.office || (doc.is_media() && !doc.pdf.as_ref().is_some_and(|p| p.editable)) {
            if close && !doc.dirty() {
                self.close_doc(i);
            }
            return true;
        }
        if format && doc.format.as_ref().is_some_and(|job| job.save && job.current(doc, &self.root)) {
            if let Some(job) = &mut self.docs[i].format {
                job.close |= close;
            }
            return false;
        }
        let Some(path) = doc.path.clone() else {
            self.active = i;
            self.open_file_dialog(FileMode::SaveAs { doc: doc.id, close });
            return false;
        };
        self.request_save(i, path, format, false, close)
    }

    fn request_save(&mut self, i: usize, path: PathBuf, format: bool, save_as: bool, close: bool) -> bool {
        let Some(doc) = self.docs.get_mut(i) else { return false };
        if !doc.is_media() && !doc.temp && !doc.office {
            doc.format = None;
            if self.settings.trim_on_save && !doc.big() {
                doc.trim_trailing();
            }
            if format && self.settings.format_on_save && self.begin_format(i, &path, true, save_as, close) {
                return false;
            }
        }
        self.commit_save(i, path, save_as, close)
    }

    pub(crate) fn commit_save(&mut self, i: usize, path: PathBuf, save_as: bool, close: bool) -> bool {
        if !self.save_doc_to(i, path.clone()) {
            return false;
        }
        if save_as {
            Settings::add_recent(&mut self.settings.recent_files, &path.to_string_lossy());
            if !cfg!(test) {
                self.settings.save();
            }
            self.explorer.reveal(&path);
        }
        if close {
            if let Some(upload) = &mut self.docs[i].upload {
                upload.close_after = true;
            } else if !self.docs[i].dirty() {
                self.close_doc(i);
            }
        }
        true
    }

    fn save_doc_to(&mut self, i: usize, path: PathBuf) -> bool {
        let Some(doc) = self.docs.get_mut(i) else { return false };
        let changed_path = doc.path.as_ref() != Some(&path);
        let text = !doc.is_media();
        let result = if let Some(note) = doc.note.as_mut() {
            let result = note.save_to(&path).map_err(|e| e.to_string());
            if result.is_ok() {
                self.notes.last_scan = None;
            }
            result
        } else if let Some(pdf) = doc.pdf.as_mut().filter(|p| p.editable && !doc.office) {
            if !changed_path && !pdf.dirty() && doc.remote.is_none() {
                return true;
            }
            if path == pdf.file && !pdf.dirty() {
                Ok(())
            } else {
                pdf.save_to(&path)
            }
        } else if !text || doc.office || doc.temp {
            Err("Este documento es de solo lectura".into())
        } else {
            doc.save_to(&path)
        };
        if let Err(e) = result {
            self.say(format!("No se pudo guardar: {e}"), true);
            return false;
        }
        let doc = &mut self.docs[i];
        if changed_path {
            if let Some(old) = &doc.path {
                for l in self.lsps.values_mut() {
                    l.close(old);
                }
            }
            doc.set_path(path.clone(), &self.syn);
            doc.remote = None;
            doc.upload = None;
        }
        if !text {
            doc.mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        } else if self.settings.local_history {
            crate::history::record(&path, doc.buf.rope());
        }
        let remote = doc.remote.is_some();
        match doc.enc_note.take() {
            Some(note) => self.say(note, true),
            None => self.say(format!("Guardado en {}", crate::chrome::short_path(&path.to_string_lossy())), false),
        }
        if remote {
            self.remote_upload(i);
        }
        self.explorer.refresh();
        self.index_changed(&path);
        true
    }

    pub fn close_doc_pub(&mut self, i: usize) {
        self.close_doc(i);
    }

    fn close_doc(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if !self.save_note_doc(i) {
            return;
        }
        self.remove_doc(i);
    }

    fn remove_doc(&mut self, i: usize) {
        let doc = self.docs.remove(i);
        if let Some(p) = &doc.path {
            for l in self.lsps.values_mut() {
                l.close(p);
            }
        }
        if self.active > i || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.popup = None;
    }

    // ---- varias ventanas ----

    /// Cómo se llama esta ventana en los menús de las demás.
    pub fn window_label(&self) -> String {
        let folder = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
        match self.doc() {
            Some(d) if self.docs.len() > 1 => format!("{} (+{}) — {folder}", d.name, self.docs.len() - 1),
            Some(d) => format!("{} — {folder}", d.name),
            None => folder,
        }
    }

    /// La ventana ha cambiado de sitio (pasa a ser la principal): el título
    /// hay que volver a ponérselo a la ventana del sistema.
    pub fn rehome(&mut self) {
        self.secondary = false;
        self.title.clear();
        self.session_saved.clear();
    }

    /// Saca un fichero de esta ventana, tal como está, para llevarlo a otra.
    pub fn take_doc(&mut self, id: u64) -> Option<Doc> {
        let i = self.docs.iter().position(|d| d.id == id)?;
        self.save_note_doc(i);
        let doc = self.docs.remove(i);
        if let Some(p) = &doc.path {
            for l in self.lsps.values_mut() {
                l.close(p);
            }
        }
        if self.active > i || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.tab_drag == Some(id) {
            self.tab_drag = None;
        }
        self.popup = None;
        Some(doc)
    }

    /// Recibe un fichero que viene de otra ventana, con su texto, sus cambios
    /// sin guardar y su historial de deshacer.
    pub fn adopt_doc(&mut self, mut doc: Doc) {
        doc.id = self.next_id;
        self.next_id += 1;
        doc.hot.clear();
        doc.reveal = true;
        self.focus = Focus::Editor;
        self.popup = None;
        // Si ya estaba abierto aquí, no se repite (salvo que los dos tengan cambios).
        let same = doc.path.as_ref().and_then(|p| self.docs.iter().position(|d| d.path.as_ref() == Some(p)));
        if let Some(i) = same {
            let (mine, theirs) = (self.docs[i].dirty(), doc.dirty());
            if !(mine && theirs) {
                if theirs {
                    self.docs[i] = doc;
                }
                self.active = i;
                return;
            }
        }
        // Una pestaña «sin título» vacía y sin tocar deja su sitio.
        let replace = self.docs.len() == 1 && self.docs[0].path.is_none() && self.docs[0].buf.len_chars() == 0 && !self.docs[0].buf.dirty();
        if replace {
            self.docs[0] = doc;
            self.active = 0;
        } else {
            self.docs.push(doc);
            self.active = self.docs.len() - 1;
        }
    }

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
            let dropped: Vec<PathBuf> = i.raw.dropped_files.iter().filter_map(|f| Some(f.path().to_path_buf())).collect();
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

    pub fn open_file_dialog(&mut self, mode: FileMode) {
        let (dir, name) = match (&mode, self.doc()) {
            (FileMode::SaveAs { .. }, Some(d)) => (
                d.path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_else(|| self.root.clone()),
                d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            ),
            (FileMode::OpenFolder, _) => (self.root.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.root.clone()), String::new()),
            _ => (
                self.doc()
                    .and_then(|d| d.path.as_ref())
                    .and_then(|p| p.parent().map(|x| x.to_path_buf()))
                    .unwrap_or_else(|| self.root.clone()),
                String::new(),
            ),
        };
        self.dialog = Some(Dialog::file(mode, dir, name));
    }

    // ---- las órdenes ----

    pub fn finish_pending_exit(&mut self, ctx: &egui::Context) {
        if self.pending_exit.is_none() || self.docs.iter().any(|d| d.format.is_some() || d.upload.is_some()) {
            return;
        }
        if let Some(action) = self.pending_exit.take() {
            if self.docs.iter().any(Doc::dirty) {
                if !self.note_bad {
                    self.say("Quedan cambios sin guardar", true);
                }
            } else {
                self.run(action, ctx);
            }
        }
    }

    pub fn run(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewFile => self.new_doc(),
            Action::Templates => self.open_gallery(),
            Action::Procs => self.open_procs(),
            Action::Merge => self.open_merge(),
            Action::LayoutApply(i) => self.apply_layout(i),
            Action::LayoutDelete(i) => self.delete_layout(i),
            Action::LayoutSave => self.dialog = Some(Dialog::prompt("Nombre de la disposición", String::new(), PromptKind::Layout)),
            Action::CallHierarchy(incoming) => self.call_hierarchy(incoming),
            Action::SearchTab => self.search_to_tab(),
            Action::OpenFileDialog => self.open_file_dialog(FileMode::OpenFile),
            Action::OpenFolderDialog => self.open_file_dialog(FileMode::OpenFolder),
            Action::OpenPath(p) => self.open_path(&p),
            Action::ToggleShow(sh, from_menu) => {
                use crate::show::Show;
                match sh {
                    Show::Wrap => self.actions.push(Action::ToggleWrap),
                    Show::Ai => self.actions.push(Action::ToggleAiSuggest),
                    _ => {
                        sh.flip(&mut self.settings);
                        if matches!(sh, Show::Words | Show::Snippets) {
                            self.popup = None;
                        }
                        self.settings.save();
                    }
                }
                if from_menu {
                    if let Some(at) = self.show_at {
                        self.menu = Some(self.show_menu(at));
                    }
                }
            }
            Action::ToggleAiSuggest => {
                self.settings.ai_suggest = !self.settings.ai_suggest;
                self.ai.clear();
                self.ai.error = None;
                self.settings.save();
            }
            Action::OpenFolder(p) => self.open_folder(&p),
            Action::Save => {
                self.save_doc(self.active, true, false);
            }
            Action::SaveAs => {
                if let Some(d) = self.doc() {
                    self.open_file_dialog(FileMode::SaveAs { doc: d.id, close: false })
                }
            }
            Action::SaveAsPath(id, p, close) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.request_save(i, p, true, true, close);
                }
            }
            Action::SaveAll => {
                for i in 0..self.docs.len() {
                    let d = &self.docs[i];
                    if d.dirty() && d.path.is_some() && (d.upload.is_none() || d.buf.dirty() || d.pdf.as_ref().is_some_and(|p| p.dirty())) {
                        self.save_doc(i, true, false);
                    }
                }
            }
            Action::LocalHistory => self.local_history(),
            Action::Timeline => self.timeline(),
            Action::TimelineCommit(h) => self.timeline_commit(h),
            Action::TimelineCompare(h) => self.timeline_compare(&h),
            Action::TimelineRestore(h) => self.timeline_restore(&h),
            Action::HistoryPick(p) => self.history_pick(p),
            Action::HistoryCompare(p) => self.history_compare(&p),
            Action::HistoryRestore(p) => self.history_restore(&p),
            Action::Reload => {
                let syn = &self.syn;
                let ctx2 = self.ctx.clone();
                if let Some(doc) = self.docs.get_mut(self.active) {
                    if let Some(p) = doc.path.clone() {
                        if doc.image.is_some() {
                            doc.image = Some(Box::new(crate::media::ImageView::open(&p, &ctx2)));
                        } else if doc.pdf.is_some() {
                            let scroll = doc.pdf.as_ref().map(|v| (v.scroll, v.zoom)).unwrap_or((0.0, 1.0));
                            let mut v = crate::media::PdfView::open(&p);
                            (v.scroll, v.zoom) = scroll;
                            doc.pdf = Some(Box::new(v));
                        } else {
                        match Doc::open(doc.id, &p, syn) {
                            Ok(mut fresh) => {
                                fresh.buf.follow(&doc.buf);
                                fresh.preview = doc.preview.take();
                                fresh.top = doc.top;
                                let pos = doc.caret.min(fresh.buf.len_chars());
                                fresh.caret = pos;
                                fresh.anchor = pos;
                                *doc = fresh;
                                self.say("Recargado", false);
                            }
                            Err(e) => self.say(format!("No se pudo recargar: {e}"), true),
                        }
                        }
                    }
                }
            }
            Action::ForTab(id, inner) => {
                let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
                let a = match *inner {
                    Action::Activate(_) => Action::Activate(i),
                    Action::SplitWith(_) => Action::SplitWith(i),
                    Action::CloseTab(_) => Action::CloseTab(i),
                    Action::CloseOthers(_) => Action::CloseOthers(i),
                    Action::MoveTab(_, to) => Action::MoveTab(i, to),
                    other => other,
                };
                self.run(a, ctx);
            }
            Action::CloseTab(i) => {
                // «La de ahora» (la paleta y los atajos la piden así).
                let i = if i == usize::MAX { self.active } else { i };
                self.save_note_doc(i);
                if let Some(doc) = self.docs.get(i) {
                    if doc.dirty() {
                        self.active = i;
                        self.dialog = Some(Dialog::confirm(
                            format!("«{}» tiene cambios sin guardar.", doc.name),
                            vec![
                                ("Guardar".into(), Action::SaveAndClose(doc.id), true),
                                ("No guardar".into(), Action::ForceClose(doc.id), false),
                            ],
                        ));
                    } else {
                        self.close_doc(i);
                    }
                }
            }
            Action::ForceClose(id) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.remove_doc(i);
                }
            }
            Action::SaveAndClose(id) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.save_doc(i, true, true);
                }
            }
            Action::CloseOthers(i) => {
                if i < self.docs.len() {
                    let keep = self.docs[i].id;
                    let mut k = self.docs.len();
                    while k > 0 {
                        k -= 1;
                        if self.docs[k].id != keep && !self.docs[k].dirty() {
                            self.close_doc(k);
                        }
                    }
                    self.active = self.docs.iter().position(|d| d.id == keep).unwrap_or(0);
                }
            }
            Action::NextTab => {
                if !self.docs.is_empty() {
                    self.active = (self.active + 1) % self.docs.len();
                    self.popup = None;
                }
            }
            Action::PrevTab => {
                if !self.docs.is_empty() {
                    self.active = (self.active + self.docs.len() - 1) % self.docs.len();
                    self.popup = None;
                }
            }
            Action::Settings => self.dialog = Some(Dialog::Settings),
            Action::About => self.dialog = Some(Dialog::About),
            Action::ToggleSidebar if self.zen => self.zen_side = !self.zen_side,
            Action::ToggleSidebar => {
                self.settings.sidebar = !self.settings.sidebar;
                self.settings_dirty = true;
            }
            Action::ShowSide(tab) => {
                // En «solo el editor», la barra lateral de ese modo.
                if self.zen {
                    if self.zen_side && self.side == tab {
                        self.zen_side = false;
                        return;
                    }
                    self.zen_side = true;
                    self.settings.sidebar = true;
                }
                if self.settings.sidebar && self.side == tab && !self.zen {
                    self.settings.sidebar = false;
                } else {
                    self.settings.sidebar = true;
                    self.side = tab;
                    if tab == SideTab::Search {
                        self.search.focus = 1;
                    }
                }
                self.settings_dirty = true;
            }
            Action::ToggleTerminal => {
                if self.term_open && self.focus == Focus::Terminal {
                    self.term_open = false;
                    self.focus = Focus::Editor;
                } else {
                    if self.show_output && self.term_open {
                        self.show_output = false;
                    }
                    if self.terms.is_empty() && self.remote_term_dir().is_some() {
                        let (c, d) = self.remote_term_dir().unwrap();
                        self.remote_terminal(&c, &d, ctx);
                        return;
                    }
                    if self.terms.is_empty() {
                        // En la carpeta del proyecto o en la del fichero activo, según los ajustes.
                        let dir = self
                            .doc()
                            .filter(|_| self.settings.terminal_in_file_dir)
                            .and_then(|d| d.path.as_ref())
                            .and_then(|p| p.parent())
                            .filter(|p| p.is_dir())
                            .map(|p| p.to_path_buf())
                            .unwrap_or_else(|| self.root.clone());
                        match TermPane::new(ctx, &dir) {
                            Ok(t) => {
                                self.terms.push(t);
                                self.term_cur = self.terms.len() - 1;
                            }
                            Err(e) => {
                                self.say(format!("No se pudo abrir la terminal: {e}"), true);
                                return;
                            }
                        }
                    }
                    self.term_open = true;
                    self.focus = Focus::Terminal;
                    release_focus(ctx);
                }
            }
            Action::ToggleFullscreen => {
                if self.zen || self.settings.f11_mode == "editor" {
                    // Solo el editor: sin barras ni paneles, a pantalla completa.
                    self.zen = !self.zen;
                    self.zen_side = false;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.zen));
                    if self.zen {
                        self.say("Solo el editor · F11 para volver", false);
                    }
                } else {
                    let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
                }
            }
            // En un PDF, su propia barra de buscar.
            Action::Find if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.open_find();
                }
            }
            Action::FindNext | Action::FindPrev if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.find_step(matches!(action, Action::FindNext));
                }
            }
            Action::GotoLine if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.ask_page();
                }
            }
            Action::Find | Action::Replace => {
                self.settings.sidebar = true;
                if self.zen {
                    self.zen_side = true;
                }
                self.side = SideTab::Search;
                self.psearch.on = false;
                self.search.focus = if matches!(action, Action::Replace) { 2 } else { 1 };
                let picked = self.doc().and_then(|d| match d.note.as_ref() {
                    Some(nv) => Some(nv.selected_plain()),
                    None => d.selected_text(),
                });
                if let Some(sel) = picked {
                    if !sel.contains('\n') && !sel.is_empty() {
                        self.search.query = sel;
                    }
                }
            }
            Action::FindNext => self.find_step(true),
            Action::FindPrev => self.find_step(false),
            Action::GotoLine => {
                if self.doc().is_some() {
                    self.dialog = Some(Dialog::prompt("Ir a la línea", String::new(), PromptKind::GotoLine));
                }
            }
            Action::Zoom(d) if self.doc().is_some_and(|x| x.pdf.is_some() || x.image.is_some() || x.sheet.is_some()) => {
                // En un PDF, una imagen o una hoja, el tamaño de lo que se ve.
                if let Some(doc) = self.doc_mut() {
                    if let Some(sh) = doc.sheet.as_mut() {
                        sh.step_zoom(d);
                    } else if let Some(pdf) = doc.pdf.as_mut() {
                        if d == 0 { pdf.set_zoom(1.0) } else { pdf.step_zoom(d) };
                    } else if let Some(img) = doc.image.as_mut() {
                        img.step_zoom(d);
                    }
                }
            }
            // La vista previa de al lado, si se está usando (se ha pulsado en ella).
            Action::Zoom(d)
                if self.split.keys
                    && self.split.view == Some(crate::split::Split::Preview)
                    && self.split.preview.as_ref().is_some_and(|(id, _)| self.doc().is_some_and(|x| x.id == *id)) =>
            {
                if let Some((_, pv)) = self.split.preview.as_mut() {
                    pv.step_zoom(d);
                    self.settings.preview_zoom = pv.zoom();
                    self.settings_dirty = true;
                }
            }
            // En una nota, el zoom de las notas (todas a la vez, como la letra del editor).
            Action::Zoom(d) if self.doc().is_some_and(|x| x.note.is_some()) => {
                self.settings.note_zoom = crate::preview::zoom_step(crate::preview::clamp_zoom(self.settings.note_zoom), d);
                self.settings_dirty = true;
            }
            Action::Zoom(d) if self.doc().is_some_and(|x| x.preview.is_some()) => {
                let zoom = self.doc_mut().and_then(|x| x.preview.as_mut()).map(|pv| {
                    pv.step_zoom(d);
                    pv.zoom()
                });
                if let Some(z) = zoom {
                    self.settings.preview_zoom = z;
                    self.settings_dirty = true;
                }
            }
            Action::Zoom(d) => {
                self.settings.font_size =
                    if d == 0 { DEFAULT_FONT } else { (self.settings.font_size + d as f32).clamp(8.0, 40.0) };
                self.settings_dirty = true;
            }
            Action::PdfTwoPages => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.two = !pdf.two;
                    // Al cambiar, enteras y sin perder la página por la que se iba.
                    pdf.fit = true;
                }
            }
            Action::PdfSignature(p) => {
                self.settings.pdf_signature = Some(p.to_string_lossy().into_owned());
                self.settings_dirty = true;
                let ctx2 = self.ctx.clone();
                let res = self.doc_mut().and_then(|d| d.pdf.as_mut()).map(|pdf| {
                    pdf.sign_image = Some(p.clone());
                    pdf.begin_stamp(&p, &ctx2)
                });
                if let Some(Err(e)) = res {
                    self.say(format!("No se pudo leer la imagen: {e}"), true);
                }
            }
            Action::PdfPickSignature => {
                let dir = self
                    .settings
                    .pdf_signature
                    .as_ref()
                    .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()))
                    .or_else(crate::sys::home)
                    .unwrap_or_else(|| self.root.clone());
                self.dialog = Some(Dialog::file(FileMode::Signature, dir, String::new()));
            }
            Action::Pdf(cmd) => self.pdf_cmd(cmd),
            Action::PdfFiles(what, files) => self.pdf_picked(what, files),
            Action::PdfSaveTo(what, to) => self.pdf_save_to(what, to),
            Action::PdfFitPage => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.fit = true;
                }
            }
            Action::PdfReadMode => {
                let on = !self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.read_mode);
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.read_mode = on;
                    pdf.two = on && pdf.pages > 1;
                    pdf.fit = true;
                    if on {
                        pdf.tools_bar = false;
                    }
                }
                // Solo el PDF, a pantalla completa (como F11 en «solo el editor»).
                if self.zen != on {
                    self.zen = on;
                    self.zen_side = false;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
                }
                if on {
                    self.say("Modo lectura · Esc para salir", false);
                }
            }
            Action::Complete => self.update_completion(ctx, true),
            // En un PDF: los cambios hechos al PDF (anotar, páginas…).
            Action::Undo if self.doc().is_some_and(|d| d.pdf.as_ref().is_some_and(|p| p.can_undo())) => {
                if let Some(p) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    p.undo_op();
                }
            }
            Action::Redo if self.doc().is_some_and(|d| d.pdf.as_ref().is_some_and(|p| p.can_redo())) => {
                if let Some(p) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    p.redo_op();
                }
            }
            Action::Undo => self.edit(|d| d.undo()),
            Action::Redo => self.edit(|d| d.redo()),
            Action::Cut => {
                if let Some(s) = self.doc_mut().and_then(|d| d.cut()) {
                    ctx.copy_text(s);
                }
            }
            Action::Copy => {
                if let Some(s) = self.doc().and_then(Doc::selected_all) {
                    ctx.copy_text(s);
                }
            }
            Action::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Action::Delete => self.edit(Doc::delete_selected),
            Action::SelectAll => self.edit(|d| d.select_all()),
            Action::PickLanguage => {
                if self.doc().is_some() {
                    let mut items = vec![("Texto plano".to_string(), Action::SetLanguage(self.syn.plain))];
                    items.extend(
                        self.syn.names.iter().filter(|(_, i)| *i != self.syn.plain).map(|(n, i)| (n.clone(), Action::SetLanguage(*i))),
                    );
                    self.dialog = Some(Dialog::picker("Lenguaje", items));
                }
            }
            Action::SetLanguage(i) => {
                if let Some(d) = self.doc_mut() {
                    d.syn.set_syntax(i);
                }
            }
            Action::SetTheme(name) => {
                self.theme = self.themes.iter().find(|t| t.name.eq_ignore_ascii_case(&name)).cloned().unwrap_or_else(|| theme::find(&name));
                self.settings.theme = self.theme.name.to_string();
                self.settings.save();
            }
            Action::ExNewFile(dir) => {
                self.dialog = Some(Dialog::prompt("Nuevo archivo", String::new(), PromptKind::NewFile(dir)))
            }
            Action::ExNewFolder(dir) => {
                self.dialog = Some(Dialog::prompt("Nueva carpeta", String::new(), PromptKind::NewFolder(dir)))
            }
            Action::ExRename(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.dialog = Some(Dialog::prompt("Renombrar", name, PromptKind::Rename(p)))
            }
            Action::ExDelete(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let what = if p.is_dir() { "la carpeta (con todo lo que tiene)" } else { "el archivo" };
                self.dialog = Some(Dialog::confirm(
                    format!("¿Eliminar {what} «{name}»? No se puede deshacer."),
                    vec![("Eliminar".into(), Action::ExDeleteNow(p), true)],
                ));
            }
            Action::ExDeleteNow(p) => {
                let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                match r {
                    Ok(()) => {
                        self.index_changed(&p);
                        self.say(format!("Eliminado {}", p.display()), false);
                        let mut k = self.docs.len();
                        while k > 0 {
                            k -= 1;
                            if self.docs[k].path.as_ref().is_some_and(|d| d.starts_with(&p)) && !self.docs[k].dirty() {
                                self.close_doc(k);
                            }
                        }
                        self.psearch.rerun = true;
                    }
                    Err(e) => self.say(format!("No se pudo eliminar: {e}"), true),
                }
                self.explorer.refresh();
            }
            Action::ExCopy(p) => {
                if p.exists() {
                    let name = file_name(&p);
                    self.file_clip = Some(FileClip { paths: vec![p], cut: false });
                    self.say(format!("Copiado {name}"), false);
                } else {
                    self.say(format!("No existe {}", p.display()), true);
                }
            }
            Action::ExCut(p) => {
                if p.exists() {
                    let name = file_name(&p);
                    self.file_clip = Some(FileClip { paths: vec![p], cut: true });
                    self.say(format!("Cortado {name}"), false);
                } else {
                    self.say(format!("No existe {}", p.display()), true);
                }
            }
            Action::ExPaste(dir) => self.paste_files(&dir),
            Action::Reveal(p) => {
                if !crate::sys::reveal(&p) {
                    self.say(format!("{} {}", crate::i18n::tr("No se pudo abrir"), p.display()), true);
                }
            }
            Action::CopyText(s) => ctx.copy_text(s),
            Action::ViewSelectAll(target) => self.view_select_all(target),
            Action::CopyImage(p) => self.copy_image(&p, ctx),
            Action::NewWindow => self.out.push(HostReq::NewWindow),
            Action::MoveTab(i, to) => {
                if let Some(d) = self.docs.get(i) {
                    self.out.push(HostReq::MoveTab(d.id, to));
                }
            }
            Action::CloseWindow => {
                if self.others.is_empty() {
                    // La última ventana: es salir.
                    self.run(Action::Quit, ctx);
                    return;
                }
                for i in 0..self.docs.len() {
                    self.save_note_doc(i);
                }
                // Quedan otras ventanas: se pregunta siempre, también en la
                // principal. Lo que dejara en la sesión no duraría: la ventana
                // que sigue reescribe la sesión con lo suyo y borra lo demás.
                let dirty: Vec<&str> = self.docs.iter().filter(|d| d.dirty()).map(|d| d.name.as_str()).collect();
                if dirty.is_empty() {
                    self.run(Action::ForceCloseWindow, ctx);
                } else {
                    let text = if dirty.len() == 1 {
                        format!("«{}» tiene cambios sin guardar.", dirty[0])
                    } else {
                        format!("Hay {} archivos con cambios sin guardar.", dirty.len())
                    };
                    self.dialog = Some(Dialog::confirm(
                        text,
                        vec![
                            ("Guardar todo y cerrar".into(), Action::SaveAllAndCloseWindow, true),
                            ("Cerrar sin guardar".into(), Action::ForceCloseWindow, false),
                        ],
                    ));
                }
            }
            Action::SaveAllAndCloseWindow => {
                self.run(Action::SaveAll, ctx);
                self.pending_exit = Some(Action::ForceCloseWindow);
                self.finish_pending_exit(ctx);
            }
            Action::ForceCloseWindow => {
                self.save_session(true);
                self.quitting = true;
                self.out.push(HostReq::Close);
            }
            Action::Quit if !self.others.is_empty() => {
                // Salir es de todas las ventanas: lo hace el conjunto.
                self.out.push(HostReq::QuitAll);
            }
            Action::Quit => {
                for i in 0..self.docs.len() {
                    self.save_note_doc(i);
                }
                let dirty: Vec<&str> = self.docs.iter().filter(|d| d.dirty()).map(|d| d.name.as_str()).collect();
                let dirty: Vec<String> = dirty.into_iter().map(str::to_string).collect();
                // Con la sesión, lo que está sin guardar se queda guardado aparte: no se pregunta
                // (si de verdad se ha podido guardar; las notas y los PDF no van en ella).
                if dirty.is_empty() || (!self.docs.iter().any(Doc::needs_explicit_save) && self.save_session(true)) {
                    self.run(Action::ForceQuit, ctx);
                } else {
                    let text = if dirty.len() == 1 {
                        format!("«{}» tiene cambios sin guardar.", dirty[0])
                    } else {
                        format!("Hay {} archivos con cambios sin guardar.", dirty.len())
                    };
                    self.dialog = Some(Dialog::confirm(
                        text,
                        vec![
                            ("Guardar todo y salir".into(), Action::SaveAllAndQuit, true),
                            ("Salir sin guardar".into(), Action::ForceQuit, false),
                        ],
                    ));
                }
            }
            Action::SaveAllAndQuit => {
                self.run(Action::SaveAll, ctx);
                self.pending_exit = Some(Action::ForceQuit);
                self.finish_pending_exit(ctx);
            }
            Action::ForceQuit => {
                self.save_session(true);
                self.session_release();
                self.quitting = true;
                self.settings.save();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Action::Activate(i) => {
                if i < self.docs.len() {
                    self.active = i;
                    self.focus = Focus::Editor;
                    self.popup = None;
                    release_focus(ctx);
                }
            }
            Action::TogglePreview if self.doc().is_some_and(|d| d.big() && d.preview.is_none() && d.sheet.is_none() && d.can_preview()) => {
                self.say("El documento es demasiado grande para la vista previa", true);
            }
            Action::TogglePreview if self.doc().is_some_and(|d| d.is_tex()) => {
                // LaTeX se ve compilado, al lado.
                self.split_preview();
                self.popup = None;
            }
            Action::TogglePreview => {
                let zoom = self.settings.preview_zoom;
                if let Some(doc) = self.doc_mut() {
                    if doc.office {
                        // Un documento: en páginas, o de corrido (sin páginas).
                        doc.reading = !doc.reading;
                        if doc.reading {
                            doc.pages_off = doc.pdf.take();
                        } else if doc.pages_off.is_some() {
                            doc.pdf = doc.pages_off.take();
                        }
                    } else if doc.is_csv() {
                        // Un CSV: la tabla, en lugar del texto (y otra vez, el texto).
                        if doc.sheet.is_some() {
                            doc.sheet = None;
                        } else if let Some(p) = doc.path.clone().or_else(|| Some(PathBuf::from(&doc.name))) {
                            doc.sheet = Some(Box::new(crate::sheet::SheetView::from_csv(&p, &doc.buf.text(), doc.buf.version())));
                        }
                    } else if doc.preview.is_some() {
                        doc.preview = None;
                    } else if let Some(html) = doc.previewable() {
                        doc.preview = Some(Box::new(crate::preview::PreviewState::new(html).with_zoom(zoom)));
                    }
                }
                self.popup = None;
            }
            Action::RefreshExplorer => {
                self.explorer.refresh();
                // Y «Abrir rápido» y el índice, que ven también lo nuevo.
                self.start_index();
                self.say("Carpeta leída de nuevo", false);
            }
            Action::ToggleHidden => {
                self.settings.show_hidden = !self.settings.show_hidden;
                self.settings.save();
            }
            Action::SetExplorerSort(by) => {
                self.settings.explorer_sort = by.key().into();
                self.explorer.set_sort(by, self.settings.explorer_sort_reverse);
                self.settings.save();
            }
            Action::ToggleExplorerSortReverse => {
                self.settings.explorer_sort_reverse = !self.settings.explorer_sort_reverse;
                let by = crate::explorer::SortBy::from_key(&self.settings.explorer_sort);
                self.explorer.set_sort(by, self.settings.explorer_sort_reverse);
                self.settings.save();
            }
            Action::SetExplorerInfo(info) => {
                self.settings.explorer_info = info.key().into();
                self.settings.save();
            }
            Action::ToggleWrap => {
                self.settings.wrap = !self.settings.wrap;
                self.settings.save();
                for d in self.docs.iter_mut() {
                    d.left = 0.0;
                    d.reveal = true;
                }
            }
            Action::InsertSnippet(body) => {
                self.edit(|d| d.insert_snippet(&body));
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::GotoLineN(line) => {
                self.edit(|d| {
                    d.goto_line(line);
                    d.center = true;
                });
                // Con la vista previa (en lugar del código o al lado), que vaya ahí también.
                let id = self.doc().map(|d| d.id);
                if let Some(pv) = self.doc_mut().and_then(|d| d.preview.as_mut()) {
                    pv.goto_line(line);
                }
                if let Some((pid, pv)) = self.split.preview.as_mut() {
                    if Some(*pid) == id {
                        pv.goto_line(line);
                    }
                }
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::NoteGoto(b) => {
                if let Some(nv) = self.doc_mut().and_then(|d| d.note.as_mut()) {
                    let at = crate::rich::model::Pos::new(b, 0);
                    nv.show(at, at, true);
                }
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::TrustFolder(yes) => {
                self.dialog = None;
                self.trust = Some(yes);
                if yes {
                    let root = self.root.to_string_lossy().into_owned();
                    if !self.settings.trusted_folders.contains(&root) {
                        self.settings.trusted_folders.push(root);
                        self.settings.save();
                    }
                    self.lsp_failed.clear();
                    self.say("Carpeta de confianza: se arrancan sus herramientas", false);
                } else {
                    self.say("Modo restringido: sin servidores de lenguaje ni formato al guardar", false);
                }
            }
            Action::OpenAgentLink(url) => self.open_agent_link(&url),
            Action::OpenLink(url) => {
                if url.contains("://") || url.starts_with("mailto:") {
                    self.open_web(&url);
                } else if let Some(frag) = url.strip_prefix('#') {
                    // Si la vista previa no lo ha encontrado en el documento.
                    self.say(format!("{} «{frag}»", tr("No hay ninguna sección")), true);
                } else {
                    let (rel, frag) = match url.split_once('#') {
                        Some((r, f)) => (r, Some(f)),
                        None => (url.as_str(), None),
                    };
                    let rel = rel.split('?').next().unwrap_or("");
                    let base = self.doc().and_then(|d| d.path.as_ref()).and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or_else(|| self.root.clone());
                    let target = base.join(rel);
                    if target.is_file() {
                        self.open_path(&target);
                        // «otro.md#seccion»: a esa sección, en la vista previa o en el texto.
                        if let Some(frag) = frag.filter(|f| !f.is_empty()) {
                            if let Some(d) = self.docs.get_mut(self.active) {
                                if let Some(pv) = d.preview.as_mut() {
                                    pv.jump = Some(frag.to_string());
                                } else {
                                    let want = crate::preview::slug(frag);
                                    let text = d.buf.text();
                                    let line = text.lines().position(|l| {
                                        let h = l.trim_start();
                                        h.starts_with('#') && crate::preview::slug(h.trim_start_matches('#')) == want
                                    });
                                    if let Some(line) = line {
                                        self.open_at(&target, line, 0);
                                    }
                                }
                            }
                        }
                    } else {
                        self.say(format!("No existe {}", target.display()), true);
                    }
                }
            }
            Action::Goto(what) => self.goto(what),
            Action::OpenAt(p, line, col) => self.open_at(&p, line, col),
            Action::RenameSymbol => self.rename_prompt(),
            Action::CodeActions => self.code_actions(),
            Action::RunCodeAction(i) => self.run_code_action(i),
            Action::ShowProblems => self.show_problems(),
            Action::ExpandSel(grow) => self.edit(|d| if grow { d.expand_selection() } else { d.shrink_selection() }),
            Action::Tool(tool) => {
                let syntax = self.doc().map(|d| self.syntax_name(d)).unwrap_or_default();
                self.edit(|d| d.apply_tool(tool, &syntax));
            }
            Action::FindInProject => self.find_in_project(),
            Action::Git(op) => self.git_op(op),
            Action::QuickOpen => self.quick_open(),
            Action::Fold(fold) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.fold_here(fold);
                }
            }
            Action::FoldAll(fold) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.fold_all(fold);
                }
            }
            Action::ToggleBookmark => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.toggle_mark();
                }
            }
            Action::NextBookmark(down) => {
                if !self.docs.get_mut(self.active).is_some_and(|d| d.next_mark(down)) {
                    self.say("No hay marcadores (Ctrl+F2 pone uno)", false);
                }
            }
            Action::ClearBookmarks => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.folds.marks.clear();
                }
            }
            Action::MacroRecord => match self.macro_rec.take() {
                Some(evs) => {
                    let n = evs.len();
                    self.macro_last = evs;
                    self.say(&format!("{} {n}", tr("Macro grabada; pasos:")), false);
                }
                None => {
                    self.macro_rec = Some(Vec::new());
                    self.say("Grabando la macro… (Ctrl+Shift+R para parar)", false);
                }
            },
            Action::MacroPlay => self.play_macro(ctx),
            Action::Tasks => self.tasks_menu(),
            Action::RunTask(title, cmd) => self.run_task(title, cmd, ctx),
            Action::RerunTask => match self.output.last.clone() {
                Some((t, c)) => self.run_task(t, c, ctx),
                None => self.tasks_menu(),
            },
            Action::AskTask => self.dialog = Some(Dialog::prompt("Orden que lanzar en el proyecto", String::new(), PromptKind::Task)),
            Action::StopTask => self.stop_task(),
            Action::NewTerminal if self.remote_term_dir().is_some() => {
                let (c, d) = self.remote_term_dir().unwrap();
                self.remote_terminal(&c, &d, ctx);
            }
            Action::NewTerminal => {
                let dir = self
                    .doc()
                    .filter(|_| self.settings.terminal_in_file_dir)
                    .and_then(|d| d.path.as_ref())
                    .and_then(|p| p.parent())
                    .filter(|p| p.is_dir())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| self.root.clone());
                match TermPane::new(ctx, &dir) {
                    Ok(t) => {
                        self.terms.push(t);
                        self.term_cur = self.terms.len() - 1;
                        self.show_output = false;
                        self.term_open = true;
                        self.focus = Focus::Terminal;
                        release_focus(ctx);
                    }
                    Err(e) => self.say(format!("No se pudo abrir la terminal: {e}"), true),
                }
            }
            Action::FormatDoc => {
                if let Some(d) = self.doc() {
                    if d.format.as_ref().is_some_and(|j| j.save) {
                        self.say("Hay un guardado en curso", true);
                    } else if let Some(path) = d.path.clone() {
                        self.begin_format(self.active, &path, false, false, false);
                    }
                }
            }
            Action::KeepMine(id) => self.keep_mine(id),
            Action::CompareDisk(id) => self.compare_disk(id),
            Action::ReloadDoc(id) => self.reload_doc(id),
            Action::SetEol(crlf) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    if d.crlf != crlf || d.cr_only {
                        d.crlf = crlf;
                        d.cr_only = false;
                        d.buf.mark_unsaved();
                    }
                }
            }
            Action::SetEncoding(w) => self.set_encoding(w),
            Action::ReopenLatin1 => self.reopen_latin1(),
            Action::HexView => {
                if let Some(p) = self.doc().and_then(|d| d.path.clone()) {
                    self.open_hex(&p);
                }
            }
            Action::EncodingMenu(at) => self.encoding_menu(at),
            Action::ToggleAgent => {
                if self.settings.agent_panel {
                    self.toggle_agent();
                }
            }
            Action::AgentUsage(at) => self.open_usage(at, ctx),
            Action::RemoteMenu => self.remote_menu(),
            Action::RemoteConnect(i) => {
                if let Some(c) = self.settings.remotes.get(i).cloned() {
                    self.remote_connect(c, ctx);
                }
            }
            Action::RemoteConnectHost(h) => {
                let c = crate::remote::RemoteConn { name: h.clone(), host: h, mode: "direct".into(), ..Default::default() };
                self.remote_connect(c, ctx);
            }
            Action::RemoteConnectWith(c) => self.remote_connect(c, ctx),
            Action::RemoteBrowse(c, dir) => self.remote_browse(c, dir),
            Action::RemoteOpen(c, path) => self.remote_open(c, path),
            Action::RemoteTerminal(c, dir) => self.remote_terminal(&c, &dir, ctx),
            Action::RemoteSettings => {
                self.settings_page = 3;
                self.dialog = Some(Dialog::Settings);
            }
            Action::CloseDialog => self.dialog = None,
            Action::SpellReplace(a, b, w) => {
                if let Some(d) = self.doc_mut() {
                    if b <= d.buf.len_chars() && a < b {
                        d.replace_range(a, b, &w);
                    }
                }
            }
            Action::SpellAdd(w) => self.spell_add(w),
            // Imprimir y PDF: la ventana con las opciones; HTML y Markdown: dónde y cómo se llama.
            Action::Export(e) => self.export_dialog(e),
            Action::ExportTo(e, p) => self.export_doc(e, Some(p)),
            Action::AskDebug => self.ask_debug(),
            Action::RunFile(k) => self.run_file(k, ctx),
            Action::RunInTerminal(cmd, dir) => self.run_in_terminal(&cmd, &dir, ctx),
            Action::NewNote => self.new_note(),
            Action::AskEvent(d) => self.ask_event(d),
            Action::EventNote(id) => self.event_note(id),
            Action::DeleteEvent(id) => self.delete_event(id),
            Action::ToggleEvent(id) => self.toggle_event(id),
            Action::EditEvent(id) => self.edit_event(id),
            Action::DayNote(d) => self.day_note(d),
            Action::OpenNote(p) => self.open_note(p),
            Action::DeleteNote(p) => self.delete_note(p),
            Action::DebugStart(line) => self.start_debug(line, ctx),
            Action::RunTest(line) => self.run_test_at(line, ctx),
            Action::RunFileTests => self.run_file_tests(ctx),
            Action::RunAllTests => self.run_all_tests(ctx),
            Action::RunFailedTests => self.run_failed_tests(ctx),
            Action::RunCoverage(which) => self.run_coverage(which, None, ctx),
            Action::OpenCoverageHtml => {
                let path = self.coverage_html_path();
                if !path.is_file() {
                    self.write_coverage_html();
                }
                if path.is_file() {
                    crate::sys::open(&path);
                    self.say(format!("{} {}", tr("Informe en"), crate::chrome::short_path(&path.to_string_lossy())), false);
                }
            }
            Action::ToggleCoverage => self.coverage.show = !self.coverage.show,
            Action::SetCoverageLevel(l) => {
                self.settings.coverage_level = l;
                self.settings.save();
            }
            Action::RunTestIn(p, n) => self.run_test_in(p, n, ctx),
            Action::RescanTests => self.rescan_tests(ctx),
            Action::NewTests => self.new_tests(),
            Action::ToggleTestFile(p) => self.toggle_test_file(p),
            Action::PasteHistory => self.paste_history(),
            Action::ToggleNoteTask(p, b) => self.toggle_note_task(p, b),
            Action::AgendaDay(d) => self.agenda_day(d),
            Action::PasteClip(s) => self.paste_clip(s, ctx),
            Action::DebugWith(cfg, before) => self.debug_with(*cfg, before, ctx),
            Action::DebugStop => self.stop_debug(),
            Action::DebugCmd(c) => self.debug_cmd(c),
            Action::ToggleBreakpoint(l) => self.toggle_breakpoint(l),
            Action::KeyF5(shift) => {
                if self.debug_active() {
                    if shift {
                        self.stop_debug();
                    } else {
                        self.debug_cmd("continue");
                    }
                } else {
                    self.actions.push(if shift { Action::StopTask } else { Action::RerunTask });
                }
            }
            Action::KeyF11(shift) => {
                if self.debug_active() {
                    self.debug_cmd(if shift { "stepOut" } else { "stepIn" });
                } else if !shift {
                    self.actions.push(Action::ToggleFullscreen);
                }
            }
            Action::PickAgentModel => self.pick_agent_model(),
            Action::SetAgentModel(m) => self.set_agent_model(m),
            Action::SetAgentMode(m) => self.set_agent_mode(&m),
            Action::SetAgentEffort(e) => {
                self.settings.agent_effort = e;
                self.settings.save();
            }
            Action::AgentExport(note) => self.agent_export(note),
            Action::AgentSessionDiff => self.agent_diff_open(None),
            Action::PickAgent => self.pick_agent(),
            Action::SetAgent(id) => self.set_agent(id),
            Action::OpenAgentsFile => self.open_agents_file(),
            Action::Palette => self.command_palette(),
            Action::SetLang(lang) => {
                crate::i18n::set_lang(&lang);
                self.settings.lang = lang;
                self.settings.save();
            }
            Action::ToggleSplit => self.toggle_split(),
            Action::SplitWith(i) => self.split_with(i),
            Action::PickCompare(s) => {
                let name = self.side_name(&s);
                self.compare_pick = Some(s);
                self.say(format!("{} «{name}»", tr("Elegido para comparar:")), false);
            }
            Action::CompareSides(a, b) => self.compare_sides(a, b),
            Action::NoteCmd(c) => self.note_cmd(c),
            Action::NewNoteFolder(p) => self.ask_note_folder(p),
            Action::AskImportNotes(d) => self.ask_import_notes(d),
            Action::ImportNotes(files) => self.import_notes(files),
            Action::RenameNoteFolder(p) => self.ask_rename_note_folder(p),
            Action::DeleteNoteFolder(p) => self.delete_note_folder(p),
            Action::MoveNote(p, to) => self.move_note(p, to),
            Action::NewNoteIn(dir) => self.new_note_in(dir),
            Action::SplitPreview => self.split_preview(),
            Action::EditSnippets => {
                if let Some(path) = crate::snippets::user_path() {
                    if !path.exists() {
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = std::fs::write(&path, crate::snippets::TEMPLATE);
                    }
                    self.open_path(&path);
                }
            }
            Action::Compare => self.compare_menu(),
            Action::CompareWith(with) => self.compare_with(with),
            Action::ReviewDecided => self.review_decided(),
            Action::AgentAsk(k) => self.agent_ask(k, ctx),
            Action::AiCommitMessage(amend) => self.ai_commit_message(amend, ctx),
            Action::AiFixOutput => self.ai_fix_output(ctx),
            Action::AiFixTest(p, n) => self.ai_fix_test(&p, &n, ctx),
            Action::AiTerminal(explain) => self.ai_terminal(explain, ctx),
            Action::AiInline => self.inline_open(),
            Action::AiReview => self.ai_review(ctx),
            Action::NewProject => self.new_project(),
            Action::RunProject => {
                if self.trusted() {
                    self.turn_act(crate::turn::TurnAct::Run, ctx);
                }
            }
            Action::ShotProgram => self.shot_take(ctx),
            Action::AiNote(a) => self.note_act(a, ctx),
            Action::AiMark(a) => self.mark_act(a),
            Action::TermCopy => {
                if let Some(t) = self.terms.get(self.term_cur).and_then(|tp| tp.selected()) {
                    ctx.copy_text(t);
                }
            }
            Action::TermPaste => {
                self.focus = Focus::Terminal;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            Action::AgentRewind(turn) => self.agent_rewind(turn),
            Action::AgentShowChange(p) => self.agent_diff_open(Some(p)),
            Action::AgentAttach(p) => {
                if !self.agent.open {
                    self.toggle_agent();
                }
                self.agent_attach(vec![p]);
            }
            Action::SavePatch(text) => {
                self.new_doc();
                let syn = &self.syn;
                if let Some(d) = self.docs.last_mut() {
                    d.name = "cambios.patch".into();
                    d.insert_text(&text);
                    d.set_caret(0, false);
                    let s = syn.detect("cambios.patch", "");
                    d.syn.set_syntax(s);
                }
                self.run(Action::SaveAs, ctx);
            }
            Action::Stats => {
                if let Some(d) = self.doc().filter(|d| !d.is_media()) {
                    self.dialog = Some(Dialog::confirm(d.stats(), vec![]));
                }
            }
            Action::PickFont(ui) => {
                let all = self.fonts.get_or_insert_with(crate::fonts::list).clone();
                let own = if ui { "Ubuntu (la de Cid)" } else { "JetBrains Mono (la de Cid)" };
                let mut items = vec![(own.to_string(), Action::SetFont(ui, String::new()))];
                items.extend(all.iter().filter(|f| ui || f.mono).map(|f| (f.name.clone(), Action::SetFont(ui, f.name.clone()))));
                self.dialog = Some(Dialog::picker(if ui { "Tipografía de la interfaz" } else { "Tipografía del editor" }, items));
            }
            Action::SetFont(ui, name) => {
                if ui {
                    self.settings.ui_font = name;
                } else {
                    self.settings.font = name;
                }
                self.settings.save();
                self.note_font_italic = crate::fonts::install(ctx, &self.settings.font, &self.settings.ui_font, &self.note_fonts);
                for d in self.docs.iter_mut() {
                    d.max_w = 0.0;
                }
            }
            Action::ClearRecent => {
                self.settings.recent_files.clear();
                self.settings.recent_folders.clear();
                self.settings.save();
            }
        }
    }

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

#[cfg(test)]
mod save_tests {
    use super::*;

    #[test]
    fn failed_writes_keep_the_document_and_its_destination() {
        let root = std::env::temp_dir().join(format!("cid-save-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        app.settings.format_on_save = false;
        app.settings.local_history = false;
        let old = root.join("original.txt");
        std::fs::write(&old, "original").unwrap();
        // Un archivo en lugar del directorio padre falla también como administrador.
        let bad = old.join("otro.rs");
        let mut d = Doc::open(1, &old, &app.syn).unwrap();
        d.insert_text("🌍");
        d.latin1 = true;
        d.remote = Some(crate::remote::RemoteFile { conn: Default::default(), path: "/original".into(), unsynced: false });
        app.docs = vec![d];
        app.active = 0;
        app.run(Action::SaveAsPath(1, bad.clone(), false), &ctx);
        let d = &app.docs[0];
        assert_eq!(d.path.as_ref(), Some(&old));
        assert_eq!(d.name, "original.txt");
        assert!(d.dirty() && d.latin1 && d.enc_note.is_none() && d.remote.is_some());
        let copy = root.join("copia.txt");
        assert!(app.save_doc_to(0, copy.clone()));
        let d = &app.docs[0];
        assert_eq!(d.path.as_ref(), Some(&copy));
        assert!(d.remote.is_none() && !d.dirty() && !d.latin1);
        assert!(std::fs::read_to_string(copy).unwrap().contains('🌍'));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "original");

        let mut d = Doc::media(2, &bad, &app.syn);
        let mut note = crate::rich::NoteView::open(&bad);
        note.dirty = true;
        d.note = Some(Box::new(note));
        app.docs = vec![d];
        app.run(Action::CloseTab(0), &ctx);
        assert!(app.docs[0].needs_explicit_save() && app.dialog.is_some());
        app.run(Action::SaveAndClose(2), &ctx);
        assert!(app.docs[0].dirty());
        app.close_doc(0);
        assert_eq!(app.docs.len(), 1);
        let dest = root.join("nota.html");
        assert!(app.save_doc_to(0, dest.clone()));
        assert_eq!(app.docs[0].note.as_ref().unwrap().path, dest);
        assert!(dest.is_file() && !app.docs[0].dirty());
        app.close_doc(0);
        assert!(app.docs.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
