//! Los atajos de teclado que se pueden cambiar (Ajustes → Atajos). Los de
//! fábrica están en `App::shortcut`; los cambiados van en los ajustes
//! (`[keys]`, nombre de la orden → «Ctrl+Shift+K», o "" para ninguno) y
//! mandan sobre los de fábrica. Los menús enseñan el atajo que vale.

use crate::app::{Action, SideTab};
use crate::code::Goto;
use crate::show::Show;
use crate::tools::Tool;
use egui::{Key, Modifiers};
use std::collections::BTreeMap;
use std::sync::RwLock;

/// Una orden: su nombre (el del menú, en español), su atajo de fábrica y lo que hace.
pub struct Cmd {
    pub name: &'static str,
    pub keys: &'static str,
    pub action: fn() -> Action,
}

macro_rules! cmds {
    ($(($name:expr, $keys:expr, $act:expr)),* $(,)?) => {
        &[$(Cmd { name: $name, keys: $keys, action: || $act }),*]
    };
}

pub static COMMANDS: &[Cmd] = cmds![
    ("Nuevo archivo", "Ctrl+N", Action::NewFile),
    ("Abrir archivo…", "Ctrl+O", Action::OpenFileDialog),
    ("Abrir carpeta…", "Ctrl+Shift+O", Action::OpenFolderDialog),
    ("Abrir rápido", "Ctrl+P", Action::QuickOpen),
    ("Paleta de órdenes", "Ctrl+Shift+P", Action::Palette),
    ("Guardar", "Ctrl+S", Action::Save),
    ("Guardar como…", "Ctrl+Shift+S", Action::SaveAs),
    ("Guardar todo", "", Action::SaveAll),
    ("Imprimir…", "", Action::Export(crate::print::Export::Print)),
    ("Exportar a PDF…", "", Action::Export(crate::print::Export::Pdf)),
    ("Cerrar", "Ctrl+W", Action::CloseTab(usize::MAX)),
    ("Pestaña siguiente", "Ctrl+AvPág", Action::NextTab),
    ("Pestaña anterior", "Ctrl+RePág", Action::PrevTab),
    ("Ventana nueva", "Ctrl+Alt+N", Action::NewWindow),
    ("Procesos de Cid…", "", Action::Procs),
    ("Informe de diagnóstico…", "", Action::Diagnostics),
    ("Fusionar los conflictos…", "", Action::Merge),
    ("Guardar la disposición actual…", "", Action::LayoutSave),
    ("Línea de tiempo…", "", Action::Timeline),
    ("Resultados de la búsqueda en una pestaña", "", Action::SearchTab),
    ("Ajustes", "Ctrl+,", Action::Settings),
    ("Salir", "Ctrl+Q", Action::Quit),
    ("Pegar del historial…", "Ctrl+Alt+V", Action::PasteHistory),
    ("Buscar", "Ctrl+F", Action::Find),
    ("Reemplazar", "Ctrl+H", Action::Replace),
    ("Buscar el siguiente", "F3", Action::FindNext),
    ("Buscar el anterior", "Shift+F3", Action::FindPrev),
    ("Buscar en el proyecto…", "Ctrl+Shift+F", Action::FindInProject),
    ("Ir a la línea…", "Ctrl+G", Action::GotoLine),
    ("Comentar / descomentar", "Ctrl+/", Action::Tool(Tool::ToggleComment)),
    ("Borrar la línea", "Ctrl+Shift+K", Action::Tool(Tool::DeleteLine)),
    ("Subir la línea", "Alt+Arriba", Action::Tool(Tool::MoveUp)),
    ("Bajar la línea", "Alt+Abajo", Action::Tool(Tool::MoveDown)),
    ("Ampliar la selección", "Alt+Shift+Derecha", Action::ExpandSel(true)),
    ("Reducir la selección", "Alt+Shift+Izquierda", Action::ExpandSel(false)),
    ("MAYÚSCULAS", "Ctrl+Shift+U", Action::Tool(Tool::Upper)),
    ("minúsculas", "Ctrl+Shift+L", Action::Tool(Tool::Lower)),
    ("Dar formato al documento", "Ctrl+Shift+I", Action::FormatDoc),
    ("Plegar el bloque", "Ctrl+Shift+[", Action::Fold(true)),
    ("Desplegar el bloque", "Ctrl+Shift+]", Action::Fold(false)),
    ("Autocompletar", "Ctrl+Espacio", Action::Complete),
    ("Grabar una macro / parar", "Ctrl+Shift+R", Action::MacroRecord),
    ("Repetir la macro", "Ctrl+Shift+Y", Action::MacroPlay),
    ("Poner / quitar un marcador", "Ctrl+F2", Action::ToggleBookmark),
    ("Al marcador siguiente", "Shift+F2", Action::NextBookmark(true)),
    ("Al marcador anterior", "Ctrl+Shift+F2", Action::NextBookmark(false)),
    ("Ir a la definición", "F12", Action::Goto(Goto::Definition)),
    ("Ver la definición aquí", "Alt+F12", Action::Goto(Goto::Peek)),
    ("Ir a la declaración", "Ctrl+F12", Action::Goto(Goto::Declaration)),
    ("Buscar sus usos", "Shift+F12", Action::Goto(Goto::References)),
    ("Quién llama a esto", "Alt+Shift+H", Action::CallHierarchy(true)),
    ("A qué llama esto", "", Action::CallHierarchy(false)),
    ("Renombrar…", "F2", Action::RenameSymbol),
    ("Arreglos y refactorizaciones", "Ctrl+.", Action::CodeActions),
    ("Punto de parada", "F9", Action::ToggleBreakpoint(None)),
    ("Punto de parada con condición…", "Shift+F9", Action::EditBreakpoint),
    ("Ejecutar esta prueba", "", Action::RunTest(None)),
    ("Repetir o no esta prueba al guardar", "", Action::RetestHere),
    ("Ejecutar las pruebas del fichero", "", Action::RunFileTests),
    ("Ejecutar todas las pruebas del proyecto", "", Action::RunAllTests),
    ("Repetir las pruebas que fallaron", "", Action::RunFailedTests),
    ("Crear las pruebas de este fichero", "", Action::NewTests),
    ("Panel de pruebas", "", Action::ShowSide(SideTab::Tests)),
    ("Páginas y marcadores del PDF", "", Action::ShowSide(SideTab::Pdf)),
    ("Firmar el PDF", "", Action::PdfPickSignature),
    ("Ajustar las líneas largas", "Alt+Z", Action::ToggleWrap),
    ("Mostrar u ocultar el minimapa", "Ctrl+Alt+M", Action::ToggleShow(Show::Minimap, false)),
    ("Mostrar u ocultar la cabecera fija", "Ctrl+Alt+H", Action::ToggleShow(Show::Sticky, false)),
    ("Mostrar u ocultar la ruta y los símbolos", "Ctrl+Alt+R", Action::ToggleShow(Show::Crumbs, false)),
    ("Mostrar u ocultar las guías de sangría", "Ctrl+Alt+G", Action::ToggleShow(Show::Guides, false)),
    ("Mostrar u ocultar los paréntesis de colores", "Ctrl+Alt+B", Action::ToggleShow(Show::Rainbow, false)),
    ("Mostrar u ocultar las muestras de los colores", "", Action::ToggleShow(Show::Colors, false)),
    ("Mostrar u ocultar los caracteres invisibles", "Ctrl+Alt+U", Action::ToggleShow(Show::Unicode, false)),
    ("Mostrar u ocultar los tipos deducidos", "Ctrl+Alt+Y", Action::ToggleShow(Show::Hints, false)),
    ("Mostrar u ocultar los valores al depurar", "", Action::ToggleShow(Show::Values, false)),
    ("Mostrar u ocultar cuántas veces se usa cada función", "", Action::ToggleShow(Show::RefCounts, false)),
    ("Mostrar u ocultar las marcas de git", "", Action::ToggleShow(Show::GitGutter, false)),
    ("Mostrar u ocultar el autor de cada línea", "Ctrl+Alt+A", Action::ToggleShow(Show::Blame, false)),
    ("Sugerir o no palabras al escribir", "Ctrl+Alt+W", Action::ToggleShow(Show::Words, false)),
    ("Sugerir o no los esqueletos", "Ctrl+Alt+S", Action::ToggleShow(Show::Snippets, false)),
    ("Encender o apagar las sugerencias de la IA", "Ctrl+Alt+I", Action::ToggleShow(Show::Ai, false)),
    ("Ver u ocultar los archivos ocultos", "", Action::ToggleHidden),
    ("Volver a leer la carpeta del explorador", "", Action::RefreshExplorer),
    ("Agente de IA: añadir lo elegido a la conversación", "Alt+K", Action::AgentAsk(crate::agent::AiAsk::Add)),
    ("IA: editar aquí lo elegido…", "Ctrl+I", Action::AiInline),
    ("IA: revisar mis cambios", "", Action::AiReview),
    ("Proyecto nuevo con IA…", "", Action::NewProject),
    ("Preparar el proyecto para el agente", "", Action::PrepareProject),
    ("¿Está listo para Cid?", "", Action::ProjectReady),
    ("Probar el programa del proyecto", "", Action::RunProject),
    ("Agente de IA: enseñarle una captura del programa", "", Action::ShotProgram),
    ("IA: nota siguiente de la revisión", "", Action::AiNote(crate::aireview::NoteAct::Next(true))),
    ("IA: escribir el mensaje del commit", "", Action::AiCommitMessage(false)),
    ("Terminal: a la orden anterior", "Ctrl+Shift+Arriba", Action::TermJump(true)),
    ("Terminal: a la orden siguiente", "Ctrl+Shift+Abajo", Action::TermJump(false)),
    ("Terminal: copiar la salida de la orden", "", Action::TermCopyOutput(None)),
    ("IA: arreglar la orden de la terminal que ha fallado", "", Action::AiFixOrder(None)),
    ("IA: explicar lo que dice la terminal", "", Action::AiTerminal(true)),
    ("IA: arreglar el error de la terminal", "", Action::AiTerminal(false)),
    ("Agente de IA: su cambio siguiente", "", Action::AiMark(crate::aimarks::MarkAct::Next(true))),
    ("Agente de IA: conservar este cambio suyo", "", Action::AiMark(crate::aimarks::MarkAct::Keep)),
    ("Agente de IA: deshacer este cambio suyo", "", Action::AiMark(crate::aimarks::MarkAct::Undo)),
    ("Agente de IA: conservar todos sus cambios del fichero", "", Action::AiMark(crate::aimarks::MarkAct::KeepAll)),
    ("Agente de IA: explicar lo elegido", "", Action::AgentAsk(crate::agent::AiAsk::Explain)),
    ("Agente de IA: arreglar lo elegido", "", Action::AgentAsk(crate::agent::AiAsk::Fix)),
    ("Agente de IA: mejorar lo elegido", "", Action::AgentAsk(crate::agent::AiAsk::Improve)),
    ("Agente de IA: escribir pruebas de lo elegido", "", Action::AgentAsk(crate::agent::AiAsk::Tests)),
    ("Vista previa", "Ctrl+Shift+V", Action::TogglePreview),
    ("Vista partida", "Ctrl+\\", Action::ToggleSplit),
    ("Mostrar u ocultar la barra lateral", "Ctrl+B", Action::ToggleSidebar),
    ("Mostrar u ocultar la terminal", "Ctrl+J", Action::ToggleTerminal),
    ("Explorador", "Ctrl+Shift+E", Action::ShowSide(SideTab::Explorer)),
    ("Esquema del fichero", "Ctrl+Shift+N", Action::ShowSide(SideTab::Outline)),
    ("Pestañas abiertas", "Ctrl+Shift+T", Action::ShowSide(SideTab::Tabs)),
    ("Git", "Ctrl+Shift+G", Action::ShowSide(SideTab::Git)),
    ("Panel del agente de IA", "Ctrl+Shift+A", Action::ToggleAgent),
];

