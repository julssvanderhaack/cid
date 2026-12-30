//! Todo lo que se le puede pedir a la ventana: un menú, un atajo, la paleta, un
//! botón, el agente… Las acciones van agrupadas por el área que las hace, cada
//! una en su fichero (`files.rs`, `windows.rs`…): al añadir una hay que decir
//! de quién es, y ahí se escribe lo que hace.

use super::{App, SideTab};
use egui::Pos2;
use std::path::PathBuf;

/// El `enum Action` entero y a qué área toca cada una.
macro_rules! actions {
    ($($(#[$am:meta])* $area:ident { $($(#[$m:meta])* $name:ident $(($($t:ty),*))?),* $(,)? })*) => {
        #[derive(Clone, Debug)]
        #[allow(clippy::enum_variant_names)] // («code action» lo llama así el LSP)
        pub enum Action {
            $($($(#[$m])* $name $(($($t),*))?,)*)*
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Area {
            $($(#[$am])* $area,)*
        }

        impl Action {
            fn area(&self) -> Area {
                match self {
                    $($(Action::$name { .. })|* => Area::$area,)*
                }
            }
        }

        #[cfg(test)]
        const ALL: &[(Area, &str)] = &[$($((Area::$area, stringify!($name)),)*)*];
    };
}

actions! {
    /// Los ficheros: abrir, guardar, el explorador, las versiones de antes.
    Files {
        NewFile,
        /// Plantillas… (menú de Cid).
        Templates,
        OpenFileDialog,
        OpenFolderDialog,
        OpenPath(PathBuf),
        OpenAt(PathBuf, usize, usize),
        OpenFolder(PathBuf),
        QuickOpen,
        OpenLink(String),
        /// Confiar (o no) en la carpeta del proyecto.
        TrustFolder(bool),
        ClearRecent,
        Save,
        SaveAs,
        SaveAsPath(u64, PathBuf, bool),
        SaveAll,
        SaveAgain(u64),
        SaveElsewhere(u64),
        /// Por qué no se guardó (o no se subió) y qué se puede hacer.
        ShowFault(u64),
        SavePatch(String),
        Export(crate::print::Export),
        /// Exportar a ese fichero (elegido en la ventanita).
        ExportTo(crate::print::Export, PathBuf),
        Reload,
        ReloadDoc(u64),
        KeepMine(u64),
        CompareDisk(u64),
        SetEol(bool),
        SetEncoding(u8),
        ReopenLatin1,
        HexView,
        EncodingMenu(Pos2),
        LocalHistory,
        HistoryPick(PathBuf),
        HistoryCompare(PathBuf),
        HistoryRestore(PathBuf),
        /// La línea de tiempo del fichero.
        Timeline,
        TimelineCommit(String),
        TimelineCompare(String),
        TimelineRestore(String),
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
        /// Vuelve a leer las carpetas del explorador (lo cambiado desde fuera).
        RefreshExplorer,
        ToggleHidden,
        /// El orden del explorador (por nombre, fecha o tipo).
        SetExplorerSort(crate::explorer::SortBy),
        ToggleExplorerSortReverse,
        /// Qué información se ve en cada fila del explorador.
        SetExplorerInfo(crate::explorer::ExplorerInfo),
    }
    /// Las pestañas y las ventanas: pasar de una a otra, moverlas, cerrarlas y salir.
    Windows {
        /// Lo de dentro, con el sitio que tenga ahora la pestaña de ese id (los
        /// menús de una pestaña: mientras están abiertos las pestañas pueden
        /// cerrarse o moverse, y el sitio de entonces sería el de otra).
        ForTab(u64, Box<Action>),
        Activate(usize),
        NextTab,
        PrevTab,
        CloseTab(usize),
        /// Por el id del fichero, no por su sitio: mientras se pregunta, otra
        /// pestaña puede cerrarse o moverse y el sitio sería el de otro.
        ForceClose(u64),
        SaveAndClose(u64),
        CloseOthers(usize),
        /// Lleva la pestaña a otra ventana (la del número) o a una nueva.
        MoveTab(usize, Option<u64>),
        /// Otra ventana de Cid, con la misma carpeta.
        NewWindow,
        CloseWindow,
        ForceCloseWindow,
        SaveAllAndCloseWindow,
        Quit,
        ForceQuit,
        SaveAllAndQuit,
        /// Las disposiciones con nombre.
        LayoutApply(usize),
        LayoutSave,
        LayoutDelete(usize),
    }
    /// Lo que se ve: paneles, tamaños, temas, vistas previas y los diálogos de Cid.
    View {
        Settings,
        About,
        /// El explorador de procesos.
        Procs,
        /// El informe de diagnóstico, en una pestaña para revisarlo.
        Diagnostics,
        Palette,
        CloseDialog,
        Stats,
        ToggleSidebar,
        ShowSide(SideTab),
        ToggleFullscreen,
        KeyF11(bool),
        Zoom(i32),
        TogglePreview,
        SplitPreview,
        ToggleSplit,
        SplitWith(usize),
        ToggleWrap,
        /// Encender o apagar algo del menú «Mostrar» (y si viene del menú, que
        /// vuelva a abrirse para seguir).
        ToggleShow(crate::show::Show, bool),
        SetTheme(String),
        PickFont(bool),
        SetFont(bool, String),
        SetLang(String),
    }
    /// Escribir: deshacer, copiar, buscar, ir a un sitio, comparar textos.
    Edit {
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        Delete,
        SelectAll,
        CopyText(String),
        /// Seleccionar todo en un visor.
        ViewSelectAll(crate::viewsel::Target),
        /// La imagen del visor, al portapapeles.
        CopyImage(PathBuf),
        /// El historial de lo copiado / pegar uno de él.
        PasteHistory,
        PasteClip(String),
        Find,
        Replace,
        FindNext,
        FindPrev,
        FindInProject,
        /// Los resultados de Buscar en el proyecto, en una pestaña.
        SearchTab,
        GotoLine,
        GotoLineN(usize),
        PickLanguage,
        SetLanguage(usize),
        Complete,
        InsertSnippet(String),
        EditSnippets,
        /// Ampliar (true) o reducir la selección.
        ExpandSel(bool),
        Tool(crate::tools::Tool),
        Fold(bool),
        FoldAll(bool),
        ToggleBookmark,
        NextBookmark(bool),
        ClearBookmarks,
        MacroRecord,
        MacroPlay,
        SpellReplace(usize, usize, String),
        SpellAdd(String),
        Compare,
        CompareWith(crate::diff::Compare),
        PickCompare(crate::diff::Side),
        CompareSides(crate::diff::Side, crate::diff::Side),
    }
    /// El código: lo que sabe el servidor de lenguaje, el formato y git.
    Code {
        Goto(crate::code::Goto),
        RenameSymbol,
        CodeActions,
        RunCodeAction(usize),
        ShowProblems,
        /// La jerarquía de llamadas: true, quién llama; false, a quién llama.
        CallHierarchy(bool),
        FormatDoc,
        Git(crate::git::GitOp),
        /// Fusionar a tres bandas los conflictos del fichero.
        Merge,
    }
    /// Lo que se lanza: tareas, el programa, las pruebas, el depurador y las terminales.
    Launch {
        Tasks,
        RunTask(String, String),
        RerunTask,
        AskTask,
        StopTask,
        RunFile(crate::run::RunKind),
        RunInTerminal(String, std::path::PathBuf),
        /// Lo de la tarjeta del turno, desde la paleta.
        RunProject,
        KeyF5(bool),
        AskDebug,
        DebugStart(String),
        /// Depurar con esta configuración (de launch.json), quizá tras una tarea.
        DebugWith(Box<crate::debug::DebugCfg>, Option<String>),
        DebugStop,
        DebugCmd(&'static str),
        ToggleBreakpoint(Option<usize>),
        /// El de la línea del cursor, con su condición.
        EditBreakpoint,
        /// Ejecutar la prueba de esa línea (o la del cursor) / las del fichero.
        RunTest(Option<usize>),
        RunFileTests,
        /// El panel Pruebas: todas, las que fallaron, las de un fichero o una.
        RunAllTests,
        RunFailedTests,
        RunTestIn(PathBuf, Option<String>),
        /// Repetir al guardar, o dejar de hacerlo: las de un fichero, una, o la del cursor.
        Retest(PathBuf, Option<String>),
        RetestHere,
        RescanTests,
        NewTests,
        ToggleTestFile(PathBuf),
        /// Pasar las pruebas midiendo la cobertura (con la herramienta n, o
        /// preguntando si hay varias), mostrarla u ocultarla, y el nivel de gnatcov.
        RunCoverage(Option<usize>),
        /// Instalar la herramienta de cobertura que falta, y medir.
        ToggleCoverage,
        /// El informe de cobertura en HTML, en el navegador.
        OpenCoverageHtml,
        SetCoverageLevel(String),
        ToggleTerminal,
        NewTerminal,
        TermCopy,
        /// A la orden de antes (o a la siguiente); copiar lo que escribió una.
        TermJump(bool),
        TermCopyOutput(Option<u64>),
        TermPaste,
    }
    /// El lector de PDF.
    Pdf {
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
    }
    /// El agente y las preguntas sueltas a la IA.
    Agent {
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
        /// Un enlace de la conversación con el agente (ver `links.rs`).
        OpenAgentLink(String),
        /// Preguntar a Claude por lo elegido en el editor.
        AgentAsk(crate::agent::AiAsk),
        /// Deshacer lo que Claude cambió desde ese mensaje de la conversación.
        AgentRewind(usize),
        /// La pestaña de los cambios del agente, en ese fichero.
        AgentShowChange(PathBuf),
        /// Añadir un fichero a la conversación con Claude.
        AgentAttach(PathBuf),
        /// En la revisión de un cambio de Claude se ha decidido algo.
        ReviewDecided,
        /// El mensaje del commit, con la IA (true: el de enmendar).
        AiCommitMessage(bool),
        /// Lo que ha fallado en la Salida, una prueba o la terminal (explicar o arreglar).
        AiFixOutput,
        AiFixTest(PathBuf, String),
        AiTerminal(bool),
        AiFixOrder(Option<u64>),
        /// Editar lo elegido con la IA, aquí mismo.
        AiInline,
        /// Revisar los cambios que van al commit, y qué hacer con una nota.
        AiReview,
        AiNote(crate::aireview::NoteAct),
        /// Conservar, deshacer o recorrer lo que ha cambiado el agente.
        AiMark(crate::aimarks::MarkAct),
        NewProject,
        /// La guía para el agente (`AGENTS.md`) en la carpeta abierta.
        PrepareProject,
        /// ¿Está listo para Cid?
        ProjectReady,
        ShotProgram,
        /// Encender o apagar las sugerencias de la IA al escribir código.
        ToggleAiSuggest,
    }
    /// Las notas y la agenda.
    Notes {
        /// En la nota abierta, ir a ese bloque (un título, desde Navegar).
        NoteGoto(usize),
        NewNote,
        OpenNote(PathBuf),
        DeleteNote(PathBuf),
        NoteCmd(crate::rich::Cmd),
        NewNoteFolder(PathBuf),
        NewNoteIn(PathBuf),
        RenameNoteFolder(PathBuf),
        DeleteNoteFolder(PathBuf),
        MoveNote(PathBuf, PathBuf),
        /// Elegir ficheros que importar a esa carpeta de notas, e importarlos.
        AskImportNotes(PathBuf),
        ImportNotes(Vec<PathBuf>),
        /// Una tarea de una nota, desde la agenda: marcar o desmarcar.
        ToggleNoteTask(PathBuf, usize),
        DayNote(String),
        /// Ver ese día en la agenda.
        AgendaDay(String),
        AskEvent(String),
        EventNote(u64),
        DeleteEvent(u64),
        ToggleEvent(u64),
        EditEvent(u64),
    }
    /// Las sesiones remotas.
    Remote {
        RemoteMenu,
        RemoteConnect(usize),
        RemoteConnectHost(String),
        RemoteConnectWith(crate::remote::RemoteConn),
        RemoteBrowse(crate::remote::RemoteConn, String),
        RemoteOpen(crate::remote::RemoteConn, String),
        RemoteTerminal(crate::remote::RemoteConn, String),
        RemoteSettings,
    }
}

impl App {
    /// Hace una acción: se la pasa al área que la tiene.
    pub fn run(&mut self, action: Action, ctx: &egui::Context) {
        match action.area() {
            Area::Files => self.run_files(action, ctx),
            Area::Windows => self.run_windows(action, ctx),
            Area::View => self.run_view(action, ctx),
            Area::Edit => self.run_edit(action, ctx),
            Area::Code => self.run_code(action, ctx),
            Area::Launch => self.run_launch(action, ctx),
            Area::Pdf => self.run_pdf(action, ctx),
            Area::Agent => self.run_agent(action, ctx),
            Area::Notes => self.run_notes(action, ctx),
            Area::Remote => self.run_remote(action, ctx),
        }
    }
}

/// Una acción apuntada a un área que no la sabe hacer: falta escribirla allí.
pub(super) fn missing(a: &Action) {
    debug_assert!(false, "falta lo que hace {a:?}");
    crate::diag::note(crate::diag::Area::Cid, crate::diag::Level::Error, "Una acción que no hace nada", &[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada acción se hace en el fichero de su área, y en ninguno más: con el
    /// despacho repartido, el compilador ya no avisa de la que falta.
    #[test]
    fn cada_accion_en_su_area() {
        let files = [
            (Area::Files, include_str!("files.rs")),
            (Area::Windows, include_str!("windows.rs")),
            (Area::View, include_str!("view.rs")),
            (Area::Edit, include_str!("edit.rs")),
            (Area::Code, include_str!("code.rs")),
            (Area::Launch, include_str!("launch.rs")),
            (Area::Pdf, include_str!("pdf.rs")),
            (Area::Agent, include_str!("agent.rs")),
            (Area::Notes, include_str!("notes.rs")),
            (Area::Remote, include_str!("remote.rs")),
        ];
        for (area, text) in files {
            // Los brazos del `match`, que empiezan todos en la misma columna.
            let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("            Action::")).map(|l| l.split("=>").next().unwrap_or(l)).collect();
            let done: Vec<&str> =
                heads.iter().flat_map(|l| l.split("Action::").skip(1)).map(|n| n.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("")).collect();
            for (a, name) in ALL {
                assert_eq!(done.contains(name), *a == area, "{name}, en {area:?}");
            }
        }
    }
}
