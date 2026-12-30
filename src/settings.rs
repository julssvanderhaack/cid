//! Los ajustes, en ~/.config/cid/settings.toml. Se guardan al momento.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Cuántas veces se han guardado los ajustes, y lo último guardado: con
/// varias ventanas, las demás lo recogen de aquí (ver `App::sync_settings`).
static SAVES: AtomicU64 = AtomicU64::new(0);
static LAST: Mutex<Option<String>> = Mutex::new(None);

pub const RECENT_MAX: usize = 12;

/// Lo que el usuario ha decidido para una carpeta.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// Compilar y pasar las pruebas al acabar cada turno del agente (sin contestar: no).
    pub check: Option<bool>,
    /// Con qué orden (vacía: la que se deduce del proyecto).
    pub check_cmd: String,
    /// Cómo se ejecuta el programa (vacía: lo mismo).
    pub run_cmd: String,
    /// Guardar cada turno bueno en la rama `cid/…`.
    pub commits: bool,
    /// Al acabar cada turno, ejecutar el programa sin que se vea, para enseñar
    /// el antes y el después (ver `snaps.rs`).
    pub shots: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub font_size: f32,
    pub ui_font_size: f32,
    pub corner_radius: f32,
    pub sidebar: bool,
    pub sidebar_width: f32,
    pub terminal_height: f32,
    pub ignore_case: bool,
    /// Ajustar las líneas largas al ancho en vez de desplazarlas.
    pub wrap: bool,
    /// La tipografía del editor y la de la interfaz (vacío: las que trae Cid).
    pub font: String,
    pub ui_font: String,
    /// Volver a abrir lo de la última vez, con lo que estaba sin guardar.
    pub restore_session: bool,
    /// Guardar una copia de cada fichero al guardarlo (el historial local).
    pub local_history: bool,
    /// Preguntar si se confía en una carpeta antes de arrancar lo que puede
    /// ejecutar código suyo (servidores de lenguaje, formato al guardar).
    pub ask_trust: bool,
    /// Las carpetas de confianza (y todo lo que hay dentro).
    pub trusted_folders: Vec<String>,
    /// El teclado del editor como en Vim (modos Normal, Insertar y Visual).
    pub vim: bool,
    /// Ofrecer los esqueletos (if, switch, for…) en las sugerencias al escribir.
    pub suggest_snippets: bool,
    /// Sacar solas las sugerencias de palabras al escribir (si no, con Ctrl+Espacio).
    pub suggest_words: bool,
    /// Las sugerencias de la IA al escribir código (el botón de la barra de abajo)
    /// y el modelo con el que se piden («haiku» si está vacío).
    pub ai_suggest: bool,
    pub ai_suggest_model: String,
    /// Con las sugerencias encendidas, proponer también el cambio siguiente
    /// en otras líneas (solo con Claude, que se queda abierto para ello).
    pub ai_next_edit: bool,
    /// El modelo de Claude para las preguntas sueltas: editar en el sitio, el
    /// mensaje del commit… (vacío: sonnet).
    pub ai_quick_model: String,
    /// GitHub Copilot: su CLI (vacío: la del `PATH`), el modelo de la
    /// conversación y el de las sugerencias al escribir (vacío: el de la cuenta).
    pub copilot_cli: String,
    pub copilot_model: String,
    pub copilot_suggest_model: String,
    /// OpenCode y Codex: su CLI (vacío: la del `PATH`) y el modelo de la
    /// conversación (vacío: el que tengan configurado).
    pub opencode_cli: String,
    pub opencode_model: String,
    pub codex_cli: String,
    pub codex_model: String,
    /// Gemini, por Antigravity (`agy`) o por Gemini CLI: lo mismo.
    pub antigravity_cli: String,
    pub antigravity_model: String,
    pub gemini_cli: String,
    pub gemini_model: String,
    /// Cerrar solos los paréntesis, corchetes, llaves y comillas.
    pub auto_pairs: bool,
    /// Quitar los espacios del final de las líneas al guardar.
    pub trim_on_save: bool,
    /// La columna del margen derecho (0: no se dibuja).
    pub margin: u32,
    /// El idioma de la interfaz: "es" o "en".
    pub lang: String,
    /// La terminal se abre en la carpeta del fichero activo (y no en la del proyecto).
    pub terminal_in_file_dir: bool,
    // Lo que se puede quitar si molesta.
    pub minimap: bool,
    /// Ver en el explorador los ficheros y carpetas que empiezan por punto.
    pub show_hidden: bool,
    /// El orden del explorador: «name», «date» o «kind», y si va al revés.
    pub explorer_sort: String,
    pub explorer_sort_reverse: bool,
    /// Qué información se ve a la derecha en cada fila: «date» (fecha y hora),
    /// «size» (tamaño) o «none» (nada).
    pub explorer_info: String,
    pub indent_guides: bool,
    pub sticky_header: bool,
    pub breadcrumbs: bool,
    pub css_colors: bool,
    pub git_gutter: bool,
    pub inline_blame: bool,
    /// Las pistas de tipos del servidor de lenguaje, al final de la línea.
    pub inlay_hints: bool,
    /// Al depurar, los valores de las variables junto al código.
    pub debug_values: bool,
    /// Cada pareja de paréntesis de un color.
    pub rainbow: bool,
    /// Marcar los caracteres invisibles, los de dirección y las letras que engañan.
    pub unicode_marks: bool,
    /// «N referencias» al final de la línea de cada función (servidor de lenguaje).
    pub ref_counts: bool,
    /// La vista previa al lado va a la parte donde está el cursor.
    pub preview_follow: bool,
    /// El tamaño de la vista previa (1: el normal); el último elegido es
    /// con el que se abren las siguientes.
    pub preview_zoom: f32,
    /// El tamaño con el que se ven las notas (1: el normal), para todas.
    pub note_zoom: f32,
    /// La imagen con la que se firman los PDF (la última elegida).
    pub pdf_signature: Option<String>,
    /// El nombre que se pone en los comentarios de los PDF.
    pub pdf_author: String,
    /// Cambiar a la vez la etiqueta de apertura y la de cierre.
    pub linked_tags: bool,
    pub emmet: bool,
    pub autosave: bool,
    pub format_on_save: bool,
    /// El panel de agentes (Claude): sin él no aparece su icono.
    pub agent_panel: bool,
    /// Guardar los ficheros antes de lanzar una tarea.
    pub save_before_task: bool,
    /// Un aviso del escritorio al acabar una tarea larga (si Cid no está delante).
    pub notify_tasks: bool,
    /// Los ficheros nuevos del explorador salen con su plantilla.
    pub templates: bool,
    /// La licencia de la cabecera (SPDX: «MIT», «GPL-3.0-or-later»); vacía, sin cabecera.
    pub license: String,
    // Claude: modelo («» el de la CLI), permisos, contexto, programa y ancho del panel.
    pub agent_model: String,
    pub agent_permission: String,
    /// Cuánto piensa Claude: «» (lo de la CLI), «low», «medium», «high», «xhigh» o «max».
    pub agent_effort: String,
    /// La última instrucción dada a Claude queda fija arriba de la conversación
    /// mientras se lee su respuesta, y cuántas líneas se ven de ella.
    pub agent_pin_prompt: bool,
    pub agent_pin_lines: u8,
    /// La carpeta de la última vez: en ella se abre Cid si no se lanza desde una terminal.
    pub last_root: String,
    /// El nivel de GNATcoverage: «stmt», «stmt+decision» o «stmt+mcdc».
    pub coverage_level: String,
    pub agent_context: bool,
    /// Al acabar, Claude propone el mensaje siguiente (en gris, en la caja).
    pub agent_next_prompt: bool,
    /// Darle al agente las herramientas de PDF de Cid (`cid --mcp-pdf`).
    pub agent_pdf_tools: bool,
    /// Guardar lo que haya sin guardar antes de mandarle un mensaje al agente.
    pub agent_save: bool,
    /// Permitir solas las órdenes que solo miran (ver `agentsafe.rs`).
    pub agent_auto_read: bool,
    /// Un aviso del escritorio cuando acaba o pide algo (si Cid no está delante).
    pub agent_notify: bool,
    /// Marcar en el editor lo que ha cambiado, para conservarlo o deshacerlo.
    pub agent_hunks: bool,
    /// Una foto del proyecto (con git, sin tocar la rama) en cada mensaje.
    pub agent_checkpoints: bool,
    /// Darle lo que sabe el editor: errores, usos, renombrar, pruebas (`cid --mcp-editor`).
    pub agent_editor_tools: bool,
    /// Y que use el programa que está haciendo: pulsar y escribir en él (ver `drive.rs`).
    pub agent_drive: bool,
    /// La tarjeta al acabar cada turno: qué ha cambiado, comprobarlo, probarlo…
    pub agent_turn_card: bool,
    /// Guardar el plan aprobado y marcar sus objetivos (ver `plan.rs`).
    pub agent_plan: bool,
    /// Ofrecer apuntar en CLAUDE.md o AGENTS.md lo que se le corrige.
    pub agent_memory: bool,
    pub agent_cli: String,
    pub agent_width: f32,
    /// El ancho de la columna del chat paralelo.
    pub side_chat_width: f32,
    /// El agente de la barra: «» Claude, «copilot» GitHub Copilot,
    /// «opencode» OpenCode, «codex» Codex, «antigravity» y «gemini» Gemini; si no, el
    /// id de uno de agentes.json. Solo trabaja uno: el elegido es también el
    /// que da las sugerencias al escribir.
    pub agent_active: String,
    /// Las conexiones remotas (ssh).
    pub remotes: Vec<crate::remote::RemoteConn>,
    /// Las disposiciones de los paneles guardadas con nombre.
    pub layouts: Vec<crate::layouts::Layout>,
    /// Los atajos cambiados: nombre de la orden → «Ctrl+Shift+K» ("" = ninguno).
    pub keys: std::collections::BTreeMap<String, String>,
    /// Lo de cada carpeta (su ruta entera): comprobar los turnos del agente, cómo se ejecuta…
    pub projects: std::collections::BTreeMap<String, Project>,
    /// El corrector ortográfico y su diccionario.
    pub spell_check: bool,
    pub spell_lang: String,
    /// La impresora de `lp` (vacío: la de por defecto).
    pub printer: String,
    /// Lo último elegido al imprimir: el papel (A4, A3, A5, Carta, Legal),
    /// apaisado, a doble cara (0 no, 1 borde largo, 2 borde corto), en color
    /// y con qué tema se imprime lo que pinta Cid (el código, Markdown…).
    pub print_paper: String,
    pub print_landscape: bool,
    pub print_duplex: u8,
    pub print_color: bool,
    pub print_theme: String,
    /// El orden de los botones de la barra de arriba y de los de abajo a la
    /// izquierda (vacío: el de siempre; ver `chrome::TOP_BUTTONS`).
    pub top_buttons: Vec<String>,
    pub bottom_buttons: Vec<String>,
    /// El adaptador DAP (vacío: gdb -i dap) y lo último depurado.
    pub debug_adapter: String,
    pub debug_last: String,
    /// El botón de las notas en la barra lateral.
    pub notes: bool,
    /// Los botones de la barra de arriba: "icon", "text" o "both".
    pub toolbar_style: String,
    /// El logo de arriba a la izquierda: "both", "icon" o "text".
    pub logo_style: String,
    /// La posición del menú de Cid en la barra superior: "left" o "right".
    pub cid_menu_position: String,
    /// Los botones de la ventana: "gnome_caja", "cid", "windows", "classic", "macos", "winxp", "gnome", "kde" u "omarchy".
    pub window_buttons: String,
    /// La posición de los botones de la ventana: "left", "right" o "hidden".
    pub window_buttons_position: String,
    /// El de la 0.6 (cid, gnome, kde, win11, winxp, omarchy): se pasa a `window_buttons` al leerlo.
    #[serde(skip_serializing)]
    pub win_buttons: String,
    /// Qué pone F11 a pantalla completa: "window" (todo) o "editor" (solo el editor, la vista partida y la terminal).
    pub f11_mode: String,
    /// En «solo el editor», dejar también la barra del agente.
    pub f11_agent: bool,
    /// Los colores de las pestañas: código, cabeceras y documentos («#rrggbb»; vacío: los del tema).
    pub tab_colors: [String; 3],
    /// El botón de ejecutar / compilar / depurar en la barra de arriba.
    pub run_button: bool,
    pub recent_files: Vec<String>,
    pub recent_folders: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "CWP".into(),
            font_size: 14.0,
            ui_font_size: 14.0,
            corner_radius: 6.0,
            sidebar: true,
            sidebar_width: 270.0,
            terminal_height: 260.0,
            ignore_case: true,
            wrap: false,
            font: String::new(),
            ui_font: String::new(),
            restore_session: true,
            local_history: true,
            ask_trust: true,
            trusted_folders: Vec::new(),
            auto_pairs: true,
            trim_on_save: false,
            margin: 0,
            lang: "es".into(),
            terminal_in_file_dir: false,
            minimap: true,
            show_hidden: true,
            explorer_sort: "name".into(),
            explorer_sort_reverse: false,
            explorer_info: "date".into(),
            indent_guides: true,
            sticky_header: true,
            breadcrumbs: true,
            css_colors: true,
            git_gutter: true,
            inline_blame: false,
            inlay_hints: true,
            debug_values: true,
            rainbow: true,
            unicode_marks: true,
            ref_counts: true,
            preview_follow: true,
            preview_zoom: 1.0,
            note_zoom: 1.0,
            pdf_signature: None,
            pdf_author: String::new(),
            linked_tags: true,
            emmet: true,
            autosave: false,
            format_on_save: false,
            agent_panel: true,
            save_before_task: true,
            notify_tasks: true,
            templates: true,
            license: String::new(),
            agent_model: String::new(),
            agent_permission: "acceptEdits".into(),
            agent_effort: String::new(),
            agent_pin_prompt: true,
            agent_pin_lines: 3,
            last_root: String::new(),
            coverage_level: "stmt+decision".into(),
            agent_context: true,
            agent_next_prompt: true,
            agent_pdf_tools: true,
            agent_save: true,
            agent_auto_read: true,
            agent_notify: true,
            agent_hunks: true,
            agent_checkpoints: true,
            agent_editor_tools: true,
            agent_drive: true,
            agent_turn_card: true,
            agent_plan: true,
            agent_memory: true,
            agent_cli: String::new(),
            agent_width: 420.0,
            side_chat_width: 380.0,
            agent_active: String::new(),
            remotes: Vec::new(),
            layouts: Vec::new(),
            keys: Default::default(),
            projects: Default::default(),
            spell_check: false,
            spell_lang: crate::spell::lang_default(),
            printer: String::new(),
            print_paper: "A4".into(),
            print_landscape: false,
            print_duplex: 0,
            print_color: true,
            print_theme: "White".into(),
            top_buttons: Vec::new(),
            bottom_buttons: Vec::new(),
            debug_adapter: String::new(),
            debug_last: String::new(),
            notes: true,
            toolbar_style: "icon".into(),
            vim: false,
            suggest_snippets: true,
            suggest_words: true,
            ai_suggest: false,
            ai_suggest_model: "haiku".into(),
            ai_next_edit: true,
            ai_quick_model: String::new(),
            copilot_cli: String::new(),
            copilot_model: String::new(),
            copilot_suggest_model: String::new(),
            opencode_cli: String::new(),
            opencode_model: String::new(),
            codex_cli: String::new(),
            codex_model: String::new(),
            antigravity_cli: String::new(),
            antigravity_model: String::new(),
            gemini_cli: String::new(),
            gemini_model: String::new(),
            logo_style: "both".into(),
            window_buttons: "gnome_caja".into(),
            window_buttons_position: "right".into(),
            win_buttons: String::new(),
            f11_mode: "window".into(),
            f11_agent: true,
            tab_colors: Default::default(),
            run_button: true,
            recent_files: vec![],
            recent_folders: vec![],
            cid_menu_position: "left".into(),
        }
    }
}