static OVERRIDES: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// Los atajos cambiados (al cargar y al guardar los ajustes).
pub fn set(map: &BTreeMap<String, String>) {
    if let Ok(mut o) = OVERRIDES.write() {
        if *o != *map {
            *o = map.clone();
        }
    }
}

/// El atajo que vale para una orden (el cambiado o el de fábrica).
pub fn current(name: &str, default: &str) -> String {
    OVERRIDES.read().ok().and_then(|o| o.get(name).cloned()).unwrap_or_else(|| default.to_string())
}

/// Lo que enseña un menú junto a la orden.
pub fn hint(name: &str, default: &str) -> String {
    if default.is_empty() && !COMMANDS.iter().any(|c| c.name == name) {
        return String::new();
    }
    current(name, default)
}

fn key_text(key: Key) -> &'static str {
    match key {
        // Con palabras: las flechas no están en la letra de la interfaz.
        Key::ArrowUp => "Arriba",
        Key::ArrowDown => "Abajo",
        Key::ArrowLeft => "Izquierda",
        Key::ArrowRight => "Derecha",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Equals => "=",
        Key::Backtick => "`",
        Key::Semicolon => ";",
        Key::Space => "Espacio",
        Key::PageDown => "AvPág",
        Key::PageUp => "RePág",
        Key::Delete => "Supr",
        Key::Insert => "Insert",
        Key::Home => "Inicio",
        Key::End => "Fin",
        Key::Enter => "Intro",
        Key::Tab => "Tab",
        k => k.name(),
    }
}

/// «Ctrl+Alt+Shift+K». Sin modificadores solo valen las teclas F.
pub fn combo(key: Key, m: Modifiers) -> Option<String> {
    let ctrl = m.ctrl || m.command;
    let fkey = key.name().starts_with('F') && key.name().len() > 1 && key.name()[1..].chars().all(|c| c.is_ascii_digit());
    if !ctrl && !m.alt && !fkey {
        return None;
    }
    let mut s = String::new();
    if ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    s.push_str(key_text(key));
    Some(s)
}

/// Lo que se hace con una combinación pulsada, si se ha cambiado algún atajo:
/// `Some(Some(a))`, la orden a la que se ha dado; `Some(None)`, un atajo de
/// fábrica que ya no vale (se deja pasar sin hacer nada); `None`, lo de siempre.
pub fn lookup(pressed: &str, term: bool) -> Option<Option<Action>> {
    let o = OVERRIDES.read().ok()?;
    if o.is_empty() {
        return None;
    }
    if let Some(c) = COMMANDS.iter().find(|c| o.get(c.name).is_some_and(|k| k == pressed)) {
        // En la terminal sus teclas son suyas, menos para salir de ella.
        if term && !matches!((c.action)(), Action::ToggleTerminal) {
            return None;
        }
        return Some(Some((c.action)()));
    }
    if COMMANDS.iter().any(|c| c.keys == pressed && o.get(c.name).is_some_and(|k| k != pressed)) {
        return Some(None);
    }
    None
}

/// Otra orden que ya usa esa combinación.
pub fn taken_by(pressed: &str, except: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|c| c.name != except && current(c.name, c.keys) == pressed).map(|c| c.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_and_overrides() {
        let m = Modifiers { ctrl: true, shift: true, ..Default::default() };
        assert_eq!(combo(Key::K, m).as_deref(), Some("Ctrl+Shift+K"));
        assert_eq!(combo(Key::K, Modifiers::NONE), None);
        assert_eq!(combo(Key::F12, Modifiers::NONE).as_deref(), Some("F12"));
        // Los nombres no se repiten.
        let mut names: Vec<_> = COMMANDS.iter().map(|c| c.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), COMMANDS.len());
        let mut map = BTreeMap::new();
        map.insert("Borrar la línea".to_string(), "Ctrl+D".to_string());
        set(&map);
        assert!(matches!(lookup("Ctrl+D", false), Some(Some(Action::Tool(Tool::DeleteLine)))));
        assert!(matches!(lookup("Ctrl+Shift+K", false), Some(None)));
        assert!(lookup("Ctrl+S", false).is_none());
        assert_eq!(hint("Borrar la línea", "Ctrl+Shift+K"), "Ctrl+D");
        set(&BTreeMap::new());
    }
}