fn path() -> Option<PathBuf> {
    // Cada prueba empieza con los de fábrica y no deja nada para las demás.
    if cfg!(test) {
        return None;
    }
    Some(crate::sys::config_base()?.join("cid").join("settings.toml"))
}

impl Settings {
    pub fn load() -> Self {
        let s: Settings = match path().and_then(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t))) {
            Some((p, t)) => toml::from_str(&t).unwrap_or_else(|e| {
                // Un fichero que no se entiende no se pierde: el próximo
                // guardado lo sustituiría por los valores de fábrica.
                let bad = crate::fsutil::keep_bad(&p);
                eprintln!("cid: {}: {e}", p.display());
                if let Some(bad) = bad {
                    eprintln!("cid: se ha guardado una copia en {}", bad.display());
                }
                Settings::default()
            }),
            None => Settings::default(),
        };
        s.clamped()
    }

    /// Cuántas veces se han guardado (en cualquier ventana).
    pub fn saves() -> u64 {
        SAVES.load(Ordering::Relaxed)
    }

    /// Los últimos ajustes guardados por cualquier ventana de este proceso.
    pub fn latest() -> Option<Self> {
        let text = LAST.lock().ok()?.clone()?;
        toml::from_str::<Settings>(&text).ok().map(Settings::clamped)
    }

    #[cfg(test)]
    pub fn clamped_for_test(self) -> Self {
        self.clamped()
    }

    fn clamped(self) -> Self {
        let mut s = self;
        if !s.win_buttons.is_empty() {
            s.window_buttons = crate::winbtn::from_old_key(&s.win_buttons).to_string();
            s.win_buttons.clear();
        }
        crate::keys::set(&s.keys);
        // Un número roto a mano (nan, inf) vuelve al de fábrica: `clamp` lo
        // dejaría pasar y un tamaño de letra «nan» rompe el dibujo.
        let d = Settings::default();
        let fix = |v: f32, def: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        s.font_size = fix(s.font_size, d.font_size, 8.0, 40.0);
        s.ui_font_size = fix(s.ui_font_size, d.ui_font_size, 10.0, 24.0);
        s.corner_radius = fix(s.corner_radius, d.corner_radius, 0.0, 16.0);
        s.sidebar_width = fix(s.sidebar_width, d.sidebar_width, 160.0, 700.0);
        s.terminal_height = fix(s.terminal_height, d.terminal_height, 80.0, 1200.0);
        s.preview_zoom = crate::preview::clamp_zoom(s.preview_zoom);
        s.note_zoom = crate::preview::clamp_zoom(s.note_zoom);
        s.agent_width = fix(s.agent_width, d.agent_width, 200.0, 2000.0);
        s.side_chat_width = fix(s.side_chat_width, d.side_chat_width, 200.0, 2000.0);
        s
    }

    pub fn save(&self) {
        crate::keys::set(&self.keys);
        if let Some(p) = path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(t) = toml::to_string_pretty(self) {
                let _ = crate::fsutil::write_atomic(&p, t.as_bytes());
                if let Ok(mut last) = LAST.lock() {
                    *last = Some(t);
                }
                SAVES.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn add_recent(list: &mut Vec<String>, item: &str) {
        list.retain(|x| x != item);
        list.insert(0, item.to_string());
        list.truncate(RECENT_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn cid_menu_defaults_to_left_for_existing_settings() {
        let settings: Settings = toml::from_str("theme = 'CWP'").unwrap();
        assert_eq!(settings.cid_menu_position, "left");
    }
}
