//! El dibujo de la ventana: la barra de arriba a
//! todo lo ancho (el logo con su menú, guardar/deshacer/rehacer, F11 y
//! minimizar/maximizar/cerrar), la fila de pestañas, el riel y la barra
//! lateral (explorador, pestañas, navegar, esqueletos y Buscar), el editor o
//! el visor, la terminal de abajo y la línea de estado.

use crate::i18n::tr;
use crate::app::{release_focus, Action, App, Focus, SideTab, APP_NAME};
use crate::complete::SHOWN;
use crate::dialogs::{Menu, MenuItem};
use crate::editor::{editor_ui, handle_event, EdCx};
use crate::theme::{alpha, mix};
use crate::widgets::{outline_button, button, checkbox, draw_icon, elide, field, icon_button, mono, text_w, ui_bold, ui_font, Icon, Look};
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Key, Rect, Sense, Stroke, Ui, ViewportCommand};

/// Un esqueleto del panel: los del usuario y los del programa.
struct Sn {
    label: String,
    body: String,
    own: bool,
}

/// La pestaña «Depurar» entre las de abajo.
const DEBUG_TAB: usize = usize::MAX;

/// Qué se ha quitado en un documento grande.
pub const BIG_NOTE: &str =
    "Archivo grande: sin coloreado, plegado, símbolos, marcas de git, corrector, autocompletado del servidor, vista previa ni formato y recorte al guardar";

fn minimize(ctx: &egui::Context) {
    if !crate::sys::hypr_minimize() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

fn toggle_maximized(ctx: &egui::Context, maximized: bool) {
    if !crate::sys::hypr_toggle_maximized() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
}

impl App {
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.momentum_skip.clear();
        { let _t = crate::prof::t("begin_frame"); self.begin_frame(&ctx); }
        self.clips_begin(&ctx);
        { let _t = crate::prof::t("apply_visuals"); self.apply_visuals(&ctx); }
        { let _t = crate::prof::t("window_state"); self.window_state(&ctx); }
        { let _t = crate::prof::t("poll_lsp"); self.poll_lsp(); }
        { let _t = crate::prof::t("session_tick"); self.session_tick(); }
        { let _t = crate::prof::t("git_tick"); self.git_tick(); }
        { let _t = crate::prof::t("handle_keys"); self.handle_keys(&ctx); }

        let lk = self.look();
        let t = lk.t.clone();
        let s = lk.size;
        let full = ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, t.bg);
        self.resize_edges(ui, full);
        // Con F11 en «solo el editor»: ni barras ni paneles; el editor (con la
        // vista partida y la terminal) ocupa toda la pantalla.
        if self.zen {
            // Con la barra del agente, si se pidió en Ajustes y está abierta.
            let agent_w = if self.settings.f11_agent && self.settings.agent_panel && self.agent.open { self.settings.agent_width.min(full.width() - 300.0).max(260.0) } else { 0.0 };
            // La barra de abajo sí se ve (con el botón para salir de F11).
            let status_h = (s * 2.0).round();
            let status = Rect::from_min_max(pos2(full.left(), full.bottom() - status_h), full.max);
            let mut main = Rect::from_min_max(full.min, pos2(full.right(), status.top()));
            // La barra lateral, si se abre con su botón (o Ctrl+B): con los iconos.
            if self.zen_side {
                let rail_w = (s * 3.3).round();
                let rail = Rect::from_min_max(main.min, pos2(main.left() + rail_w, main.bottom()));
                let side_w = self.settings.sidebar_width.min(main.width() - rail_w - 200.0).max(120.0);
                let side = Rect::from_min_max(pos2(rail.right(), main.top()), pos2(rail.right() + side_w, main.bottom()));
                self.rail(ui, rail, &lk);
                ui.painter().vline(rail.right(), rail.y_range(), Stroke::new(1.0, t.border));
                self.side_panel(ui, side, &lk);
                main.min.x = side.right();
            }
            main.max.x -= agent_w;
            let mut agent_rect = Rect::from_min_max(pos2(main.right(), full.top()), pos2(full.right(), status.top()));
            let side_rect = (agent_w > 0.0).then(|| self.side_chat_rect(&mut main, &mut agent_rect)).flatten();
            self.agent_rect = (agent_w > 0.0).then_some(agent_rect);
            { let _t = crate::prof::t("main_area"); self.main_area(ui, main, &lk); }
            if agent_w > 0.0 {
                self.agent_panel(ui, agent_rect, &lk);
                if let Some(r) = side_rect {
                    self.side_chat(ui, r, agent_rect, &lk);
                }
            }
            { let _t = crate::prof::t("status_bar"); self.status_bar(ui, status, &lk); }
            { let _t = crate::prof::t("completion_popup"); self.completion_popup(ui, full, &lk); }
            { let _t = crate::prof::t("draw_code_tips"); self.draw_code_tips(ui, full, &lk); }
            self.draw_menu(ui, full);
            self.draw_dialog(ui, full);
            for a in std::mem::take(&mut self.actions) {
                self.run(a, &ctx);
            }
            self.clips_end(&ctx);
            self.own_keys = self.menu.is_none() && self.dialog.is_none() && ctx.memory(|m| m.focused().is_none());
            return;
        }

        let top_h = (s * 2.9).round();
        let status_h = (s * 2.0).round();
        let rail_w = (s * 3.3).round();
        let side_tab = self.side_shown();
        // Las pestañas empiezan en el hueco de la barra de arriba; la fila de
        // debajo, a todo lo ancho, sale solo con las que ya no caben ahí (lo
        // que se midió el fotograma anterior). Con las de la barra lateral, ni una.
        let side_tabs = self.settings.sidebar && side_tab == SideTab::Tabs;
        let tabs_h = if side_tabs || self.top_tabs >= self.docs.len() { 0.0 } else { (s * 2.7).round() };
        let top = Rect::from_min_max(full.min, pos2(full.right(), full.top() + top_h));
        let tabs = Rect::from_min_max(pos2(full.left(), top.bottom()), pos2(full.right(), top.bottom() + tabs_h));
        let status = Rect::from_min_max(pos2(full.left(), full.bottom() - status_h), full.max);
        let body = Rect::from_min_max(pos2(full.left(), tabs.bottom()), pos2(full.right(), status.top()));
        let rail = Rect::from_min_max(body.min, pos2(body.left() + rail_w, body.bottom()));
        let side_w = if self.settings.sidebar { self.settings.sidebar_width.min(body.width() - rail_w - 200.0).max(120.0) } else { 0.0 };
        let side = Rect::from_min_max(pos2(rail.right(), body.top()), pos2(rail.right() + side_w, body.bottom()));
        let mut main = Rect::from_min_max(pos2(side.right(), body.top()), body.max);
        // La barra de los agentes, a la derecha.
        let agent_w = if self.settings.agent_panel && self.agent.open { self.settings.agent_width.min(main.width() - 300.0).max(260.0) } else { 0.0 };
        let mut agent_rect = Rect::from_min_max(pos2(main.right() - agent_w, body.top()), body.max);
        main.max.x -= agent_w;
        let side_rect = (agent_w > 0.0).then(|| self.side_chat_rect(&mut main, &mut agent_rect)).flatten();
        self.agent_rect = (agent_w > 0.0).then_some(agent_rect);

        self.tab_rects = vec![Rect::NOTHING; self.docs.len()];
        { let _t = crate::prof::t("top_bar"); self.top_bar(ui, top, &lk); }
        if tabs_h > 0.0 {
            { let _t = crate::prof::t("tab_bar"); self.tab_bar(ui, tabs, &lk); }
        }
        if !side_tabs {
            let zones = [top, tabs];
            self.tab_dragging(ui, &zones[..if tabs_h > 0.0 { 2 } else { 1 }], &lk);
        }
        { let _t = crate::prof::t("rail"); self.rail(ui, rail, &lk); }
        if self.settings.sidebar {
            self.side_panel(ui, side, &lk);
        }
        ui.painter().hline(full.x_range(), top.bottom(), Stroke::new(1.0, t.border));
        if tabs_h > 0.0 {
            ui.painter().hline(full.x_range(), tabs.bottom(), Stroke::new(1.0, t.border));
        }
        ui.painter().vline(rail.right(), rail.y_range(), Stroke::new(1.0, t.border));

        { let _t = crate::prof::t("main_area"); self.main_area(ui, main, &lk); }
        if agent_w > 0.0 {
            self.agent_panel(ui, agent_rect, &lk);
            let grip = Rect::from_min_max(pos2(agent_rect.left() - 3.0, agent_rect.top()), pos2(agent_rect.left() + 3.0, agent_rect.bottom()));
            let r = ui.interact(grip, Id::unique("agent-grip"), Sense::drag());
            if r.hovered() || r.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if r.dragged() {
                self.settings.agent_width = (self.settings.agent_width - r.drag_delta().x).clamp(280.0, 900.0);
            }
            if r.drag_stopped() {
                self.settings.save();
            }
            if let Some(r) = side_rect {
                self.side_chat(ui, r, agent_rect, &lk);
            }
        }
        { let _t = crate::prof::t("status_bar"); self.status_bar(ui, status, &lk); }
        { let _t = crate::prof::t("completion_popup"); self.completion_popup(ui, full, &lk); }
        { let _t = crate::prof::t("code_tips"); self.draw_code_tips(ui, full, &lk); }
        self.draw_menu(ui, full);
        self.draw_dialog(ui, full);

        for a in std::mem::take(&mut self.actions) {
            self.run(a, &ctx);
        }
        self.clips_end(&ctx);
        self.own_keys = self.menu.is_none() && self.dialog.is_none() && ctx.memory(|m| m.focused().is_none());
    }

    /// El fichero que se ve es código de un lenguaje reconocido.
    pub fn is_code(&self) -> bool {
        self.doc().is_some_and(|d| !d.is_media() && d.syn.syntax != self.syn.plain)
    }

    /// El fichero que se ve es código de verdad (no texto, Markdown ni una
    /// nota): ahí van las sugerencias de la IA.
    pub fn is_ai_code(&self) -> bool {
        self.doc().is_some_and(|d| {
            let name = self.syn.name(d.syn.syntax).to_lowercase();
            !d.is_media() && d.note.is_none() && d.pdf.is_none() && d.diff.is_none() && d.syn.syntax != self.syn.plain && !name.contains("markdown") && !name.contains("latex") && name != "plain text"
        })
    }

    /// Las sugerencias de la IA están encendidas para lo que se ve. Las da
    /// el agente elegido (Claude o Copilot: solo trabaja una IA); con otro
    /// de `agentes.json`, que no sabe, quedan en pausa.
    pub fn ai_on(&self) -> bool {
        self.settings.ai_suggest && self.is_ai_code() && self.agent.suggests()
    }

    /// Lo que se ve tiene por dónde navegar: código, una nota (sus títulos) o
    /// un volcado de visor_pv (sus secciones).
    pub fn has_outline(&self) -> bool {
        self.is_code() || self.doc().is_some_and(|d| d.note.is_some() || (d.syn.fp && !d.is_media()))
    }

    /// El panel de la barra lateral que se ve: Navegar solo existe con un
    /// fichero de código o una nota, y Esqueletos con código; si no, queda el explorador.
    pub fn side_shown(&self) -> SideTab {
        match self.side {
            SideTab::Outline if !self.has_outline() => SideTab::Explorer,
            SideTab::Snippets if !self.is_code() => SideTab::Explorer,
            SideTab::Notes if !self.settings.notes => SideTab::Explorer,
            SideTab::Pdf if !self.doc().is_some_and(|d| d.pdf.is_some()) => SideTab::Explorer,
            other => other,
        }
    }

    /// Sin la barra de título del sistema, los bordes de la ventana la redimensionan.
    fn resize_edges(&mut self, ui: &mut Ui, full: Rect) {
        let ctx = ui.ctx();
        let (max, fs) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        if max || fs {
            return;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let m = 5.0;
        let (l, r, tp, b) = (p.x < full.left() + m, p.x > full.right() - m, p.y < full.top() + m, p.y > full.bottom() - m);
        use egui::viewport::ResizeDirection as D;
        let dir = match (l, r, tp, b) {
            (true, _, true, _) => Some((D::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((D::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((D::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((D::SouthEast, CursorIcon::ResizeNwSe)),
            (true, ..) => Some((D::West, CursorIcon::ResizeHorizontal)),
            (_, true, ..) => Some((D::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((D::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((D::South, CursorIcon::ResizeVertical)),
            _ => None,
        };
        if let Some((d, icon)) = dir {
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    // ---- la barra de arriba ----

    /// Las herramientas de edición, para el menú del logo y el del editor.
    pub fn tools_menu(&self) -> Vec<MenuItem> {
        use crate::tools::Tool as T;
        let text = self.doc().is_some_and(|d| !d.is_media());
        let mut items = vec![
            MenuItem::new("Comentar / descomentar", "Ctrl+/", Action::Tool(T::ToggleComment)),
            MenuItem::new("Subir la línea", "Alt+Arriba", Action::Tool(T::MoveUp)).sep(),
            MenuItem::new("Bajar la línea", "Alt+Abajo", Action::Tool(T::MoveDown)),
            MenuItem::new("Borrar la línea", "Ctrl+Shift+K", Action::Tool(T::DeleteLine)),
            MenuItem::new("Unir las líneas", "", Action::Tool(T::JoinLines)),
            MenuItem::new("Ordenar las líneas", "", Action::Tool(T::SortLines)).sep(),
            MenuItem::new("Ordenarlas al revés", "", Action::Tool(T::SortReverse)),
            MenuItem::new("Quitar las repetidas", "", Action::Tool(T::Unique)),
            MenuItem::new("MAYÚSCULAS", "Ctrl+Shift+U", Action::Tool(T::Upper)).sep(),
            MenuItem::new("minúsculas", "Ctrl+Shift+L", Action::Tool(T::Lower)),
            MenuItem::new("Tipo Título", "", Action::Tool(T::Title)),
            MenuItem::new("Quitar los espacios finales", "", Action::Tool(T::TrimTrailing)).sep(),
            MenuItem::new("Sangría: tabuladores → espacios", "", Action::Tool(T::TabsToSpaces)),
            MenuItem::new("Sangría: espacios → tabuladores", "", Action::Tool(T::SpacesToTabs)),
            MenuItem::new("Insertar la fecha y la hora", "", Action::Tool(T::InsertDate)).sep(),
            MenuItem::new("Estadísticas del documento", "", Action::Stats),
            MenuItem::new("Grabar una macro / parar", "Ctrl+Shift+R", Action::MacroRecord).sep(),
            MenuItem::new("Repetir la macro", "Ctrl+Shift+Y", Action::MacroPlay),
        ];
        for it in &mut items {
            it.enabled = text;
        }
        items
    }

    /// El menú del botón «Edición» de la barra de arriba.
    /// El menú «Mostrar»: lo que se enciende y se apaga, con su atajo.
    pub fn show_menu(&self, at: egui::Pos2) -> Menu {
        let mut items: Vec<MenuItem> = crate::show::ALL
            .iter()
            .map(|(sh, label, cmd, keys, sep)| {
                let mut it = MenuItem::new(cmd, keys, Action::ToggleShow(*sh, true)).check(sh.get(&self.settings));
                it.label = tr(label).into_owned();
                if *sep {
                    it = it.sep();
                }
                it
            })
            .collect();
        items.push(MenuItem::new("Más en Ajustes…", "", Action::Settings).sep());
        Menu::new(at, items)
    }

    pub fn edit_menu(&self, at: egui::Pos2) -> Menu {
        use crate::tools::Tool as T;
        let text = self.doc().is_some_and(|d| !d.is_media());
        let sub = |label: &str, items: Vec<MenuItem>| MenuItem::sub(label, if text { items } else { vec![] });
        Menu::new(
            at,
            vec![
                MenuItem::new("Ir a la línea…", "Ctrl+G", Action::GotoLine).enabled(text),
                MenuItem::new("Comentar / descomentar", "Ctrl+/", Action::Tool(T::ToggleComment)).enabled(text),
                MenuItem::new("Dar formato al documento", "Ctrl+Shift+I", Action::FormatDoc).enabled(self.doc().is_some_and(|d| !d.is_media() && d.path.is_some())),
                sub(
                    "Líneas",
                    vec![
                        MenuItem::new("Subir la línea", "Alt+Arriba", Action::Tool(T::MoveUp)),
                        MenuItem::new("Bajar la línea", "Alt+Abajo", Action::Tool(T::MoveDown)),
                        MenuItem::new("Borrar la línea", "Ctrl+Shift+K", Action::Tool(T::DeleteLine)),
                        MenuItem::new("Unir las líneas", "", Action::Tool(T::JoinLines)),
                        MenuItem::new("Ordenar las líneas", "", Action::Tool(T::SortLines)).sep(),
                        MenuItem::new("Ordenarlas al revés", "", Action::Tool(T::SortReverse)),
                        MenuItem::new("Quitar las repetidas", "", Action::Tool(T::Unique)),
                        MenuItem::new("Quitar los espacios finales", "", Action::Tool(T::TrimTrailing)).sep(),
                    ],
                )
                .sep(),
                sub(
                    "Mayúsculas y minúsculas",
                    vec![
                        MenuItem::new("MAYÚSCULAS", "Ctrl+Shift+U", Action::Tool(T::Upper)),
                        MenuItem::new("minúsculas", "Ctrl+Shift+L", Action::Tool(T::Lower)),
                        MenuItem::new("Tipo Título", "", Action::Tool(T::Title)),
                    ],
                ),
                sub(
                    "Sangría",
                    vec![
                        MenuItem::new("Tabuladores → espacios", "", Action::Tool(T::TabsToSpaces)),
                        MenuItem::new("Espacios → tabuladores", "", Action::Tool(T::SpacesToTabs)),
                    ],
                ),
                sub("Plegar y marcadores", self.fold_menu()),
                sub(
                    "Macros",
                    vec![
                        MenuItem::new(if self.macro_rec.is_some() { "Parar la grabación" } else { "Grabar una macro" }, "Ctrl+Shift+R", Action::MacroRecord),
                        MenuItem::new("Repetir la macro", "Ctrl+Shift+Y", Action::MacroPlay).enabled(!self.macro_last.is_empty()),
                    ],
                ),
                MenuItem::new("Insertar la fecha y la hora", "", Action::Tool(T::InsertDate)).sep().enabled(text),
                MenuItem::new("Estadísticas del documento", "", Action::Stats).enabled(text),
                MenuItem::new("Tareas…", "F5", Action::Tasks).sep(),
                MenuItem::new("Depurar…", "", Action::AskDebug),
            ],
        )
    }

    /// Plegar y los marcadores.
    pub fn fold_menu(&self) -> Vec<MenuItem> {
        let text = self.doc().is_some_and(|d| !d.is_media());
        let mut items = vec![
            MenuItem::new("Plegar el bloque", "Ctrl+Shift+[", Action::Fold(true)),
            MenuItem::new("Desplegar el bloque", "Ctrl+Shift+]", Action::Fold(false)),
            MenuItem::new("Plegar todo", "", Action::FoldAll(true)),
            MenuItem::new("Desplegar todo", "", Action::FoldAll(false)),
            MenuItem::new("Poner / quitar un marcador", "Ctrl+F2", Action::ToggleBookmark).sep(),
            MenuItem::new("Al marcador siguiente", "Shift+F2", Action::NextBookmark(true)),
            MenuItem::new("Al marcador anterior", "Ctrl+Shift+F2", Action::NextBookmark(false)),
            MenuItem::new("Quitar todos los marcadores", "", Action::ClearBookmarks),
        ];
        for it in &mut items {
            it.enabled = text;
        }
        items
    }

    pub fn logo_menu(&self, at: egui::Pos2) -> Menu {
        let recent_files: Vec<MenuItem> = self
            .settings
            .recent_files
            .iter()
            .map(|p| MenuItem::new(&short_path(p), "", Action::OpenPath(p.into())))
            .collect();
        let mut recent = recent_files;
        let mut first = true;
        for p in &self.settings.recent_folders {
            let mut it = MenuItem::new(&format!("{}/", short_path(p)), "carpeta", Action::OpenFolder(p.into()));
            if first && !recent.is_empty() {
                it = it.sep();
            }
            first = false;
            recent.push(it);
        }
        if !recent.is_empty() {
            recent.push(MenuItem::new("Vaciar la lista", "", Action::ClearRecent).sep());
        }
        Menu::new(
            at,
            vec![
                MenuItem::new("Nuevo archivo", "Ctrl+N", Action::NewFile),
                MenuItem::new("Plantillas…", "", Action::Templates),
                MenuItem::new("Ventana nueva", "Ctrl+Alt+N", Action::NewWindow),
                MenuItem::new("Abrir archivo…", "Ctrl+O", Action::OpenFileDialog),
                MenuItem::new("Abrir carpeta…", "Ctrl+Shift+O", Action::OpenFolderDialog),
                MenuItem::new("Proyecto nuevo con IA…", "", Action::NewProject),
                MenuItem::new("Preparar el proyecto para el agente", "", Action::PrepareProject),
                MenuItem::new("¿Está listo para Cid?", "", Action::ProjectReady),
                MenuItem::sub("Recientes", recent),
                MenuItem::new("Recargar del disco", "", Action::Reload).sep().enabled(self.doc().is_some_and(|d| d.path.is_some())),
                MenuItem::new("Historial local…", "", Action::LocalHistory).enabled(self.doc().is_some_and(|d| d.path.is_some() && !d.is_media())),
                MenuItem::new("Línea de tiempo…", "", Action::Timeline).enabled(self.doc().is_some_and(|d| d.path.is_some() && !d.is_media())),
                MenuItem::sub(
                    "Imprimir y exportar",
                    if self.doc().is_some_and(|d| d.diff.is_none()) {
                        let mut v = vec![
                            MenuItem::new("Imprimir…", "", Action::Export(crate::print::Export::Print)),
                            MenuItem::new("Exportar a PDF…", "", Action::Export(crate::print::Export::Pdf)),
                        ];
                        if self.doc().is_some_and(|d| !d.is_media() || d.note.is_some()) {
                            v.push(MenuItem::new("Exportar a HTML", "", Action::Export(crate::print::Export::Html)));
                        }
                        if self.doc().is_some_and(|d| d.note.is_some()) {
                            v.push(MenuItem::new("Exportar a Markdown", "", Action::Export(crate::print::Export::Markdown)));
                        }
                        v
                    } else {
                        vec![]
                    },
                ),
                MenuItem::new("Comparar…", "", Action::Compare).enabled(self.doc().is_some_and(|d| !d.is_media())),
                MenuItem::new("Sesiones remotas (SSH)…", "", Action::RemoteMenu).sep(),
                MenuItem::sub("Disposiciones", self.layouts_menu()),
                MenuItem::new("Procesos de Cid…", "", Action::Procs),
                MenuItem::new("Informe de diagnóstico…", "", Action::Diagnostics),
                MenuItem::new("Ajustes", "Ctrl+,", Action::Settings),
                MenuItem::new(&format!("Acerca de {APP_NAME}"), "", Action::About).sep(),
                MenuItem::new("Cerrar la ventana", "", Action::CloseWindow).enabled(!self.others.is_empty()),
                MenuItem::new("Salir", "Ctrl+Q", Action::Quit),
            ],
        )
    }

    fn top_bar(&mut self, ui: &mut Ui, bar: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let ctx = ui.ctx().clone();
        // Arrastrar la barra mueve la ventana; el doble clic la maximiza.
        let drag = ui.interact(bar, Id::unique("topbar"), Sense::click_and_drag());
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if drag.double_clicked() {
            toggle_maximized(&ctx, maximized);
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let h = (bar.height() - 10.0).round();
        let y = bar.top() + 5.0;

        // El logo y su menú.
        let name_w = text_w(ui.painter(), &crate::i18n::tr("Cid"), ui_bold(s * 1.08));
        // Icono y texto, solo el icono o solo el texto (Ajustes → Apariencia).
        let (show_icon, show_text) = match self.settings.logo_style.as_str() {
            "icon" => (true, false),
            "text" => (false, true),
            _ => (true, true),
        };
        let lw = if show_icon { h + 6.0 } else { 6.0 } + if show_text { name_w + 8.0 } else { 0.0 } + 22.0;
        // Los botones pueden ocupar el extremo izquierdo, el derecho o no mostrarse.
        let style = crate::winbtn::Style::from_key(&self.settings.window_buttons);
        let position = crate::winbtn::Position::from_key(&self.settings.window_buttons_position);
        let menu_right = self.settings.cid_menu_position == "right";
        let toolbar_right = match position {
            crate::winbtn::Position::Right => bar.right() - style.width() - 18.0,
            crate::winbtn::Position::Left | crate::winbtn::Position::Hidden => bar.right() - 6.0,
        };
        let toolbar_left = if position == crate::winbtn::Position::Left {
            bar.left() + style.width() + 8.0
        } else {
            bar.left() + 6.0
        };
        let logo_left = if menu_right {
            (toolbar_right - lw).max(toolbar_left)
        } else {
            toolbar_left
        };
        let limit = if menu_right {
            logo_left - 8.0
        } else {
            toolbar_right
        };
        let logo = Rect::from_min_size(pos2(logo_left, y), vec2(lw, h));
        let resp = ui.interact(logo, Id::unique("logo"), Sense::click());
        let open = self.menu.is_some();
        if resp.hovered() || open {
            ui.painter().rect_filled(logo, lk.radius.min(h * 0.5), t.raised);
        }
        let side = h * 0.82;
        if show_icon {
            draw_icon(ui.painter(), Rect::from_center_size(pos2(logo.left() + 6.0 + h * 0.5, logo.center().y), vec2(side, side)), Icon::Logo, t.accent, t.vnc);
        }
        if show_text {
            let tx = logo.left() + if show_icon { h + 8.0 } else { 12.0 };
            ui.painter().text(pos2(tx, logo.center().y), Align2::LEFT_CENTER, tr("Cid"), ui_bold(s * 1.08), t.fg);
        }
        draw_icon(ui.painter(), Rect::from_center_size(pos2(logo.right() - 13.0, logo.center().y + 1.0), vec2(11.0, 11.0)), Icon::ChevronDown, t.muted, t.muted);
        if resp.clicked() {
            self.menu = Some(self.logo_menu(pos2(logo.left(), bar.bottom() + 2.0)));
        }

        let repaint = ctx.clone();
        let show_restore = crate::sys::hypr_maximized(&mut self.hypr_address, ctx.input(|i| i.focused), maximized, move || repaint.request_repaint());
        let pressed = crate::winbtn::window_buttons(ui, bar, style, position, t, show_restore);
        match pressed {
            // Con más ventanas abiertas cierra solo esta; si no, es salir.
            Some(crate::winbtn::Btn::Close) => self.actions.push(Action::CloseWindow),
            Some(crate::winbtn::Btn::Maximize) => toggle_maximized(&ctx, maximized),
            Some(crate::winbtn::Btn::Minimize) => minimize(&ctx),
            None => {}
        }
        // Junto al logo: Edición, guardar, deshacer y rehacer, y la vista.
        let (has, dirty, can_undo, can_redo, previewable, previewing, text) = match self.doc() {
            Some(d) => (
                true,
                (!d.is_media() && !d.temp && (d.buf.dirty() || d.path.is_none())) || d.dirty(),
                d.buf.can_undo() || d.pdf.as_ref().is_some_and(|p| p.can_undo()),
                d.buf.can_redo() || d.pdf.as_ref().is_some_and(|p| p.can_redo()),
                d.can_preview(),
                if d.office { !d.reading } else { d.preview.is_some() || d.sheet.is_some() } || (d.is_tex() && self.split.view == Some(crate::split::Split::Preview)),
                !d.is_media() || d.pdf.as_ref().is_some_and(|p| p.can_undo() || p.can_redo()),
            ),
            None => (false, false, false, false, false, false, false),
        };
        let bw = (h * 1.2).round();
        let mut x = if menu_right {
            toolbar_left
        } else {
            logo.right() + 8.0
        };
        // Cómo se ven: solo icono, solo texto, o los dos (Ajustes → Apariencia).
        let style = self.settings.toolbar_style.clone();
        let show_icon = style != "text";
        let show_text = style != "icon";
        let font = ui_font(s * 0.95);
        // Un botón; `menu` le pone la flecha. Devuelve (pulsado, su rectángulo).
        let tool = |ui: &mut Ui, x: &mut f32, icon: Icon, label: &str, tip: &str, enabled: bool, on: bool, menu: bool| -> (bool, Rect) {
            let label = tr(label);
            let tw = if show_text { text_w(ui.painter(), &label, font.clone()) } else { 0.0 };
            let mut w = match (show_icon, show_text) {
                (true, false) => bw,
                (false, _) => tw + 20.0,
                (true, true) => s * 1.2 + tw + 24.0,
            };
            if menu {
                w += if show_text { 14.0 } else { 10.0 };
            }
            let r = Rect::from_min_size(pos2(*x, y), vec2(w, h));
            *x += w + 3.0;
            if r.right() > limit {
                return (false, r);
            }
            let resp = ui.interact(r, Id::unique(("tool", label.as_ref())), if enabled { Sense::click() } else { Sense::hover() });
            let rad = lk.radius.min(h * 0.5);
            if on || (enabled && resp.hovered()) {
                ui.painter().rect_filled(r, rad, t.raised);
            }
            let color = if !enabled { mix(t.muted, t.bg, 0.55) } else if on { t.accent } else if resp.hovered() { t.fg } else { mix(t.fg, t.muted, 0.35) };
            let mut cx = r.left() + 10.0;
            if show_icon {
                let isz = s * 1.2;
                let ic = if show_text || menu { pos2(cx + isz * 0.5 - 2.0, r.center().y) } else { r.center() };
                draw_icon(ui.painter(), Rect::from_center_size(ic, vec2(isz, isz)), icon, color, color);
                cx += isz + 6.0;
            }
            if show_text {
                ui.painter().text(pos2(if show_icon { cx - 2.0 } else { cx }, r.center().y), Align2::LEFT_CENTER, &label, font.clone(), color);
            }
            if menu {
                draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 10.0, r.center().y + 1.0), vec2(s * 0.65, s * 0.65)), Icon::ChevronDown, color, color);
            }
            let clicked = resp.clicked();
            resp.on_hover_text(tr(tip));
            (clicked, r)
        };
        // En el orden elegido (Ajustes → Apariencia → Ventana y barras).
        let order = bar_order(&self.settings.top_buttons, TOP_BUTTONS);
        for key in order {
            match key {
                // Solo con un fichero que se edita como texto (no un PDF, una imagen, una nota…).
                "edit" if self.doc().is_some_and(|d| !d.is_media() && !d.office) => {
                    let (edit, er) = tool(ui, &mut x, Icon::Edit, "Edición", "Edición: líneas, mayúsculas, sangría, plegar, macros…", true, false, true);
                    if edit {
                        self.menu = Some(self.edit_menu(pos2(er.left(), bar.bottom() + 2.0)));
                    }
                }
                "save" => {
                    // Guardar, con la flecha para «Guardar como…» y «Guardar todo».
                    let (c, sr) = tool(ui, &mut x, Icon::Save, "Guardar", "Guardar (Ctrl+S) · la flecha: guardar como, guardar todo", has, false, true);
                    if c {
                        let arrow = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| p.x >= sr.right() - 20.0);
                        if arrow || !dirty {
                            let any = self.docs.iter().any(|d| d.dirty());
                            self.menu = Some(Menu::new(
                                pos2(sr.left(), bar.bottom() + 2.0),
                                vec![
                                    MenuItem::new("Guardar", "Ctrl+S", Action::Save).enabled(dirty),
                                    MenuItem::new("Guardar como…", "Ctrl+Shift+S", Action::SaveAs),
                                    MenuItem::new("Guardar todo", "", Action::SaveAll).enabled(any),
                                ],
                            ));
                        } else {
                            self.actions.push(Action::Save);
                        }
                    }
                }
                "print" => {
                    // Imprimir (también a PDF).
                    let printable = self.doc().is_some_and(|d| d.diff.is_none());
                    if tool(ui, &mut x, Icon::Print, "Imprimir", "Imprimir o guardar como PDF, con la vista de las hojas", printable, false, false).0 {
                        self.actions.push(Action::Export(crate::print::Export::Print));
                    }
                }
                "undo" => {
                    if tool(ui, &mut x, Icon::Undo, "Deshacer", "Deshacer (Ctrl+Z)", can_undo && text, false, false).0 {
                        self.actions.push(Action::Undo);
                    }
                }
                "redo" => {
                    if tool(ui, &mut x, Icon::Redo, "Rehacer", "Rehacer (Ctrl+Y)", can_redo && text, false, false).0 {
                        self.actions.push(Action::Redo);
                    }
                }
                "preview" if previewable => {
                    let (clicked, eye) = tool(ui, &mut x, Icon::Eye, "Vista previa", "Vista previa (Ctrl+Shift+V) · clic derecho: al lado", true, previewing, false);
                    if clicked {
                        self.actions.push(Action::TogglePreview);
                    }
                    // Solo el clic derecho (un widget encima del botón le robaría también el clic normal).
                    if eye.right() <= limit && ui.rect_contains_pointer(eye) && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary)) {
                        self.actions.push(Action::SplitPreview);
                    }
                }
                // Ejecutar (scripts) o compilar (C, Ada…), con su menú.
                "run" if self.settings.run_button => {
                    if let Some(plan) = self.run_plan() {
                        let (icon, label, tip) = if plan.script {
                            (Icon::Play, "Ejecutar", "Ejecutar o depurar este script (Ctrl+F5 · Ctrl+Shift+F5)")
                        } else {
                            (Icon::Hammer, "Compilar", "Compilar, ejecutar o depurar (Ctrl+F5 · Ctrl+Shift+F5)")
                        };
                        let (c, rr) = tool(ui, &mut x, icon, label, tip, true, false, true);
                        if c {
                            self.menu = self.run_menu(pos2(rr.left(), bar.bottom() + 2.0));
                        }
                    }
                }
                // En un PDF: firmar (con la imagen de siempre u otra).
                "sign" if self.doc().is_some_and(|d| !d.office && d.pdf.as_ref().is_some_and(|p| p.editable)) => {
                    let (c, fr) = tool(ui, &mut x, Icon::Edit, "Firmar", "Poner una firma (una imagen PNG o JPG) en el PDF", true, false, false);
                    if c {
                        match self.settings.pdf_signature.clone().filter(|p| std::path::Path::new(p).is_file()) {
                            Some(img) => {
                                let name = std::path::Path::new(&img).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                self.menu = Some(Menu::new(
                                    pos2(fr.left(), bar.bottom() + 2.0),
                                    vec![
                                        MenuItem::new(&format!("{} ({name})", tr("Usar mi firma")), "", Action::PdfSignature(img.into())),
                                        MenuItem::new("Elegir otra imagen…", "", Action::PdfPickSignature),
                                    ],
                                ));
                            }
                            None => self.actions.push(Action::PdfPickSignature),
                        }
                    }
                }
                // En un PDF: anotar (la barra de herramientas) y el resto de herramientas.
                "annotate" if self.doc().is_some_and(|d| !d.office && d.pdf.as_ref().is_some_and(|p| p.editable)) => {
                    let on = self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.tools_bar);
                    if tool(ui, &mut x, Icon::Note, "Anotar", "Resaltar, comentar, dibujar, tachar, editar texto y medir", true, on, false).0 {
                        self.actions.push(Action::Pdf(crate::pdftools::PdfCmd::Tools));
                    }
                }
                "pdftools" if self.doc().is_some_and(|d| !d.office && d.pdf.as_ref().is_some_and(|p| p.editable)) => {
                    let (c, hr) = tool(ui, &mut x, Icon::Gear, "Herramientas", "Páginas, editar, reconocer texto, firmar con certificado, proteger, comparar…", true, false, true);
                    if c {
                        self.pdf_tools_menu(pos2(hr.left(), bar.bottom() + 2.0));
                    }
                }
                // En un PDF: exportarlo a Word y a otros formatos.
                "pdfexport" if self.doc().is_some_and(|d| !d.office && d.pdf.is_some()) => {
                    let (c, er) = tool(ui, &mut x, Icon::Export, "Exportar", "Exportar el PDF a Word, PowerPoint, texto, página web o imágenes", true, false, true);
                    if c {
                        self.pdf_export_menu(pos2(er.left(), bar.bottom() + 2.0));
                    }
                }
                // El «+» de las pestañas va tras la última (aquí arriba o en la
                // fila); solo sale como botón con la fila llena (desplazándose),
                // que deja su sitio a las flechas. Las de la barra lateral llevan el suyo.
                "new" => {
                    let side_tabs = self.settings.sidebar && self.side_shown() == SideTab::Tabs;
                    let tab_row = !side_tabs && self.top_tabs < self.docs.len();
                    if tab_row && self.tabs_overflow && tool(ui, &mut x, Icon::Plus, "Nuevo", "Nuevo archivo (Ctrl+N)", true, false, false).0 {
                        self.actions.push(Action::NewFile);
                    }
                }
                _ => {}
            }
        }
        // En el hueco que queda, las pestañas: las primeras que caben, por
        // orden; las demás pasan a la fila de debajo. Con las pestañas en la
        // barra lateral, el hueco se queda limpio.
        let side_tabs = self.settings.sidebar && self.side_shown() == SideTab::Tabs;
        let n = self.docs.len();
        let k = if side_tabs {
            n
        } else {
            let widths = self.tab_widths(ui.painter(), s);
            let start = x + 6.0;
            let avail = limit - start;
            let total: f32 = widths.iter().sum::<f32>() + 5.0 * n as f32;
            let k = if total + h <= avail {
                n
            } else {
                let mut used = 0.0;
                widths.iter().take_while(|w| {
                    used += *w + 5.0;
                    used - 5.0 <= avail
                }).count()
            };
            let clip = Rect::from_min_max(pos2(start, bar.top()), pos2(limit.max(start), bar.bottom()));
            let mut tx = start;
            for (i, w) in widths.iter().enumerate().take(k) {
                let r = Rect::from_min_size(pos2(tx, y), vec2(*w, h));
                self.draw_tab(ui, i, r, clip, bar.bottom(), lk);
                tx += w + 5.0;
            }
            if k == n && avail >= h {
                let plus = Rect::from_min_size(pos2(tx + 2.0, y), vec2(h, h));
                if icon_button(ui, plus, Id::unique("tab-new"), Icon::Plus, lk, false, true).on_hover_text(tr("Nuevo archivo (Ctrl+N)")).clicked() {
                    self.actions.push(Action::NewFile);
                }
            }
            k
        };
        if k != self.top_tabs {
            self.top_tabs = k;
            ctx.request_repaint();
        }
    }

    // ---- la fila de pestañas ----

    fn tab_menu(&self, i: usize, at: egui::Pos2) -> Menu {
        let n = self.docs.len();
        let id = self.docs[i].id;
        let on = |a: Action| Action::ForTab(id, Box::new(a));
        let path = self.docs[i].path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let mut items = Vec::new();
        // Una pestaña que no es la que se ve: abrirla, o abrirla al lado.
        if i != self.active {
            items.push(MenuItem::new("Abrir", "", on(Action::Activate(i))));
            items.push(MenuItem::new("Ver al lado", "", on(Action::SplitWith(i))));
        }
        items.extend([
            MenuItem::new("Cerrar", "Ctrl+W", on(Action::CloseTab(i))).sep(),
            MenuItem::new("Cerrar las demás", "", on(Action::CloseOthers(i))).enabled(n > 1),
            MenuItem::new("Comparar con la pestaña activa", "", Action::CompareWith(crate::diff::Compare::Tab(self.docs[i].id)))
                .enabled(i != self.active && !self.docs[i].is_media() && self.doc().is_some_and(|d| !d.is_media()))
                .sep(),
        ]);
        if !self.docs[i].is_media() {
            items.extend(self.compare_items(crate::diff::Side::Tab(self.docs[i].id)));
        }
        // A otra ventana de Cid (también arrastrándola fuera de esta).
        let mut windows = vec![MenuItem::new("A una ventana nueva", "", on(Action::MoveTab(i, None))).enabled(n > 1)];
        for (k, (id, name)) in self.others.iter().enumerate() {
            let mut it = MenuItem::new(name, "", on(Action::MoveTab(i, Some(*id))));
            if k == 0 {
                it = it.sep();
            }
            windows.push(it);
        }
        items.push(MenuItem::sub("Mover a otra ventana", windows).sep());
        if let Some(p) = path {
            items.push(MenuItem::new("Copiar la ruta", "", Action::CopyText(p)).sep());
        }
        Menu::new(at, items)
    }

    /// El ancho de cada pestaña: lo que pide su nombre, entre un mínimo y un máximo.
    fn tab_widths(&self, painter: &egui::Painter, s: f32) -> Vec<f32> {
        let bold = ui_bold(s);
        self.docs
            .iter()
            .map(|d| (text_w(painter, &d.name, bold.clone()) + 58.0 + if d.dirty() { 14.0 } else { 0.0 }).clamp(96.0, 260.0))
            .collect()
    }

    /// Una pestaña (en la barra de arriba o en la fila): del color de su tipo,
    /// el punto si tiene cambios, el nombre y el ×. Clic la abre, el central
    /// la cierra, el derecho da su menú y arrastrarla la cambia de sitio.
    fn draw_tab(&mut self, ui: &mut Ui, i: usize, r: Rect, clip: Rect, menu_y: f32, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let ctx = ui.ctx().clone();
        let h = r.height();
        let w = r.width();
        if let Some(slot) = self.tab_rects.get_mut(i) {
            *slot = r;
        }
        if !r.intersects(clip) {
            return;
        }
        let painter = ui.painter().with_clip_rect(clip);
        let tab_colors = t.tab_colors_with(&self.settings.tab_colors);
        let theme_ink = if t.light { egui::Color32::WHITE } else { crate::theme::rgb(0x14181a) };
        let font = ui_font(s);
        let bold = ui_bold(s);
        let active = i == self.active;
        let dirty = self.docs[i].dirty();
        let resp = ui.interact(r.intersect(clip), Id::unique(("tab", self.docs[i].id)), Sense::click_and_drag());
        // Arrastrarla: cambia de sitio entre las pestañas o, fuera de la ventana, de ventana.
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.tab_drag = Some(self.docs[i].id);
            self.active = i;
            self.focus = Focus::Editor;
            self.popup = None;
        }
        let kind = self.docs[i].tab_kind();
        let color = tab_colors[kind];
        let ink = if self.settings.tab_colors[kind].is_empty() { theme_ink } else { crate::theme::ink_on(color) };
        // `contains_pointer` y no `hovered`: encima del × la pestaña ya no
        // está «hovered» (el × la tapa), y el × desaparecería al ir a pulsarlo.
        let over = resp.contains_pointer();
        let (bg, fg) = if active {
            (color, ink)
        } else if over {
            (mix(t.bg, color, 0.45), t.fg)
        } else {
            (mix(t.bg, color, 0.24), mix(t.fg, t.bg, 0.15))
        };
        painter.rect_filled(r, lk.radius.min(h * 0.5), bg);
        let mut tx = r.left() + 12.0;
        if dirty {
            painter.circle_filled(pos2(tx + 4.0, r.center().y), 4.0, if active { ink } else { t.warn });
            tx += 14.0;
        }
        let close_w = if active || over { 26.0 } else { 8.0 };
        let f = if active { bold } else { font };
        let label = elide(&painter, &self.docs[i].name, f.clone(), (r.right() - close_w - tx).max(8.0));
        painter.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, label, f, fg);
        if resp.clicked() {
            self.active = i;
            self.focus = Focus::Editor;
            self.popup = None;
            release_focus(&ctx);
        }
        if resp.middle_clicked() {
            self.actions.push(Action::CloseTab(i));
        }
        if resp.secondary_clicked() {
            self.menu = Some(self.tab_menu(i, pos2(r.left(), menu_y + 2.0)));
        }
        let cr = Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(20.0, 20.0));
        if (active || over) && w > 60.0 && clip.contains_rect(cr) {
            let c = ui.interact(cr, Id::unique(("tab-x", self.docs[i].id)), Sense::click());
            if c.hovered() {
                painter.rect_filled(cr, 4.0, alpha(fg, 0.22));
            }
            draw_icon(&painter, Rect::from_center_size(cr.center(), vec2(9.0, 9.0)), Icon::Close, fg, fg);
            if c.clicked() {
                self.actions.push(Action::CloseTab(i));
            }
        }
    }

    /// La fila de debajo, con las pestañas que no caben en la barra de arriba.
    fn tab_bar(&mut self, ui: &mut Ui, bar: Rect, lk: &Look) {
        let t = &lk.t;
        ui.painter().rect_filled(bar, 0.0, t.bg);
        let h = (bar.height() - 8.0).round();
        let y = bar.top() + 4.0;
        let tabs_right = bar.right() - 8.0;

        // Si no caben, no se encogen: la fila se desplaza (las flechas de los
        // lados, la rueda o el touchpad).
        let plus_w = h;
        let first = self.top_tabs.min(self.docs.len());
        let all = self.tab_widths(ui.painter(), lk.size);
        let widths = &all[first..];
        let n = widths.len();
        let total: f32 = widths.iter().sum::<f32>() + 5.0 * n as f32;
        let full_avail = (tabs_right - bar.left() - 8.0 - plus_w - 6.0).max(60.0);
        let overflow = total > full_avail && n > 0;
        self.tabs_overflow = overflow;
        let arrow_w = (h * 0.85).round();
        let (clip, prev, next) = if overflow {
            let prev = Rect::from_min_size(pos2(bar.left() + 6.0, y), vec2(arrow_w, h));
            let next = Rect::from_min_size(pos2(tabs_right - arrow_w, y), vec2(arrow_w, h));
            (Rect::from_min_max(pos2(prev.right() + 4.0, bar.top()), pos2(next.left() - 4.0, bar.bottom())), Some(prev), Some(next))
        } else {
            (Rect::from_min_max(pos2(bar.left() + 8.0, bar.top()), pos2(tabs_right, bar.bottom())), None, None)
        };
        let max_scroll = if overflow { (total - 5.0 - clip.width()).max(0.0) } else { 0.0 };
        let starts: Vec<f32> = widths.iter().scan(0.0, |acc, w| {
            let at = *acc;
            *acc += w + 5.0;
            Some(at)
        }).collect();
        if overflow {
            let modal = self.menu.is_some() || self.dialog.is_some();
            // La rueda (de arriba abajo o de lado) y el touchpad, sobre la fila.
            if !modal && ui.rect_contains_pointer(bar) {
                let d = ui.input(|i| i.smooth_scroll_delta());
                let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };
                self.tab_scroll -= delta;
            }
            let step = (clip.width() * 0.6).max(120.0);
            for (r, dir, icon, key) in [(prev.unwrap(), -1.0, Icon::ChevronLeft, "tab-prev"), (next.unwrap(), 1.0, Icon::ChevronRight, "tab-next")] {
                let can = if dir < 0.0 { self.tab_scroll > 0.5 } else { self.tab_scroll < max_scroll - 0.5 };
                let resp = ui.interact(r, Id::unique(key), if can { Sense::click() } else { Sense::hover() });
                if can && resp.hovered() {
                    ui.painter().rect_filled(r, lk.radius.min(h * 0.5), t.raised);
                }
                let col = if can { t.fg } else { mix(t.fg, t.bg, 0.65) };
                draw_icon(ui.painter(), Rect::from_center_size(r.center(), vec2(12.0, 12.0)), icon, col, col);
                if resp.clicked() {
                    // Hasta el principio de la pestaña siguiente (o la anterior) que no se ve entera.
                    let target = if dir > 0.0 {
                        starts.iter().zip(widths).map(|(a, w)| a + w - clip.width()).find(|&e| e > self.tab_scroll + 1.0).unwrap_or(self.tab_scroll + step)
                    } else {
                        starts.iter().rev().copied().find(|&a| a < self.tab_scroll - 1.0).unwrap_or(0.0)
                    };
                    self.tab_scroll = target;
                }
            }
            // La que se acaba de elegir (o abrir), a la vista, si está en esta fila.
            let shown = self.docs.get(self.active).map(|d| d.id);
            if shown != self.tab_revealed && self.tab_drag.is_none() {
                self.tab_revealed = shown;
                if let Some(i) = self.active.checked_sub(first).filter(|i| *i < n) {
                    let (a, b) = (starts[i], starts[i] + widths[i]);
                    if a < self.tab_scroll {
                        self.tab_scroll = a;
                    } else if b > self.tab_scroll + clip.width() {
                        self.tab_scroll = b - clip.width();
                    }
                }
            }
            // Arrastrando una pestaña cerca de un lado, la fila se mueve.
            if self.tab_drag.is_some() {
                if let Some(p) = ui.input(|i| i.pointer.latest_pos()).filter(|p| bar.expand2(vec2(0.0, 14.0)).contains(*p)) {
                    if p.x < clip.left() + 30.0 {
                        self.tab_scroll -= 8.0;
                    } else if p.x > clip.right() - 30.0 {
                        self.tab_scroll += 8.0;
                    }
                }
            }
        } else {
            self.tab_revealed = self.docs.get(self.active).map(|d| d.id);
        }
        self.tab_scroll = self.tab_scroll.clamp(0.0, max_scroll);
        for (j, w) in widths.iter().enumerate() {
            let r = Rect::from_min_size(pos2(clip.left() + starts[j] - self.tab_scroll, y), vec2(*w, h));
            self.draw_tab(ui, first + j, r, clip, bar.bottom(), lk);
        }
        let x = match next {
            Some(nr) => nr.right() + 4.0,
            None => clip.left() + total,
        };
        let plus = Rect::from_min_size(pos2(x + 2.0, y), vec2(plus_w, h));
        if !overflow && icon_button(ui, plus, Id::unique("tab-new"), Icon::Plus, lk, false, true).on_hover_text(tr("Nuevo archivo (Ctrl+N)")).clicked() {
            self.actions.push(Action::NewFile);
        }
    }

    /// La pestaña que se está arrastrando: sobre la fila cambia de sitio; al
    /// soltarla fuera de la ventana se va a la ventana de Cid que haya debajo
    /// o, si no hay ninguna, a una nueva.
    fn tab_dragging(&mut self, ui: &mut Ui, zones: &[Rect], lk: &Look) {
        let Some(id) = self.tab_drag else { return };
        let ctx = ui.ctx().clone();
        let Some(cur) = self.docs.iter().position(|d| d.id == id) else {
            self.tab_drag = None;
            return;
        };
        let full = ctx.content_rect();
        let (pos, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        if !down {
            self.tab_drag = None;
            if pos.is_none_or(|p| !full.contains(p)) && self.docs.len() > 1 {
                self.out.push(crate::app::HostReq::TabOut(id));
                ctx.request_repaint();
            }
            return;
        }
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let Some(p) = pos else { return };
        if zones.iter().any(|z| z.expand2(vec2(0.0, 14.0)).contains(p)) {
            // Sobre otra pestaña (arriba o en la fila), pasada su mitad: se cambian de sitio.
            let rects = &self.tab_rects;
            let over = rects.iter().position(|r| r.y_range().expand(14.0).contains(p.y) && p.x >= r.left() && p.x < r.right());
            if let Some(j) = over.filter(|j| *j != cur && *j < self.docs.len()) {
                let c = rects[j].center().x;
                if (j > cur && p.x > c) || (j < cur && p.x < c) {
                    let shown = self.docs.get(self.active).map(|d| d.id);
                    let d = self.docs.remove(cur);
                    self.docs.insert(j, d);
                    if let Some(a) = shown.and_then(|a| self.docs.iter().position(|d| d.id == a)) {
                        self.active = a;
                    }
                }
            }
        } else {
            // Fuera de la fila: su nombre va con el ratón.
            let t = &lk.t;
            let s = lk.size;
            let name = self.docs[cur].name.clone();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("tab-ghost")));
            let w = text_w(&painter, &name, ui_bold(s)) + 24.0;
            let r = Rect::from_min_size(pos2(p.x + 12.0, p.y + 10.0), vec2(w, (s * 2.1).round()));
            painter.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            painter.rect_stroke(r, lk.radius.min(r.height() * 0.5), Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
            painter.text(r.center(), Align2::CENTER_CENTER, name, ui_bold(s), t.fg);
        }
        ctx.request_repaint();
    }

    // ---- el riel y la barra lateral ----

    fn rail(&mut self, ui: &mut Ui, rail: Rect, lk: &Look) {
        let side = (rail.width() - 10.0).round();
        let mut y = rail.top() + 8.0;
        let x = rail.left() + 5.0;
        let shown = if self.zen { self.zen_side } else { self.settings.sidebar };
        let current = self.side_shown();
        let code = self.is_code();
        let tabs = [
            (Icon::Folder, SideTab::Explorer, "Explorador (Ctrl+Shift+E)", true),
            (Icon::Tabs, SideTab::Tabs, "Pestañas (Ctrl+Shift+T)", true),
            (Icon::Outline, SideTab::Outline, "Navegar por el fichero (Ctrl+Shift+N)", self.has_outline()),
            (Icon::FitPage, SideTab::Pdf, "Páginas y marcadores del PDF", self.doc().is_some_and(|d| d.pdf.is_some())),
            (Icon::Snippet, SideTab::Snippets, "Esqueletos de código", code),
            (Icon::Search, SideTab::Search, "Buscar (Ctrl+F)", true),
            (Icon::Git, SideTab::Git, "Git (Ctrl+Shift+G)", true),
            (Icon::Flask, SideTab::Tests, "Pruebas unitarias del proyecto", true),
            (Icon::Note, SideTab::Notes, "Notas (compartidas por todas las ventanas)", self.settings.notes),
        ];
        for (icon, tab, tip, there) in tabs {
            if !there {
                continue;
            }
            let r = Rect::from_min_size(pos2(x, y), vec2(side, side));
            let resp = icon_button(ui, r, Id::unique(("rail", icon as u8 as usize)), icon, lk, shown && current == tab, true);
            if resp.clicked() {
                self.actions.push(Action::ShowSide(tab));
            }
            resp.on_hover_text(tr(tip));
            y += side + 6.0;
        }
        let r = Rect::from_min_size(pos2(x, rail.bottom() - side - 8.0), vec2(side, side));
        let resp = icon_button(ui, r, Id::unique("rail-gear"), Icon::Gear, lk, false, true);
        if resp.clicked() {
            self.actions.push(Action::Settings);
        }
        resp.on_hover_text(tr("Ajustes (Ctrl+,)"));
    }

    /// El desplazamiento de una lista de la barra lateral, con la rueda.
    pub(crate) fn list_scroll(&mut self, ui: &Ui, which: usize, list: Rect, content_h: f32) -> f32 {
        let modal = self.menu.is_some() || self.dialog.is_some();
        if !modal && ui.rect_contains_pointer(list) {
            self.panel_scroll[which] -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.panel_scroll[which] = self.panel_scroll[which].clamp(0.0, (content_h - list.height()).max(0.0));
        self.panel_scroll[which]
    }

    // ---- el panel del PDF: marcadores y miniaturas ----

    fn pdf_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let n = self.doc().and_then(|d| d.pdf.as_ref()).map(|p| p.pages).unwrap_or(0);
        let what = if n == 1 { tr("1 página").into_owned() } else { tr(&format!("{n} páginas")).into_owned() };
        let top = self.panel_header(ui, rect, lk, "PDF", &what);
        let list = Rect::from_min_max(pos2(rect.left(), top), rect.max);
        if let Some(pdf) = self.docs.get_mut(self.active).and_then(|d| d.pdf.as_mut()) {
            pdf.side_ui(ui, list, lk);
        }
    }

    // ---- el panel de pestañas ----

    fn tabs_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let n = self.docs.len();
        let what = match n {
            0 => "ninguna".to_string(),
            1 => "1 abierta".to_string(),
            n => format!("{n} abiertas"),
        };
        let top = self.panel_header(ui, rect, lk, "Pestañas", &tr(&what));
        let plus = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + s * 1.5), vec2(s * 1.9, s * 1.9));
        if icon_button(ui, plus, Id::unique("tabs-new"), Icon::Plus, lk, false, true).clicked() {
            self.actions.push(Action::NewFile);
        }
        let list = Rect::from_min_max(pos2(rect.left(), top), rect.max);
        let row_h = (s * 2.3).round();
        let scroll = self.list_scroll(ui, 0, list, n as f32 * (row_h + 3.0) + 8.0);
        let p = ui.painter_at(list);
        let tab_colors = t.tab_colors_with(&self.settings.tab_colors);
        for i in 0..n {
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top() + i as f32 * (row_h + 3.0) - scroll), vec2(list.width() - 16.0, row_h));
            if r.bottom() < list.top() || r.top() > list.bottom() {
                continue;
            }
            let resp = ui.interact(r.intersect(list), Id::unique(("side-tab", self.docs[i].id)), Sense::click());
            let active = i == self.active;
            let over = resp.contains_pointer();
            let color = tab_colors[self.docs[i].tab_kind()];
            let rad = lk.radius.min(row_h * 0.5);
            p.rect_filled(r, rad, if active { mix(t.bg, color, 0.30) } else if over { mix(t.bg, color, 0.16) } else { mix(t.bg, color, 0.07) });
            p.rect_filled(Rect::from_min_max(r.min + vec2(0.0, 3.0), pos2(r.left() + 4.0, r.bottom() - 3.0)), 2.0, color);
            let mut tx = r.left() + 14.0;
            if self.docs[i].dirty() {
                p.circle_filled(pos2(tx + 4.0, r.center().y), 4.0, t.warn);
                tx += 14.0;
            }
            let font = if active { ui_bold(s) } else { ui_font(s) };
            let name = elide(&p, &self.docs[i].name, font.clone(), (r.right() - 30.0 - tx).max(10.0));
            let nw = text_w(&p, &name, font.clone());
            p.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, name, font, if active { t.fg } else { mix(t.fg, t.muted, 0.3) });
            // Su carpeta, si cabe, para distinguir nombres iguales.
            if let Some(dir) = self.docs[i].path.as_ref().and_then(|p| p.parent()) {
                let dir = dir.strip_prefix(&self.root).map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| short_path(&dir.to_string_lossy()));
                let room = r.right() - 32.0 - (tx + nw + 10.0);
                if !dir.is_empty() && room > 40.0 {
                    let dir = elide(&p, &dir, ui_font(s * 0.9), room);
                    p.text(pos2(tx + nw + 10.0, r.center().y + 1.0), Align2::LEFT_CENTER, dir, ui_font(s * 0.9), t.muted);
                }
            }
            if resp.clicked() {
                self.actions.push(Action::Activate(i));
            }
            if resp.middle_clicked() {
                self.actions.push(Action::CloseTab(i));
            }
            if resp.secondary_clicked() {
                if let Some(at) = resp.interact_pointer_pos() {
                    self.menu = Some(self.tab_menu(i, at));
                }
            }
            if active || over {
                let cr = Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(20.0, 20.0));
                let c = ui.interact(cr.intersect(list), Id::unique(("side-tab-x", self.docs[i].id)), Sense::click());
                if c.hovered() {
                    p.rect_filled(cr, 4.0, alpha(t.fg, 0.2));
                }
                draw_icon(&p, Rect::from_center_size(cr.center(), vec2(9.0, 9.0)), Icon::Close, t.fg, t.fg);
                if c.clicked() {
                    self.actions.push(Action::CloseTab(i));
                }
            }
        }
        if n == 0 {
            p.text(pos2(list.left() + 16.0, list.top() + 14.0), Align2::LEFT_CENTER, tr("No hay ficheros abiertos"), ui_font(s), t.muted);
        }
    }

    // ---- navegar por el fichero ----

    fn outline_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let name = self.doc().map(|d| d.name.clone()).unwrap_or_default();
        let mut y = self.panel_header(ui, rect, lk, "Navegar", &name);
        let fh = (s * 2.4).round();
        field(ui, Rect::from_min_size(pos2(rect.left() + 14.0, y), vec2(rect.width() - 28.0, fh)), Id::unique("outline-filter"), &mut self.outline_filter, "Filtrar…", lk, false);
        y += fh + 8.0;
        // El fichero entero tiene que estar analizado: se hace a ratos.
        let mut pending = false;
        let mut caret_line = 0;
        // En una nota, sus títulos (el de la página y los de Título 1, 2 y 3);
        // la «línea» de cada uno es su bloque.
        let note = self.docs.get(self.active).is_some_and(|d| d.note.is_some());
        if let Some(nv) = self.docs.get(self.active).and_then(|d| d.note.as_ref()) {
            self.symbols = nv.headings().into_iter().map(|(b, name, depth)| crate::syntax::Symbol { line: b, name, kind: 4, depth }).collect();
            self.symbols_key = (u64::MAX, 0, 0);
            caret_line = nv.cur.b;
        } else if self.docs.get(self.active).is_some_and(|d| d.big()) {
            // En un documento grande no hay símbolos (los vacía la ruta).
            self.ensure_symbols();
        } else if let Some(doc) = self.docs.get_mut(self.active) {
            let last = doc.buf.len_lines().saturating_sub(1);
            pending = !doc.syn.ensure(&self.syn, &doc.buf, last, std::time::Duration::from_millis(5));
            let key = (doc.id, doc.buf.version(), doc.syn.parsed());
            if key != self.symbols_key {
                self.symbols_key = key;
                let width = if doc.indent == "\t" { 4 } else { doc.indent.len().max(1) };
                self.symbols = doc.syn.symbols(&doc.buf, width);
            }
            caret_line = doc.buf.line_of(doc.caret.min(doc.buf.len_chars()));
        }
        if pending {
            ui.ctx().request_repaint();
        }
        let filter = self.outline_filter.to_lowercase();
        let mut shown: Vec<usize> = (0..self.symbols.len()).filter(|i| filter.is_empty() || self.symbols[*i].name.to_lowercase().contains(&filter)).collect();
        // Las secciones de un volcado de visor_pv, en el orden de su menú.
        if !note && self.docs.get(self.active).is_some_and(|d| d.syn.fp) {
            shown.sort_by_key(|&i| crate::fpdump::menu_key(&self.symbols[i]));
        }
        // Dónde está el cursor: lo último definido antes de él.
        let here = self.symbols.iter().rposition(|sy| sy.line <= caret_line);
        let list = Rect::from_min_max(pos2(rect.left(), y), rect.max);
        let row_h = (s * 1.9).round();
        let scroll = self.list_scroll(ui, 1, list, shown.len() as f32 * row_h + row_h);
        let p = ui.painter_at(list);
        let first = (scroll / row_h) as usize;
        let min_depth = self.symbols.iter().map(|sy| sy.depth).min().unwrap_or(0);
        for (k, &i) in shown.iter().enumerate().skip(first).take((list.height() / row_h) as usize + 2) {
            let sy = &self.symbols[i];
            let r = Rect::from_min_size(pos2(list.left() + 6.0, list.top() + k as f32 * row_h - scroll), vec2(list.width() - 12.0, row_h));
            let resp = ui.interact(r.intersect(list), Id::unique(("sym", i)), Sense::click());
            let current = here == Some(i);
            if current {
                p.rect_filled(r, lk.radius.min(6.0), t.raised);
            } else if resp.hovered() {
                p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.6));
            }
            let (badge, color) = match sy.kind {
                1 => ("ƒ", crate::syntax::Class::Function.color(&t)),
                2 => ("T", crate::syntax::Class::Type.color(&t)),
                3 => ("M", crate::syntax::Class::Keyword.color(&t)),
                4 => ("#", crate::syntax::Class::Heading.color(&t)),
                _ => ("C", crate::syntax::Class::Constant.color(&t)),
            };
            let depth = if filter.is_empty() { (sy.depth - min_depth).min(6) } else { 0 };
            let x = r.left() + 8.0 + depth as f32 * s * 0.9;
            p.text(pos2(x + s * 0.45, r.center().y), Align2::CENTER_CENTER, badge, ui_bold(s), color);
            // El número de línea (en una nota no hay líneas).
            let num = if note { String::new() } else { (sy.line + 1).to_string() };
            let nw = text_w(&p, &num, ui_font(s * 0.9));
            let font = if current || sy.kind == 2 || (sy.kind == 4 && sy.depth == 0) { ui_bold(s) } else { ui_font(s) };
            let label = elide(&p, &sy.name, font.clone(), (r.right() - nw - 16.0 - (x + s * 1.4)).max(10.0));
            p.text(pos2(x + s * 1.4, r.center().y), Align2::LEFT_CENTER, label, font, if current { t.accent } else { t.fg });
            p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, num, ui_font(s * 0.9), t.muted);
            if resp.clicked() {
                self.actions.push(if note { Action::NoteGoto(sy.line) } else { Action::GotoLineN(sy.line) });
            }
        }
        if shown.is_empty() {
            let msg = if pending { "Analizando…" } else if self.symbols.is_empty() { "No hay funciones ni tipos que mostrar" } else { "Nada coincide" };
            p.text(pos2(list.left() + 16.0, list.top() + 14.0), Align2::LEFT_CENTER, tr(msg), ui_font(s), t.muted);
        }
    }

    // ---- los esqueletos de código ----

    fn snippets_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let lang = self.doc().map(|d| self.syntax_name(d)).unwrap_or_default();
        let top = self.panel_header(ui, rect, lk, "Esqueletos", &lang);
        let plus = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + s * 1.5), vec2(s * 1.9, s * 1.9));
        let resp = icon_button(ui, plus, Id::unique("snip-edit"), Icon::Plus, lk, false, true);
        if resp.clicked() {
            self.actions.push(Action::EditSnippets);
        }
        resp.on_hover_text(tr("Tus propios esqueletos (snippets.toml)"));
        let list = Rect::from_min_max(pos2(rect.left(), top), rect.max);
        self.user_snippets.refresh();
        let mut items: Vec<(String, String, bool)> = self.user_snippets.for_lang(&lang).into_iter().map(|(l, b)| (l, b, true)).collect();
        items.extend(crate::snippets::for_syntax(&lang).iter().map(|it| (it.label.to_string(), it.body.to_string(), false)));
        let items: Vec<Sn> = items.into_iter().map(|(label, body, own)| Sn { label, body, own }).collect();
        let row_h = (s * 3.5).round();
        let scroll = self.list_scroll(ui, 2, list, items.len() as f32 * (row_h + 4.0) + 8.0);
        let p = ui.painter_at(list);
        for (i, it) in items.iter().enumerate() {
            let r = Rect::from_min_size(pos2(list.left() + 8.0, list.top() + i as f32 * (row_h + 4.0) - scroll), vec2(list.width() - 16.0, row_h));
            if r.bottom() < list.top() || r.top() > list.bottom() {
                continue;
            }
            let resp = ui.interact(r.intersect(list), Id::unique(("snip", i)), Sense::click());
            let rad = lk.radius.min(8.0);
            p.rect_filled(r, rad, if resp.hovered() { t.raised } else { mix(t.bg, t.raised, 0.45) });
            if resp.hovered() {
                p.rect_stroke(r, rad, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
            }
            if it.own {
                p.rect_filled(Rect::from_min_max(r.min + vec2(0.0, 5.0), pos2(r.left() + 3.0, r.bottom() - 5.0)), 2.0, t.accent);
            }
            p.text(pos2(r.left() + 12.0, r.top() + row_h * 0.30), Align2::LEFT_CENTER, &it.label, ui_bold(s), t.fg);
            // Cómo empieza, en la letra del editor.
            let lines: Vec<&str> = it.body.lines().collect();
            let mut brief = lines.first().copied().unwrap_or("").replace("$0", "…").replace('\t', "  ");
            if lines.len() > 1 {
                brief.push_str("  ⏎");
            }
            let brief = elide(&p, &brief, mono(s * 0.9), r.width() - 24.0);
            p.text(pos2(r.left() + 12.0, r.top() + row_h * 0.70), Align2::LEFT_CENTER, brief, mono(s * 0.9), t.muted);
            if resp.clicked() {
                self.actions.push(Action::InsertSnippet(it.body.to_string()));
            }
            let body = it.body.replace("$0", "").replace('\t', "    ");
            resp.on_hover_ui(|ui| {
                ui.label(egui::RichText::new(body).font(mono(s * 0.95)));
            });
        }
        if items.is_empty() {
            p.text(pos2(list.left() + 16.0, list.top() + 14.0), Align2::LEFT_CENTER, tr("Aún no hay esqueletos para este lenguaje"), ui_font(s), t.muted);
        }
        if let Some(e) = &self.user_snippets.error {
            let msg = elide(&p, &format!("snippets.toml: {e}"), ui_font(s * 0.92), list.width() - 24.0);
            p.text(pos2(list.left() + 12.0, list.bottom() - 12.0), Align2::LEFT_CENTER, msg, ui_font(s * 0.92), t.red);
        }
    }

    pub fn panel_header(&self, ui: &mut Ui, rect: Rect, lk: &Look, title: &str, what: &str) -> f32 {
        let title = tr(title);
        let title: &str = &title;
        let t = &lk.t;
        let s = lk.size;
        let y = rect.top() + s * 1.5;
        ui.painter().text(pos2(rect.left() + 16.0, y), Align2::LEFT_CENTER, title, ui_font(s), t.muted);
        let x = rect.left() + 16.0 + text_w(ui.painter(), title, ui_font(s)) + 14.0;
        let what = elide(ui.painter(), what, ui_bold(s), (rect.right() - x - 10.0).max(10.0));
        ui.painter().text(pos2(x, y), Align2::LEFT_CENTER, what, ui_bold(s), t.blue);
        rect.top() + s * 2.9
    }

    fn explorer_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let root_name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
        // Junto a «Explorador», el botón para cambiar de carpeta.
        let title_w = text_w(ui.painter(), &tr("Explorador"), ui_font(s));
        let fb = Rect::from_center_size(pos2(rect.left() + 16.0 + title_w + 6.0 + s * 0.85, rect.top() + s * 1.5), vec2(s * 1.7, s * 1.7));
        let y = rect.top() + s * 1.5;
        ui.painter().text(pos2(rect.left() + 16.0, y), Align2::LEFT_CENTER, tr("Explorador"), ui_font(s), t.muted);
        let nx = fb.right() + 6.0;
        let rb = Rect::from_center_size(pos2(rect.right() - 8.0 - s * 0.85, y), vec2(s * 1.7, s * 1.7));
        let sb = Rect::from_center_size(pos2(rb.left() - 6.0 - s * 0.85, y), vec2(s * 1.7, s * 1.7));
        let ib = Rect::from_center_size(pos2(sb.left() - 6.0 - s * 0.85, y), vec2(s * 1.7, s * 1.7));
        let name = elide(ui.painter(), &root_name, ui_bold(s), (ib.left() - nx - 6.0).max(10.0));
        ui.painter().text(pos2(nx, y), Align2::LEFT_CENTER, name, ui_bold(s), t.blue);
        let top = rect.top() + s * 2.9;
        let fr = icon_button(ui, fb, Id::unique("explorer-chdir"), Icon::Folder, lk, false, true);
        if fr.clicked() {
            let mut items = vec![MenuItem::new("Abrir otra carpeta…", "Ctrl+Shift+O", Action::OpenFolderDialog)];
            let recents: Vec<String> = self.settings.recent_folders.iter().filter(|f| std::path::Path::new(f.as_str()) != self.root.as_path()).take(8).cloned().collect();
            for (k, f) in recents.iter().enumerate() {
                let mut it = MenuItem::new(&short_path(f), "", Action::OpenFolder(f.into()));
                if k == 0 {
                    it = it.sep();
                }
                items.push(it);
            }
            if let Some(parent) = self.root.parent() {
                items.push(MenuItem::new("Subir a la carpeta de arriba", "", Action::OpenFolder(parent.to_path_buf())).sep());
            }
            let hidden = if self.settings.show_hidden { "Ocultar los archivos ocultos" } else { "Ver los archivos ocultos" };
            items.push(MenuItem::new("Volver a leer la carpeta", "", Action::RefreshExplorer).sep());
            items.push(MenuItem::new(hidden, "", Action::ToggleHidden));
            self.menu = Some(Menu::new(fb.left_bottom() + vec2(0.0, 2.0), items));
        }
        fr.on_hover_text(tr("Cambiar de carpeta"));
        let rr = icon_button(ui, rb, Id::unique("explorer-refresh"), Icon::Refresh, lk, false, true);
        if rr.clicked() {
            self.actions.push(Action::RefreshExplorer);
        }
        rr.on_hover_text(tr("Volver a leer la carpeta"));
        let custom_sort = self.explorer.sort != crate::explorer::SortBy::Name || self.explorer.reverse;
        let sr = icon_button(ui, sb, Id::unique("explorer-sort"), Icon::Sort, lk, custom_sort, true);
        if sr.clicked() {
            let cur = self.explorer.sort;
            let rev = self.explorer.reverse;
            let items = vec![
                MenuItem::new("Por nombre", "", Action::SetExplorerSort(crate::explorer::SortBy::Name)).check(cur == crate::explorer::SortBy::Name),
                MenuItem::new("Por fecha de modificación", "", Action::SetExplorerSort(crate::explorer::SortBy::Date)).check(cur == crate::explorer::SortBy::Date),
                MenuItem::new("Por tipo de archivo", "", Action::SetExplorerSort(crate::explorer::SortBy::Kind)).check(cur == crate::explorer::SortBy::Kind),
                MenuItem::new("Al revés", "", Action::ToggleExplorerSortReverse).check(rev).sep(),
            ];
            self.menu = Some(Menu::new(sb.left_bottom() + vec2(0.0, 2.0), items));
        }
        sr.on_hover_text(tr("Ordenar el explorador"));
        let info = crate::explorer::ExplorerInfo::from_key(&self.settings.explorer_info);
        let ir = icon_button(ui, ib, Id::unique("explorer-info"), Icon::Info, lk, info != crate::explorer::ExplorerInfo::Date, true);
        if ir.clicked() {
            let items = vec![
                MenuItem::new("Fecha y hora de modificación", "", Action::SetExplorerInfo(crate::explorer::ExplorerInfo::Date))
                    .check(info == crate::explorer::ExplorerInfo::Date),
                MenuItem::new("Tamaño del archivo", "", Action::SetExplorerInfo(crate::explorer::ExplorerInfo::Size))
                    .check(info == crate::explorer::ExplorerInfo::Size),
                MenuItem::new("Nada", "", Action::SetExplorerInfo(crate::explorer::ExplorerInfo::None))
                    .check(info == crate::explorer::ExplorerInfo::None),
            ];
            self.menu = Some(Menu::new(ib.left_bottom() + vec2(0.0, 2.0), items));
        }
        ir.on_hover_text(tr("Qué información mostrar"));
        let list = Rect::from_min_max(pos2(rect.left(), top), rect.max);
        self.explorer.hidden = self.settings.show_hidden;
        self.explorer.set_sort(crate::explorer::SortBy::from_key(&self.settings.explorer_sort), self.settings.explorer_sort_reverse);
        let rows = self.explorer.rows();
        let row_h = (s * 1.9).round();
        let modal = self.menu.is_some() || self.dialog.is_some();
        if !modal && ui.rect_contains_pointer(list) {
            self.explorer.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.explorer.scroll = self.explorer.scroll.clamp(0.0, (rows.len() as f32 * row_h - list.height() + row_h).max(0.0));
        let scroll = self.explorer.scroll;
        // El fondo: clic derecho para crear en la raíz.
        let bg = ui.interact(list, Id::unique("explorer-bg"), Sense::click());
        if bg.secondary_clicked() {
            if let Some(p) = bg.interact_pointer_pos() {
                let mut items = vec![
                    MenuItem::new("Nuevo archivo…", "", Action::ExNewFile(self.root.clone())),
                    MenuItem::new("Nueva carpeta…", "", Action::ExNewFolder(self.root.clone())),
                ];
                if self.file_clip.is_some() {
                    items.push(MenuItem::new("Pegar", "", Action::ExPaste(self.root.clone())).sep());
                }
                self.menu = Some(Menu::new(p, items));
            }
        }
        let p = ui.painter_at(list);
        let active = self.doc().and_then(|d| d.path.clone());
        let first = (scroll / row_h) as usize;
        for (k, row) in rows.iter().enumerate().skip(first).take((list.height() / row_h) as usize + 2) {
            let r = Rect::from_min_size(pos2(list.left() + 4.0, list.top() + k as f32 * row_h - scroll), vec2(list.width() - 8.0, row_h));
            let resp = ui.interact(r.intersect(list), Id::unique(("ex", &row.entry.path)), Sense::click());
            let is_active = active.as_ref() == Some(&row.entry.path);
            let selected = self.explorer.selected.as_ref() == Some(&row.entry.path);
            if is_active || selected {
                p.rect_filled(r, lk.radius.min(6.0), t.raised);
            } else if resp.hovered() {
                p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.6));
            }
            let x = r.left() + 8.0 + row.depth as f32 * (s * 0.95);
            if row.entry.dir {
                let icon = if row.open { Icon::ChevronDown } else { Icon::ChevronRight };
                draw_icon(&p, Rect::from_center_size(pos2(x + 6.0, r.center().y), vec2(9.0, 9.0)), icon, t.muted, t.muted);
            }
            let hidden = row.entry.name.starts_with('.');
            let (font, color) = if is_active {
                (ui_bold(s), t.accent)
            } else if row.entry.dir {
                (ui_font(s), if hidden { t.muted } else { t.fg })
            } else {
                (ui_font(s), if hidden { t.muted } else { mix(t.fg, t.muted, 0.25) })
            };
            // Su icono: la carpeta, o el del tipo de fichero.
            let isz = (s * 1.05).round();
            crate::fileicons::draw(&p, Rect::from_center_size(pos2(x + 18.0 + isz * 0.5, r.center().y), vec2(isz, isz)), &row.entry.name, row.entry.dir, row.open, &t);
            let nx = x + 18.0 + isz + 7.0;
            // Lo que se sepa del fichero (fecha y hora, tamaño o nada), a la
            // derecha; el nombre se recorta antes que taparlo y, si no cabe,
            // el dato no se pone.
            let extra = match info {
                crate::explorer::ExplorerInfo::Date => row.entry.full_date.clone(),
                crate::explorer::ExplorerInfo::Size => row.entry.size.map(crate::pdfview::human_size).unwrap_or_default(),
                crate::explorer::ExplorerInfo::None => String::new(),
            };
            let info_font = ui_font(s * 0.82);
            let info_w = if extra.is_empty() { 0.0 } else { text_w(&p, &extra, info_font.clone()) };
            let info_x = r.right() - 8.0;
            let show_info = info_w > 0.0 && info_x - info_w - 8.0 - nx >= 42.0;
            let name_right = if show_info { info_x - info_w - 8.0 } else { r.right() - 4.0 };
            let name = elide(&p, &row.entry.name, font.clone(), (name_right - nx).max(10.0));
            p.text(pos2(nx, r.center().y), Align2::LEFT_CENTER, name, font, color);
            if show_info {
                p.text(pos2(info_x, r.center().y), Align2::RIGHT_CENTER, &extra, info_font, t.muted);
            }
            if resp.clicked() {
                self.explorer.selected = Some(row.entry.path.clone());
                if row.entry.dir {
                    self.explorer.toggle(&row.entry.path);
                } else {
                    self.actions.push(Action::OpenPath(row.entry.path.clone()));
                }
            }
            if resp.secondary_clicked() {
                self.explorer.selected = Some(row.entry.path.clone());
                let open = (!row.entry.dir).then(|| Action::OpenPath(row.entry.path.clone()));
                let items = self.path_menu(&row.entry.path, row.entry.dir, open);
                if let Some(at) = resp.interact_pointer_pos() {
                    self.menu = Some(Menu::new(at, items));
                }
            }
            if info != crate::explorer::ExplorerInfo::None && !row.entry.full_date.is_empty() {
                resp.on_hover_text(tr(&format!("Modificado: {}", row.entry.full_date)));
            }
        }
        if rows.is_empty() {
            p.text(pos2(list.left() + 16.0, list.top() + 14.0), Align2::LEFT_CENTER, tr("Carpeta vacía"), ui_font(s), t.muted);
        }
    }

    /// El menú del clic derecho en un fichero o una carpeta: el del explorador
    /// y el de lo encontrado al buscar en el proyecto. `open` es lo que hace
    /// «Abrir» (en un fichero).
    pub(crate) fn path_menu(&self, path: &std::path::Path, dir: bool, open: Option<Action>) -> Vec<MenuItem> {
        let path = path.to_path_buf();
        let parent = if dir { path.clone() } else { path.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| self.root.clone()) };
        let mut items = vec![];
        if let Some(open) = open {
            items.push(MenuItem::new("Abrir", "", open));
            let mut cmp = self.compare_items(crate::diff::Side::File(path.clone()));
            if let Some(first) = cmp.first_mut() {
                first.sep = true;
            }
            items.extend(cmp);
        } else {
            items.extend(self.compare_items(crate::diff::Side::File(path.clone())));
        }
        items.push(MenuItem::new("Copiar", "", Action::ExCopy(path.clone())).sep());
        items.push(MenuItem::new("Cortar", "", Action::ExCut(path.clone())));
        items.push(MenuItem::new("Pegar", "", Action::ExPaste(parent.clone())).enabled(self.file_clip.is_some()));
        items.push(MenuItem::new("Nuevo archivo…", "", Action::ExNewFile(parent.clone())).sep());
        items.push(MenuItem::new("Nueva carpeta…", "", Action::ExNewFolder(parent)));
        items.push(MenuItem::new("Renombrar…", "", Action::ExRename(path.clone())).sep());
        items.push(MenuItem::new("Eliminar…", "", Action::ExDelete(path.clone())));
        if !dir && self.settings.agent_panel {
            items.push(MenuItem::new("Añadir a la conversación con el agente de IA", "", Action::AgentAttach(path.clone())).sep());
        }
        items.push(MenuItem::new("Copiar la ruta", "", Action::CopyText(path.to_string_lossy().into_owned())).sep());
        items.push(MenuItem::new(crate::sys::REVEAL, "", Action::Reveal(path)));
        items
    }

    fn search_panel(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let ctx = ui.ctx().clone();
        let name = self.doc().map(|d| d.name.clone()).unwrap_or_default();
        let project = self.psearch.on;
        let root_name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut y = self.panel_header(ui, rect, lk, "Buscar", if project { &root_name } else { &name });
        y = self.search_scope(ui, rect, y, lk);
        if self.psearch.on {
            self.project_search_panel(ui, rect, y, lk);
            return;
        }
        let x = rect.left() + 14.0;
        let w = rect.width() - 28.0;
        let fh = (s * 2.6).round();
        let (enter, shift, ctrl) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.modifiers.ctrl));

        // Lo que se busca.
        let qid = Id::unique("search-query");
        let resp = field(ui, Rect::from_min_size(pos2(x, y), vec2(w, fh)), qid, &mut self.search.query, "Buscar (Ctrl+F)", lk, false);
        if self.search.focus == 1 {
            self.search.focus = 0;
            ui.memory_mut(|m| m.request_focus(qid));
        }
        if resp.lost_focus() && enter {
            self.find_step(!shift);
            ui.memory_mut(|m| m.request_focus(qid));
        }
        y += fh + 8.0;
        self.refresh_search();

        // ↑ ↓ y la cuenta.
        let n = self.search.matches.len();
        let bw = (s * 2.5).round();
        for (k, icon, fwd) in [(0, Icon::Up, false), (1, Icon::Down, true)] {
            let r = Rect::from_min_size(pos2(x + k as f32 * (bw + 6.0), y), vec2(bw, bw * 0.8));
            let resp = ui.interact(r, Id::unique(("search-step", k)), Sense::click());
            let rad = lk.radius.min(8.0);
            if resp.hovered() && n > 0 {
                ui.painter().rect_filled(r, rad, t.raised);
            }
            ui.painter().rect_stroke(r, rad, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
            let c = if n > 0 { t.fg } else { t.muted };
            draw_icon(ui.painter(), Rect::from_center_size(r.center(), vec2(s * 0.9, s * 0.9)), icon, c, c);
            if resp.clicked() {
                self.find_step(fwd);
            }
        }
        let count = if self.search.query.is_empty() {
            String::new()
        } else if n == 0 {
            tr("Sin resultados").into_owned()
        } else {
            let more = if n >= crate::search::MATCH_MAX { "+" } else { "" };
            match self.search.current {
                Some(i) => format!("{} {} {n}{more}", i + 1, tr("de")),
                None => tr(&format!("{n}{more} resultados")).into_owned(),
            }
        };
        ui.painter().text(pos2(x + 2.0 * (bw + 6.0) + 10.0, y + bw * 0.4), Align2::LEFT_CENTER, count, ui_font(s), t.muted);
        y += bw * 0.8 + 10.0;

        // Reemplazar (no en un Word, que es de solo lectura).
        let office = self.doc().is_some_and(|d| d.office);
        let rid = Id::unique("search-replace");
        if !office {
        let resp = field(ui, Rect::from_min_size(pos2(x, y), vec2(w, fh)), rid, &mut self.search.replace, "Reemplazar por (Ctrl+H)", lk, false);
        if self.search.focus == 2 {
            self.search.focus = 0;
            ui.memory_mut(|m| m.request_focus(rid));
        }
        if resp.lost_focus() && enter {
            if ctrl {
                self.replace_all();
            } else {
                self.replace_one();
            }
            ui.memory_mut(|m| m.request_focus(rid));
        }
        y += fh + 8.0;
        let bh = (s * 2.3).round();
        let w1 = text_w(ui.painter(), &crate::i18n::tr("Reemplazar"), ui_font(s)) + 24.0;
        let w2 = text_w(ui.painter(), &crate::i18n::tr("Reemplazar todo"), ui_font(s)) + 24.0;
        if button(ui, Rect::from_min_size(pos2(x, y), vec2(w1, bh)), Id::unique("rep-one"), "Reemplazar", lk, n > 0, false).clicked() {
            self.replace_one();
        }
        if button(ui, Rect::from_min_size(pos2(x + w1 + 6.0, y), vec2(w2.min(w - w1 - 6.0), bh)), Id::unique("rep-all"), "Reemplazar todo", lk, n > 0, false)
            .clicked()
        {
            self.replace_all();
        }
        y += bh + 8.0;
        }
        let bh = (s * 2.3).round();
        let mut ignore = self.settings.ignore_case;
        if checkbox(ui, pos2(x, y), bh, Id::unique("search-case"), "Ignorar mayúsculas", &mut ignore, lk).0 {
            self.settings.ignore_case = ignore;
            self.settings.save();
        }
        y += bh + 8.0;
        self.search_again(true);

        // La lista de líneas encontradas.
        let list = Rect::from_min_max(pos2(rect.left(), y), rect.max);
        let row_h = (s * 1.95).round();
        let n = self.search.matches.len();
        let modal = self.menu.is_some() || self.dialog.is_some();
        if !modal && ui.rect_contains_pointer(list) {
            self.search.scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        if self.search.follow {
            self.search.follow = false;
            if let Some(i) = self.search.current {
                let cy = i as f32 * row_h;
                if cy < self.search.scroll {
                    self.search.scroll = cy;
                } else if cy + row_h > self.search.scroll + list.height() {
                    self.search.scroll = cy + row_h - list.height();
                }
            }
        }
        self.search.scroll = self.search.scroll.clamp(0.0, (n as f32 * row_h - list.height()).max(0.0));
        let scroll = self.search.scroll;
        let p = ui.painter_at(list);
        let first = (scroll / row_h) as usize;
        let in_note = self.docs.get(self.active).is_some_and(|d| d.note.is_some() || d.office);
        let num_w = if in_note { 8.0 } else { s * 3.4 };
        let mut pick = None;
        if let Some(doc) = self.docs.get(self.active) {
            for i in first..n.min(first + (list.height() / row_h) as usize + 2) {
                let mut m = self.search.matches[i];
                let r = Rect::from_min_size(pos2(list.left() + 10.0, list.top() + i as f32 * row_h - scroll), vec2(list.width() - 20.0, row_h));
                let resp = ui.interact(r.intersect(list), Id::unique(("match", i)), Sense::click());
                let current = self.search.current == Some(i);
                if current {
                    p.rect_filled(r, lk.radius.min(6.0), t.raised);
                } else if resp.hovered() {
                    p.rect_filled(r, lk.radius.min(6.0), mix(t.bg, t.raised, 0.6));
                }
                // El número de la línea; en una nota no hay líneas, sino párrafos.
                let text = match self.search.spots.get(m.line).filter(|_| doc.note.is_some()) {
                    Some((_, text)) => text.clone(),
                    None => {
                        if !doc.office {
                            p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, m.line + 1, ui_font(s), t.muted);
                        }
                        if doc.buf.long_len(m.line).is_some() {
                            // De una línea larga, solo lo de alrededor.
                            let ls = doc.buf.line_start(m.line);
                            let from = m.start.saturating_sub(40);
                            let text = doc.buf.slice(ls + from, (ls + m.end + 80).min(doc.buf.line_end(m.line)));
                            m = crate::search::Match { start: m.start - from, end: m.end - from, ..m };
                            text
                        } else {
                            doc.buf.line_text(m.line)
                        }
                    }
                };
                // En un Word, la línea como se lee (sin las etiquetas del HTML).
                let (text, m) = if doc.office {
                    let (v, a, b) = crate::office::visible(&text, m.start, m.end);
                    (v, crate::search::Match { start: a, end: b, ..m })
                } else {
                    (text, m)
                };
                // El texto desde un poco antes de lo encontrado, que va resaltado.
                let chars: Vec<char> = text.chars().map(|c| if c == '\t' || c == '\n' { ' ' } else { c }).collect();
                let from = m.start.saturating_sub(14).min(chars.len());
                let lead_ws = chars[from..m.start.min(chars.len())].iter().take_while(|c| c.is_whitespace()).count();
                let from = from + lead_ws;
                let to = (m.end + 60).min(chars.len());
                let (a, b) = (m.start.min(chars.len()), m.end.min(chars.len()));
                let mut job = LayoutJob::default();
                let plain = TextFormat::simple(ui_font(s), t.fg);
                let mut hit = TextFormat::simple(ui_bold(s), if t.light { t.on_accent } else { egui::Color32::WHITE });
                hit.background = if current { t.warn } else { mix(t.ssh, t.bg, 0.45) };
                let pre: String = if from > 0 { "…".to_string() + &chars[from..a].iter().collect::<String>() } else { chars[from..a].iter().collect() };
                job.append(&pre, 0.0, plain.clone());
                job.append(&chars[a..b].iter().collect::<String>(), 0.0, hit);
                job.append(&chars[b..to].iter().collect::<String>(), 0.0, plain);
                let galley = p.layout_job(job);
                let clip = Rect::from_min_max(pos2(r.left() + num_w, r.top()), r.max).intersect(list);
                p.with_clip_rect(clip).galley(pos2(r.left() + num_w, r.center().y - galley.size().y * 0.5), galley, t.fg);
                if resp.clicked() {
                    pick = Some(i);
                }
            }
        }
        if let Some(i) = pick {
            self.select_match(i);
            self.focus = Focus::Editor;
            release_focus(&ctx);
        }
    }

    // ---- el editor, su barra y la terminal ----

    fn main_area(&mut self, ui: &mut Ui, main: Rect, lk: &Look) {
        let t = lk.t.clone();
        let s = lk.size;
        let ctx = ui.ctx().clone();
        let term_h = if self.term_open { self.settings.terminal_height.min(main.height() - 100.0).max(60.0) } else { 0.0 };
        let term_rect = Rect::from_min_max(pos2(main.left(), main.bottom() - term_h), main.max);
        let ed_full = Rect::from_min_max(main.min, pos2(main.right(), term_rect.top()));
        let modal = self.menu.is_some() || self.dialog.is_some();
        // Con la vista previa de al lado o la conversación con Claude en uso,
        // copiar y seleccionar todo son suyos.
        if (self.split.keys || self.agent.keys) && self.own_keys && !modal {
            self.view_keys(&ctx);
        }
        let (mut ed, other) = { let _t = crate::prof::t("split_rects"); self.split_rects(ui, ed_full, lk) };
        // La ruta sobre el editor.
        if self.settings.breadcrumbs && self.docs.get(self.active).is_some_and(|d| !d.is_media() && d.preview.is_none() && d.diff.is_none()) {
            let h = (s * 1.9).round();
            let bar = Rect::from_min_size(ed.min, vec2(ed.width(), h));
            { let _t = crate::prof::t("breadcrumbs"); self.breadcrumbs(ui, bar, lk); }
            ed.min.y += h;
        }

        // El editor.
        let editor_keys = self.own_keys && !modal && self.focus == Focus::Editor;
        if self.docs.is_empty() {
            self.welcome(ui, ed, lk);
            self.tabs.clear();
        } else {
            self.active = self.active.min(self.docs.len() - 1);
            // Las pestañas de paso (una versión antigua...) son de solo lectura.
            for d in self.docs.iter_mut().filter(|d| (d.temp || d.office) && d.diff.is_none()) {
                while d.buf.dirty() && d.buf.can_undo() {
                    d.undo();
                }
            }
            let viewing = self.docs[self.active].is_media() || self.docs[self.active].preview.is_some() || self.docs[self.active].sheet.is_some();
            if self.docs[self.active].note.is_some() {
                // Una nota, con su cinta.
                self.popup = None;
                self.caret_screen = None;
                // El pellizco del touchpad: el zoom de las notas, a pasos (Ctrl+rueda lo lleva la nota).
                if !modal && ui.rect_contains_pointer(ed) {
                    if let Some(n) = self.pinch.as_mut().map(|p| p.steps()).filter(|n| *n != 0) {
                        let z = &mut self.settings.note_zoom;
                        crate::preview::repeat_steps(n, |d| *z = crate::preview::zoom_step(crate::preview::clamp_zoom(*z), d));
                        self.settings_dirty = true;
                    }
                }
                if self.note_ui(ui, ed, lk, editor_keys) {
                    self.focus = Focus::Editor;
                    release_focus(&ctx);
                }
            } else if viewing {
                self.popup = None;
                self.tabs.clear();
                self.caret_screen = None;
                let root = self.root.clone();
                // Lo que se busca en el panel de Buscar (el del fichero) se marca también en la vista previa.
                let finding = self.settings.sidebar && self.side == crate::app::SideTab::Search && !self.psearch.on;
                let find = if finding { self.search.query.clone() } else { String::new() };
                let ignore_case = self.settings.ignore_case;
                let doc = &mut self.docs[self.active];
                let mut clicked = false;
                let mut link = None;
                // El pellizco del touchpad cambia el tamaño de lo que se ve.
                let over = !modal && ui.rect_contains_pointer(ed);
                // Sobre el panel de al lado, el pellizco es suyo: se le deja.
                let over_side = other.is_some_and(|r| ui.rect_contains_pointer(r));
                // A pasos, como los botones − y + de la barra de abajo.
                // En un PDF, en cambio, continuo y con inercia, como en Vista Previa.
                let pdf_here = doc.diff.is_none() && doc.image.is_none() && doc.sheet.is_none() && doc.pdf.is_some();
                let preview_here = doc.diff.is_none() && doc.image.is_none() && doc.sheet.is_none() && doc.preview.is_some();
                if !modal && (pdf_here || preview_here) {
                    self.momentum_skip.push(ed);
                }
                let mut pinch_now = None;
                let steps = match self.pinch.as_mut() {
                    Some(p) if !over_side && pdf_here => {
                        let n = p.take_now();
                        if over || n.ended {
                            pinch_now = Some(n);
                        }
                        0
                    }
                    Some(p) if !over_side => {
                        let n = p.steps();
                        if over { n } else { 0 }
                    }
                    _ => 0,
                };
                let fs = self.settings.font_size;
                // El menú del botón derecho del visor (copiar, seleccionar todo).
                let mut vmenu = None;
                // El PDF pide la imagen de la firma, o tiene el teclado en una caja suya.
                let mut pdf_pick = false;
                let mut pdf_focus = false;
                // La coincidencia a la que ha ido la vista previa (para la lista de Buscar).
                let mut picked = None;
                if let Some(dv) = doc.diff.as_mut() {
                    let (c, act) = dv.ui(ui, ed, lk, fs, !modal, editor_keys);
                    clicked = c;
                    vmenu = dv.context.take();
                    if let Some(a) = act {
                        self.actions.push(a);
                    }
                } else if let Some(img) = doc.image.as_mut() {
                    crate::preview::repeat_steps(steps, |d| img.step_zoom(d));
                    clicked = img.ui(ui, ed, lk, !modal, 1.0);
                    vmenu = img.context.take();
                    // Ctrl+C: la imagen, al portapapeles.
                    if editor_keys && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                        if let Some(p) = doc.path.clone() {
                            self.actions.push(Action::CopyImage(p));
                        }
                    }
                } else if let Some(sh) = doc.sheet.as_mut() {
                    // Un CSV visto como tabla: si el texto ha cambiado, la tabla también.
                    if sh.csv && sh.version != doc.buf.version() {
                        sh.set_csv(&doc.buf.text(), doc.buf.version());
                    }
                    crate::preview::repeat_steps(steps, |d| sh.step_zoom(d));
                    clicked = sh.ui(ui, ed, lk, !modal, editor_keys);
                    vmenu = sh.context.take();
                } else if let Some(pdf) = doc.pdf.as_mut() {
                    if let Some(n) = pinch_now {
                        pdf.pinch(n.factor, n.began, n.ended, n.active);
                    }
                    if doc.office {
                        pdf.editable = false;
                    }
                    pdf.sign_image = self.settings.pdf_signature.as_ref().map(std::path::PathBuf::from);
                    pdf.author = self.settings.pdf_author.clone();
                    clicked = pdf.ui(ui, ed, lk, !modal, editor_keys);
                    vmenu = pdf.context.take();
                    pdf_focus = pdf.holds_focus(&ctx);
                    if pdf.ask.take_if(|a| *a == crate::pdfview::PdfAsk::PickSignature).is_some() {
                        pdf_pick = true;
                    }
                } else if doc.office && doc.pages_rx.is_some() && !doc.reading {
                    // Mientras se reparte en páginas (la primera vez tarda un poco).
                    let p = ui.painter_at(ed);
                    p.rect_filled(ed, 0.0, lk.t.bg);
                    p.text(ed.center(), egui::Align2::CENTER_CENTER, tr("Preparando las páginas…"), crate::widgets::ui_font(lk.size), lk.t.muted);
                } else if doc.preview.is_some() {
                    // Deshacer y rehacer también valen aquí; copiar (Ctrl+C) y
                    // seleccionar todo (Ctrl+A) son de lo que se ve: los lleva la vista.
                    if editor_keys {
                        let events = ctx.input(|i| i.events.clone());
                        for ev in &events {
                            if let egui::Event::Key { key, pressed: true, modifiers: m, .. } = ev {
                                if m.ctrl || m.command {
                                    match key {
                                        Key::Z if m.shift => doc.redo(),
                                        Key::Z => doc.undo(),
                                        Key::Y => doc.redo(),
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    let pv = doc.preview.as_mut().unwrap();
                    pv.find = find;
                    pv.find_ignore_case = ignore_case;
                    // El pellizco: el tamaño de la vista previa (Ctrl+rueda y
                    // sus botones los lleva ella).
                    let before = pv.zoom();
                    crate::preview::repeat_steps(steps, |d| pv.step_zoom(d));
                    let base = doc.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or(root);
                    let buf = &doc.buf;
                    (clicked, link) = pv.ui(ui, ed, buf.version(), || buf.text(), &base, lk, !modal, editor_keys);
                    vmenu = pv.context.take();
                    picked = pv.picked.take();
                    // Las vistas previas que se abran luego, con el tamaño elegido.
                    if pv.zoom() != before {
                        self.settings.preview_zoom = pv.zoom();
                        self.settings_dirty = true;
                    }
                }
                if let Some((line, col)) = picked {
                    self.preview_picked(line, col);
                }
                if let Some(m) = vmenu {
                    self.view_menu(m, crate::viewsel::Target::Doc);
                }
                if clicked {
                    self.focus = Focus::Editor;
                    if !pdf_focus {
                        release_focus(&ctx);
                    }
                }
                if let Some(url) = link {
                    self.actions.push(Action::OpenLink(url));
                }
                if pdf_pick {
                    self.actions.push(Action::PdfPickSignature);
                }
            } else {
            // El pellizco sobre el texto: la letra, punto a punto (como Ctrl++ / Ctrl+-).
            if !modal && ui.rect_contains_pointer(ed) && !other.is_some_and(|r| ui.rect_contains_pointer(r)) {
                if let Some(n) = self.pinch.as_mut().map(|p| p.steps()).filter(|n| *n != 0) {
                    self.settings.font_size = (self.settings.font_size + n as f32).clamp(8.0, 40.0);
                    self.settings_dirty = true;
                }
            }
            self.docs[self.active].auto_pairs = self.settings.auto_pairs;
            if editor_keys {
                let events = ctx.input(|i| i.events.clone());
                // Las etiquetas HTML enlazadas: lo de antes de escribir.
                // (Deshacer y los atajos no: ya traen la pareja como estaba.)
                let keyed = !events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, key, modifiers, .. } if modifiers.command && !matches!(key, Key::Backspace | Key::Delete)))
                    && events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut | egui::Event::Key { pressed: true, .. }));
                let tag_pre = if keyed && self.settings.linked_tags && crate::tags::applies(self.syn.name(self.docs[self.active].syn.syntax)) {
                    crate::tags::before(&self.docs[self.active])
                } else {
                    None
                };
                let page = self.page;
                let mut typed = false;
                let mut other = false;
                // La sugerencia se ha dejado de lado (→, Intro): que no vuelva a salir ya.
                let mut dismissed = false;
                for ev in &events {
                    if self.popup.is_some() {
                        if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                            let plain = !modifiers.ctrl && !modifiers.alt && !modifiers.shift;
                            match key {
                                Key::ArrowDown if plain => {
                                    self.popup.as_mut().unwrap().step(1);
                                    continue;
                                }
                                Key::ArrowUp if plain => {
                                    self.popup.as_mut().unwrap().step(-1);
                                    continue;
                                }
                                // La sugerencia solo se pone con Tab: Intro y →
                                // la cierran y hacen lo de siempre (una línea
                                // nueva, mover el cursor).
                                Key::Enter | Key::ArrowRight => {
                                    self.popup = None;
                                    dismissed = true;
                                }
                                Key::Escape => {
                                    self.popup = None;
                                    // En Vim, Esc además vuelve al modo Normal.
                                    if !self.settings.vim {
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    let is_key = matches!(ev, egui::Event::Key { pressed: true, .. } | egui::Event::Paste(_) | egui::Event::Cut);
                    if let Some(rec) = self.macro_rec.as_mut() {
                        if matches!(ev, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_)) {
                            rec.push(ev.clone());
                        }
                    }
                    // En las notas y el Markdown: imágenes, tablas y enlaces.
                    if !self.clips.replaying && self.rich_paste_doc() {
                        let rich = match ev {
                            egui::Event::Paste(s) => self.rich_paste(Some(s)),
                            egui::Event::PasteImage(_) => self.rich_paste(None),
                            egui::Event::Key { key: Key::V, pressed: true, modifiers, .. } if modifiers.command && !modifiers.shift && !modifiers.alt
                                && !events.iter().any(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_))) => self.rich_paste(None),
                            _ => false,
                        };
                        if rich {
                            typed = true;
                            continue;
                        }
                    }
                    if matches!(ev, egui::Event::Key { key: Key::Escape, pressed: true, .. }) {
                        self.ai.ghost = None;
                        self.ai.next = None;
                    }
                    // El modo Vim: lo que no deja pasar son órdenes suyas.
                    if self.settings.vim {
                        let doc = &mut self.docs[self.active];
                        let o = self.vim.handle(doc, ev, &ctx, page, self.active);
                        if let Some(c) = o.copy {
                            ctx.copy_text(c);
                        }
                        self.actions.extend(o.actions);
                        if !o.pass {
                            if o.typed {
                                // Cambiado desde una orden: sin sugerencias.
                                other = true;
                            } else if is_key {
                                other = true;
                            }
                            continue;
                        }
                    }
                    let doc = &mut self.docs[self.active];
                    let _te = crate::prof::t("handle_event");
                    // Pegar en un documento nuevo sin lenguaje: se adivina por lo pegado.
                    let guess_after = matches!(ev, egui::Event::Paste(_)) && doc.path.is_none() && !doc.temp && doc.syn.syntax == self.syn.plain;
                    if handle_event(doc, ev, &ctx, page) {
                        typed = true;
                    } else if is_key {
                        other = true;
                    }
                    if guess_after {
                        self.guess_language();
                    }
                }
                let vim_cmd = self.settings.vim && !matches!(self.vim.mode, crate::vim::Mode::Insert | crate::vim::Mode::Replace);
                for m in std::mem::take(&mut self.tabs) {
                    if vim_cmd {
                        continue;
                    }
                    // Lo que propone la IA, con Tab.
                    if !m.shift && (self.ai.accept(&mut self.docs[self.active]) || self.next_tab()) {
                        self.popup = None;
                        other = true;
                        continue;
                    }
                    if let Some(rec) = self.macro_rec.as_mut() {
                        rec.push(egui::Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: m });
                    }
                    if !m.shift && self.try_emmet(self.popup.is_some()) {
                        self.popup = None;
                        other = true;
                    } else if self.popup.is_some() && !m.shift {
                        self.accept_completion();
                    } else if self.docs[self.active].multi() {
                        let shift = m.shift;
                        self.docs[self.active].each(|d| d.tab(shift));
                        other = true;
                    } else {
                        self.docs[self.active].tab(m.shift);
                        other = true;
                    }
                }
                if keyed && (tag_pre.is_some() || self.docs[self.active].tag_link.is_some()) {
                    crate::tags::after(&mut self.docs[self.active], tag_pre);
                }
                if typed {
                    { let _t = crate::prof::t("signature_tick"); self.signature_tick(); }
                    if self.ai_on() {
                        // Con la IA, ella sugiere (la lista sigue con Ctrl+Espacio).
                        self.popup = None;
                        self.ai.typed(&self.docs[self.active]);
                    } else if !dismissed {
                        let _t = crate::prof::t("update_completion");
                        self.update_completion(&ctx, false);
                    }
                } else if other {
                    self.popup = None;
                }
            } else {
                self.popup = None;
            }
            if self.ai_on() {
                let syntax = self.syn.name(self.docs[self.active].syn.syntax).to_string();
                let copilot = self.agent.is_copilot();
                let (cli, model) = if copilot {
                    (self.settings.copilot_cli.clone(), self.settings.copilot_suggest_model.clone())
                } else {
                    (self.settings.agent_cli.clone(), self.settings.ai_suggest_model.clone())
                };
                let diags = (self.settings.ai_next_edit && !copilot).then(|| self.next_diags());
                self.ai.tick(Some(&self.docs[self.active]), copilot, &cli, &model, &syntax, diags.as_deref(), &ctx);
            }
            let ghost = if self.ai_on() && editor_keys { self.ai.display(&self.docs[self.active]) } else { None };
            { let _t = crate::prof::t("refresh_search"); self.search_again(true); }
            let show_matches = self.search_active();
            let hints = self.eol_hints();
            let values = self.debug_values();
            let test_marks = self.test_marks();
            let cov_marks = self.coverage_marks();
            let (ai_lines, ai_bands) = self.ai_bands();
            let cx = EdCx {
                anchors: &ai_lines,
                bands: &ai_bands,
                theme: &t,
                syn: &self.syn,
                font_size: self.settings.font_size,
                focused: editor_keys,
                matches: match self.search_tabs.get(&self.docs[self.active].id) {
                    Some((_, m)) if !show_matches => m,
                    _ if show_matches => &self.search.matches,
                    _ => &[],
                },
                current: if show_matches { self.search.current } else { None },
                interactive: !modal,
                block: self.popup_rect,
                wrap: self.settings.wrap,
                margin: self.settings.margin,
                guides: self.settings.indent_guides,
                minimap: self.settings.minimap,
                sticky: self.settings.sticky_header,
                colors: self.settings.css_colors,
                git: self.settings.git_gutter,
                breakpoints: self.docs[self.active].path.as_ref().filter(|_| self.docs[self.active].remote.is_none()).map(|p| self.debug.breakpoints.get(p)),
                exec: { let _t = crate::prof::t("exec_line"); self.exec_line(self.docs[self.active].path.as_ref()) },
                spell: match self.spell_scope() {
                    crate::spell::Scope::Nothing => None,
                    _ if self.spell.bad.is_empty() => None,
                    sc => Some((sc, &self.spell.bad)),
                },
                blame: if self.settings.inline_blame { self.gitline.blame.as_ref().map(|(l, s)| (*l, s.as_str())) } else { None },
                diags: self.docs[self.active].path.as_ref().and_then(|p| self.code.diags.get(p)).map(|v| v.as_slice()).unwrap_or(&[]),
                bulb: self.code.bulb.as_ref().filter(|b| b.0 == self.docs[self.active].id).map(|b| b.2),
                hints: &hints,
                values: &values,
                rainbow: self.settings.rainbow,
                unicode: self.settings.unicode_marks,
                block_caret: self.settings.vim && self.vim.block_caret(),
                ghost: ghost.as_deref(),
                tests: &test_marks,
                coverage: &cov_marks,
            };
            let doc = &mut self.docs[self.active];
            let out = { let _t = crate::prof::t("editor_ui"); editor_ui(ui, ed, doc, &cx) };
            self.ai_rows = crate::aiedit::Rows { doc: self.docs[self.active].id, ed: Some(ed), rows: out.rows.clone() };
            self.caret_screen = out.caret.filter(|p| ed.contains(pos2(p.x, p.y - 2.0)));
            let lh = ui.fonts_mut(|f| f.row_height(&mono(self.settings.font_size))) * 1.18;
            self.page = ((ed.height() / lh) as usize).saturating_sub(1).max(1);
            if out.clicked {
                self.focus = Focus::Editor;
                self.popup = None;
                self.split.keys = false;
                self.agent.keys = false;
                release_focus(&ctx);
            }
            if out.ctrl_click {
                self.actions.push(Action::Goto(crate::code::Goto::Definition));
            }
            if self.search_tabs.contains_key(&self.docs[self.active].id)
                && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary) && i.pointer.interact_pos().is_some_and(|p| ed.contains(p)))
            {
                self.search_tab_jump();
            }
            if let Some(p) = out.bulb {
                self.bulb_clicked(p);
            }
            if let Some(l) = out.test {
                self.actions.push(Action::RunTest(Some(l)));
            }
            if let Some((i, at)) = out.hunk {
                self.gitline.view = Some((self.docs[self.active].id, i, at));
                self.gitline.can = self.hunk_can(i);
            }
            if let Some((i, c)) = out.conflict {
                self.resolve_conflict(i, c);
            }
            if let Some(l) = out.breakpoint {
                self.actions.push(Action::ToggleBreakpoint(Some(l)));
            }
            if let Some(l) = out.breakpoint_rule {
                self.breakpoint_edit(Some(l));
            }
            if let Some((a, b, c, at)) = out.color {
                let d = &self.docs[self.active];
                let orig: String = d.buf.slice(a, b);
                self.color_edit = Some((d.id, a, b, c, orig, at));
            }
            let hover = out.hover.filter(|_| !modal && self.popup.is_none());
            { let _t = crate::prof::t("hover_tick"); self.hover_tick(hover); }
            if let Some(at) = out.context {
                let sel = self.docs[self.active].has_selection();
                let d = &self.docs[self.active];
                let on_word = crate::code::word_at(d, d.caret).is_some();
                let mut items = self.spell_menu();
                let d = &self.docs[self.active];
                let mut rest = vec![
                        MenuItem::new("Deshacer", "Ctrl+Z", Action::Undo).enabled(d.buf.can_undo()),
                        MenuItem::new("Rehacer", "Ctrl+Y", Action::Redo).enabled(d.buf.can_redo()),
                        MenuItem::new("Cortar", "Ctrl+X", Action::Cut).sep().enabled(sel),
                        MenuItem::new("Copiar", "Ctrl+C", Action::Copy).enabled(sel),
                        MenuItem::new("Pegar", "Ctrl+V", Action::Paste),
                        MenuItem::new("Pegar del historial…", "Ctrl+Alt+V", Action::PasteHistory).enabled(!self.clips.list.is_empty()),
                        MenuItem::new("Eliminar", "Supr", Action::Delete).enabled(sel),
                        MenuItem::new("Seleccionar todo", "Ctrl+A", Action::SelectAll).sep(),
                        MenuItem::new("Ir a la línea…", "Ctrl+G", Action::GotoLine),
                    ];
                // En texto plano no hay definiciones ni símbolos que buscar.
                let plain = d.syn.fp || matches!(self.syntax_name(d).as_str(), "Plain Text" | "Texto plano");
                if !plain {
                    rest.extend([
                        MenuItem::new("Ir a la definición", "F12", Action::Goto(crate::code::Goto::Definition)).sep().enabled(on_word),
                        MenuItem::new("Ver la definición aquí", "Alt+F12", Action::Goto(crate::code::Goto::Peek)).enabled(on_word),
                        MenuItem::new("Ir a la declaración", "Ctrl+F12", Action::Goto(crate::code::Goto::Declaration)).enabled(on_word),
                        MenuItem::new("Ir a la implementación", "", Action::Goto(crate::code::Goto::Implementation)).enabled(on_word),
                        MenuItem::new("Buscar sus usos", "Shift+F12", Action::Goto(crate::code::Goto::References)).enabled(on_word),
                        MenuItem::new("Quién llama a esto", "Alt+Shift+H", Action::CallHierarchy(true)).enabled(on_word),
                        MenuItem::new("A qué llama esto", "", Action::CallHierarchy(false)).enabled(on_word),
                        MenuItem::new("Renombrar…", "F2", Action::RenameSymbol).enabled(on_word),
                    ]);
                }
                rest.extend([
                        MenuItem::sub("Edición", self.tools_menu()).sep(),
                        MenuItem::sub("Plegar y marcadores", self.fold_menu()),
                        MenuItem::new("Comparar…", "", Action::Compare),
                        MenuItem::new("Punto de parada", "F9", Action::ToggleBreakpoint(None)).enabled(d.path.is_some()),
                        MenuItem::new("Punto de parada con condición…", "Shift+F9", Action::EditBreakpoint).enabled(d.path.is_some()),
                    ]);
                // Claude: preguntar por lo elegido (o por el fichero).
                if self.settings.agent_panel {
                    use crate::agent::AiAsk;
                    let mut ai = Vec::new();
                    if let Some((msg, line)) = self.diag_at_caret() {
                        ai.push(MenuItem::new("Arreglar este error con el agente de IA", "", Action::AgentAsk(AiAsk::FixError(msg, line))));
                    }
                    ai.push(MenuItem::new("Editar aquí con IA…", "Ctrl+I", Action::AiInline));
                    let add = if sel { "Añadir lo elegido a la conversación" } else { "Añadir esta línea a la conversación" };
                    ai.push(MenuItem::new(add, "Alt+K", Action::AgentAsk(AiAsk::Add)));
                    ai.push(MenuItem::new("Explicar", "", Action::AgentAsk(AiAsk::Explain)).sep());
                    ai.push(MenuItem::new("Arreglar", "", Action::AgentAsk(AiAsk::Fix)));
                    ai.push(MenuItem::new("Mejorar", "", Action::AgentAsk(AiAsk::Improve)));
                    ai.push(MenuItem::new("Escribir pruebas", "", Action::AgentAsk(AiAsk::Tests)));
                    let title = if sel { "Preguntar al agente de IA por esto" } else { "Preguntar al agente de IA por el fichero" };
                    rest.insert(0, MenuItem::sub(title, ai));
                    rest[1].sep = true;
                }
                if !test_marks.is_empty() {
                    rest.push(MenuItem::new("Ejecutar esta prueba", "", Action::RunTest(None)).sep());
                    rest.push(MenuItem::new("Ejecutar las pruebas del fichero", "", Action::RunFileTests));
                    if let Some(k) = self.retest_here() {
                        let label = if self.retest.chosen.contains(&k) { "No repetir esta prueba al guardar" } else { "Repetir esta prueba al guardar" };
                        rest.push(MenuItem::new(label, "", Action::RetestHere));
                    }
                }
                if !items.is_empty() {
                    rest[0].sep = true;
                }
                items.append(&mut rest);
                self.menu = Some(Menu::new(at, items));
            }
            }
        }

        if let Some(r) = other {
            self.other_pane(ui, r, lk, modal);
        }

        // La terminal, abajo.
        if self.term_open {
            let head_h = (s * 2.1).round();
            let head = Rect::from_min_max(term_rect.min, pos2(term_rect.right(), term_rect.top() + head_h));
            let grip = Rect::from_min_max(pos2(term_rect.left(), term_rect.top() - 3.0), pos2(term_rect.right(), term_rect.top() + 3.0));
            let r = ui.interact(grip, Id::unique("term-grip"), Sense::drag());
            if r.hovered() || r.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeVertical);
            }
            if r.dragged() {
                self.settings.terminal_height = (self.settings.terminal_height - r.drag_delta().y).clamp(80.0, 1200.0);
            }
            if r.drag_stopped() {
                self.settings.save();
            }
            let focused = self.own_keys && !modal && self.focus == Focus::Terminal;
            ui.painter().rect_filled(head, 0.0, t.bg);
            ui.painter().hline(head.x_range(), head.top(), Stroke::new(if focused { 2.0 } else { 1.0 }, if r.hovered() || r.dragged() || focused { t.accent } else { t.border }));
            // Las pestañas: cada terminal, «+» y la Salida de las tareas.
            let mut x = head.left() + 8.0;
            let font = ui_font(s * 0.95);
            let mut close_term: Option<usize> = None;
            let mut pick: Option<Option<usize>> = None;
            let n = self.terms.len();
            let mut tabs: Vec<(String, Option<usize>, egui::Color32)> = (0..n)
                .map(|i| {
                    let tp = &self.terms[i];
                    let name = if tp.title.is_empty() { format!("{} {}", tr("Terminal"), i + 1) } else { tp.title.clone() };
                    (name, Some(i), t.green)
                })
                .collect();
            if self.output.started.is_some() {
                let c = match self.output.code {
                    _ if self.output.running => t.warn,
                    Some(Some(0)) => t.green,
                    _ => t.red,
                };
                tabs.push((format!("{} · {}", tr("Salida"), self.output.title), None, c));
            }
            if let Some(ds) = &self.debug.session {
                let c = match ds.state {
                    crate::debug::State::Stopped => t.accent,
                    crate::debug::State::Ended => t.muted,
                    _ => t.warn,
                };
                tabs.push((format!("{} · {}", tr("Depurar"), ds.title), Some(DEBUG_TAB), c));
            }
            for (name, which, dot) in tabs {
                let on = match which {
                    Some(DEBUG_TAB) => self.debug.show,
                    Some(i) => !self.debug.show && !self.show_output && i == self.term_cur,
                    None => !self.debug.show && self.show_output,
                };
                let label = elide(ui.painter(), &name, font.clone(), 220.0);
                let w = text_w(ui.painter(), &label, font.clone()) + 46.0;
                let r = Rect::from_min_size(pos2(x, head.top() + 3.0), vec2(w, head.height() - 6.0));
                let resp = ui.interact(r, Id::unique(("bottom-tab", which.map(|i| i as i64 + 1).unwrap_or(-5))), Sense::click());
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 5.0, if on { t.raised } else { mix(t.bg, t.raised, 0.5) });
                }
                ui.painter().circle_filled(pos2(r.left() + 11.0, r.center().y), 3.5, dot);
                ui.painter().text(pos2(r.left() + 21.0, r.center().y), Align2::LEFT_CENTER, &label, font.clone(), if on { t.fg } else { t.muted });
                let cr = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
                if (on || resp.hovered()) && icon_button(ui, cr, Id::unique(("bottom-close", which.map(|i| i as i64 + 1).unwrap_or(-5))), Icon::Close, lk, false, true).clicked() {
                    match which {
                        Some(DEBUG_TAB) => {
                            self.stop_debug();
                            self.debug.show = false;
                        }
                        Some(i) => close_term = Some(i),
                        None => {
                            self.stop_task();
                            self.output = crate::tasks::Output { last: self.output.last.clone(), ..Default::default() };
                            self.show_output = false;
                        }
                    }
                } else if resp.clicked() {
                    pick = Some(which);
                }
                x += w + 4.0;
            }
            let plus = Rect::from_center_size(pos2(x + 12.0, head.center().y), vec2(22.0, 22.0));
            let pr = icon_button(ui, plus, Id::unique("term-new"), Icon::Plus, lk, false, true);
            if pr.clicked() {
                self.actions.push(Action::NewTerminal);
            }
            pr.on_hover_text(tr("Otra terminal"));
            let tasks = Rect::from_center_size(pos2(x + 40.0, head.center().y), vec2(22.0, 22.0));
            let tr_ = icon_button(ui, tasks, Id::unique("term-tasks"), Icon::Play, lk, false, true);
            if tr_.clicked() {
                self.actions.push(Action::Tasks);
            }
            tr_.on_hover_text(tr("Tareas (F5 repite la última)"));
            if let Some(w) = pick {
                self.debug.show = w == Some(DEBUG_TAB);
                match w {
                    Some(DEBUG_TAB) => {}
                    Some(i) => {
                        self.term_cur = i;
                        self.show_output = false;
                        self.focus = Focus::Terminal;
                        release_focus(&ctx);
                    }
                    None => self.show_output = true,
                }
            }
            if let Some(i) = close_term {
                self.terms.remove(i);
                self.term_cur = self.term_cur.min(self.terms.len().saturating_sub(1));
            }
            let close = Rect::from_center_size(pos2(head.right() - 16.0, head.center().y), vec2(22.0, 22.0));
            let cresp = icon_button(ui, close, Id::unique("term-close"), Icon::ChevronDown, lk, false, true);
            if cresp.clicked() {
                self.term_open = false;
                self.focus = Focus::Editor;
            }
            cresp.on_hover_text(tr("Ocultar (Ctrl+J)"));
            let body = Rect::from_min_max(pos2(term_rect.left(), head.bottom()), term_rect.max);
            if self.debug.show && self.debug.session.is_some() {
                self.debug_ui(ui, body, lk);
                self.tabs.clear();
            } else if self.show_output && self.output.started.is_some() {
                self.output_ui(ui, body, lk);
                self.tabs.clear();
            } else {
                if focused {
                    // Los Tab apartados son suyos.
                    let tabs = std::mem::take(&mut self.tabs);
                    if let Some(tp) = self.terms.get(self.term_cur) {
                        for m in tabs {
                            tp.write(if m.shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() });
                        }
                    }
                }
                let cur = self.term_cur;
                if let Some(tp) = self.terms.get_mut(cur) {
                    let live = self.menu.is_none() && self.dialog.is_none();
                    tp.can_fix = self.settings.agent_panel;
                    if tp.ui(ui, body, &t, self.settings.font_size, focused, live) {
                        self.focus = Focus::Terminal;
                        self.popup = None;
                        release_focus(&ctx);
                    }
                    if let Some(at) = tp.menu_at.take() {
                        let sel = tp.selected().is_some();
                        let mut items = vec![MenuItem::new("Copiar", "Ctrl+Shift+C", Action::TermCopy).enabled(sel), MenuItem::new("Pegar", "Ctrl+Shift+V", Action::TermPaste)];
                        let order = tp.menu_order.take();
                        let failed = order.and_then(|n| tp.order(Some(n))).is_some_and(|o| matches!(o.state, Some(crate::orders::State::Done(c)) if c != 0));
                        if order.is_some() {
                            items.push(MenuItem::new("Copiar la salida de esta orden", "", Action::TermCopyOutput(order)).sep());
                            items.push(MenuItem::new("Orden anterior", "Ctrl+Shift+Arriba", Action::TermJump(true)));
                            items.push(MenuItem::new("Orden siguiente", "Ctrl+Shift+Abajo", Action::TermJump(false)));
                        }
                        if failed && self.settings.agent_panel {
                            items.push(MenuItem::new("Que lo arregle el agente", "", Action::AiFixOrder(order)).sep());
                        }
                        if self.settings.agent_panel {
                            items.push(MenuItem::new("Explicar con IA", "", Action::AiTerminal(true)).sep());
                            items.push(MenuItem::new("Arreglar con IA", "", Action::AiTerminal(false)));
                        }
                        self.menu = Some(Menu::new(at, items));
                    }
                    if let Some(n) = tp.fix.take() {
                        self.actions.push(Action::AiFixOrder(Some(n)));
                    }
                    match tp.link.take() {
                        Some(crate::terminal::TermLink::File(p, line, col)) => self.open_ref(&p.to_string_lossy(), line, col),
                        Some(crate::terminal::TermLink::Url(u)) => self.actions.push(Action::OpenLink(u)),
                        None => {}
                    }
                } else {
                    ui.painter().rect_filled(body, 0.0, t.surface);
                }
                // Las que se han cerrado (exit) se quitan.
                let before = self.terms.len();
                self.terms.retain(|tp| !tp.exited);
                if self.terms.len() != before {
                    self.term_cur = self.term_cur.min(self.terms.len().saturating_sub(1));
                }
                if self.terms.is_empty() && self.output.started.is_none() && self.debug.session.is_none() {
                    self.term_open = false;
                    self.focus = Focus::Editor;
                } else if self.terms.is_empty() && self.output.started.is_none() {
                    self.debug.show = true;
                } else if self.terms.is_empty() {
                    self.show_output = true;
                }
            }
        }
    }

    /// La pestaña Salida: lo que escribe la tarea, con los `fichero:línea` pulsables.
    fn output_ui(&mut self, ui: &mut Ui, body: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(body);
        p.rect_filled(body, 0.0, t.surface);
        let font = mono(self.settings.font_size * 0.95);
        let lh = (ui.fonts_mut(|f| f.row_height(&font)) * 1.15).round();
        // La barra: estado, tiempo y botones.
        let bar = Rect::from_min_size(body.min, vec2(body.width(), (s * 2.0).round()));
        p.rect_filled(bar, 0.0, crate::theme::mix(t.surface, t.bg, 0.5));
        let state = if self.output.running {
            format!("{} · {:.1} s", tr("En marcha"), self.output.started.map(|s| s.elapsed().as_secs_f32()).unwrap_or(0.0))
        } else {
            match self.output.code {
                Some(Some(0)) => format!("{} · {:.1} s", tr("Terminó bien"), self.output.took.as_secs_f32()),
                Some(Some(c)) => format!("{} ({c}) · {:.1} s", tr("Falló"), self.output.took.as_secs_f32()),
                _ => tr("Detenida").into_owned(),
            }
        };
        let color = if self.output.running { t.warn } else if self.output.code == Some(Some(0)) { t.green } else { t.red };
        let br = Rect::from_min_size(pos2(bar.right() - 110.0, bar.top() + 3.0), vec2(100.0, bar.height() - 6.0));
        // El estado primero; la orden, cortada antes del botón.
        let mut left = br.left();
        if self.settings.agent_panel && !self.output.running && matches!(self.output.code, Some(Some(c)) if c != 0) {
            let w = text_w(ui.painter(), &tr("Arreglar con IA"), ui_font(s)) + 26.0;
            let fr = Rect::from_min_size(pos2(br.left() - w - 8.0, br.top()), vec2(w, br.height()));
            if outline_button(ui, fr, Id::unique("task-ai-fix"), "Arreglar con IA", lk, true).clicked() {
                self.actions.push(Action::AiFixOutput);
            }
            left = fr.left();
        }
        let tp = ui.painter_at(Rect::from_min_max(bar.min, pos2(left - 10.0, bar.bottom())));
        let r = tp.text(pos2(bar.left() + 12.0, bar.center().y), Align2::LEFT_CENTER, &state, ui_font(s * 0.92), color);
        tp.text(pos2(r.right() + 14.0, bar.center().y), Align2::LEFT_CENTER, short_cmd(&self.output.cmd), ui_font(s * 0.92), t.muted);
        if self.output.running {
            if outline_button(ui, br, Id::unique("task-stop"), "Detener", lk, true).clicked() {
                self.stop_task();
            }
        } else if outline_button(ui, br, Id::unique("task-again"), "Repetir", lk, true).clicked() {
            self.actions.push(Action::RerunTask);
        }
        if self.output.running {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        let list = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max);
        let total = self.output.lines.len() as f32 * lh + 8.0;
        let max = (total - list.height()).max(0.0);
        if ui.rect_contains_pointer(list) {
            let d = ui.input(|i| i.smooth_scroll_delta().y);
            if d != 0.0 {
                self.output.scroll -= d;
                self.output.follow = false;
            }
        }
        if self.output.follow {
            self.output.scroll = max;
        }
        self.output.scroll = self.output.scroll.clamp(0.0, max);
        if self.output.scroll >= max - 1.0 {
            self.output.follow = true;
        }
        let lp = ui.painter_at(list);
        let first = (self.output.scroll / lh) as usize;
        let rows = (list.height() / lh) as usize + 2;
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let mut open: Option<(String, usize, usize)> = None;
        for (k, line) in self.output.lines.iter().enumerate().skip(first).take(rows) {
            let y = list.top() + 4.0 + k as f32 * lh - self.output.scroll;
            let color = match crate::tasks::tone(line) {
                crate::tasks::Tone::Error => t.red,
                crate::tasks::Tone::Warning => t.warn,
                crate::tasks::Tone::Plain if k == 0 => t.muted,
                crate::tasks::Tone::Plain => t.fg,
            };
            lp.text(pos2(list.left() + 12.0, y), Align2::LEFT_TOP, line, font.clone(), color);
            for (a, b, path, ln, col) in crate::tasks::file_refs(line) {
                let x0 = list.left() + 12.0 + a as f32 * cw;
                let r = Rect::from_min_max(pos2(x0, y), pos2(x0 + (b - a) as f32 * cw, y + lh));
                let resp = ui.interact(r, Id::unique(("outref", k, a)), Sense::click());
                let c = if resp.hovered() { t.accent } else { t.blue };
                lp.hline(r.x_range(), r.bottom() - 2.0, egui::Stroke::new(1.0, c));
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    open = Some((path, ln, col));
                }
            }
        }
        if let Some((path, ln, col)) = open {
            self.open_ref(&path, ln, col);
            self.focus = Focus::Editor;
        }
    }

    fn welcome(&mut self, ui: &mut Ui, rect: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, t.surface);
        let c = rect.center();
        draw_icon(&p, Rect::from_center_size(pos2(c.x, c.y - 90.0), vec2(130.0, 130.0)), Icon::Logo, t.accent, t.vnc);
        p.text(pos2(c.x, c.y + 4.0), Align2::CENTER_CENTER, APP_NAME, ui_bold(s * 1.7), t.fg);
        let lines = [
            ("Ctrl+N", "Nuevo archivo"),
            ("Ctrl+O", "Abrir archivo"),
            ("Ctrl+Shift+O", "Abrir carpeta"),
            ("Ctrl+J", "Terminal"),
            ("Ctrl+F", "Buscar"),
            ("Alt+clic", "Otro cursor"),
        ];
        for (i, (k, what)) in lines.iter().enumerate() {
            let y = c.y + 50.0 + i as f32 * s * 1.9;
            p.text(pos2(c.x - 12.0, y), Align2::RIGHT_CENTER, tr(what), ui_font(s), t.muted);
            p.text(pos2(c.x + 12.0, y), Align2::LEFT_CENTER, *k, ui_bold(s), t.fg);
        }
    }

    fn completion_popup(&mut self, ui: &mut Ui, full: Rect, lk: &Look) {
        self.popup_rect = None;
        let (Some(popup), Some(at)) = (self.popup.as_ref(), self.caret_screen) else { return };
        if popup.items.is_empty() {
            return;
        }
        let t = &lk.t;
        let fs = self.settings.font_size;
        let row_h = (fs * 1.75).round();
        let n = popup.items.len().min(SHOWN);
        let w = 400.0f32.min(full.width() - 20.0);
        let h = n as f32 * row_h + 8.0;
        let mut rect = Rect::from_min_size(pos2(at.x - 8.0, at.y + 3.0), vec2(w, h));
        if rect.bottom() > full.bottom() - 4.0 {
            rect = rect.translate(vec2(0.0, -(h + fs * 1.6 + 6.0)));
        }
        if rect.right() > full.right() - 4.0 {
            rect = rect.translate(vec2(full.right() - 4.0 - rect.right(), 0.0));
        }
        self.popup_rect = Some(rect);
        ui.interact(rect, Id::unique("popup-bg"), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(rect.translate(vec2(0.0, 3.0)).expand(2.0), lk.radius + 2.0, alpha(egui::Color32::BLACK, if t.light { 0.10 } else { 0.25 }));
        p.rect_filled(rect, lk.radius, t.surface);
        p.rect_stroke(rect, lk.radius, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        let mut pick = None;
        let (scroll, sel) = (popup.scroll, popup.sel);
        for k in 0..n {
            let i = scroll + k;
            let Some(item) = popup.items.get(i) else { break };
            let r = Rect::from_min_size(pos2(rect.left() + 4.0, rect.top() + 4.0 + k as f32 * row_h), vec2(w - 8.0, row_h));
            let resp = ui.interact(r, Id::unique(("popup", k)), Sense::click());
            let on = i == sel;
            if on {
                p.rect_filled(r, lk.radius.min(5.0), t.accent);
            } else if resp.hovered() {
                p.rect_filled(r, lk.radius.min(5.0), t.raised);
            }
            let fg = if on { t.on_accent } else { t.fg };
            let label = elide(&p, &item.label, mono(fs), w * 0.62);
            let lw = text_w(&p, &label, mono(fs));
            p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, mono(fs), fg);
            if !item.detail.is_empty() {
                let detail = elide(&p, &tr(&item.detail), ui_font(lk.size * 0.92), (w - lw - 40.0).max(0.0));
                p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, detail, ui_font(lk.size * 0.92), if on { t.on_accent } else { t.muted });
            }
            if resp.clicked() {
                pick = Some(i);
            }
        }
        // El esqueleto elegido, a la vista al lado de la lista.
        if let Some(body) = popup.items.get(sel).and_then(|it| it.snippet.as_ref()) {
            let text = body.replace('\t', "    ").replacen("$0", "", 1);
            let galley = p.layout_no_wrap(text, mono(fs * 0.92), t.fg);
            let size = galley.size() + vec2(24.0, 18.0);
            let mut r = Rect::from_min_size(pos2(rect.right() + 6.0, rect.top()), size);
            if r.right() > full.right() - 4.0 {
                r = Rect::from_min_size(pos2(rect.left() - 6.0 - size.x, rect.top()), size);
            }
            p.rect_filled(r.translate(vec2(0.0, 3.0)).expand(2.0), lk.radius + 2.0, alpha(egui::Color32::BLACK, if t.light { 0.10 } else { 0.25 }));
            p.rect_filled(r, lk.radius, t.raised);
            p.rect_stroke(r, lk.radius, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
            p.galley(r.min + vec2(12.0, 9.0), galley, t.fg);
        }
        if let Some(i) = pick {
            if let Some(pp) = self.popup.as_mut() {
                pp.sel = i;
            }
            self.accept_completion();
        }
    }

    // ---- la línea de estado ----

    /// El panel de la barra lateral que toque, con su borde para cambiar el ancho.
    fn side_panel(&mut self, ui: &mut Ui, side: Rect, lk: &Look) {
        let t = lk.t.clone();
        match self.side_shown() {
            SideTab::Explorer => { let _t = crate::prof::t("explorer"); self.explorer_panel(ui, side, lk) }
            SideTab::Tabs => self.tabs_panel(ui, side, lk),
            SideTab::Outline => self.outline_panel(ui, side, lk),
            SideTab::Snippets => self.snippets_panel(ui, side, lk),
            SideTab::Notes => self.notes_panel(ui, side, lk),
            SideTab::Search => self.search_panel(ui, side, lk),
            SideTab::Git => self.git_panel(ui, side, lk),
            SideTab::Tests => self.tests_panel(ui, side, lk),
            SideTab::Pdf => self.pdf_panel(ui, side, lk),
        }
        // El borde: se arrastra para cambiar el ancho.
        let grip = Rect::from_min_max(pos2(side.right() - 3.0, side.top()), pos2(side.right() + 3.0, side.bottom()));
        let r = ui.interact(grip, Id::unique("side-grip"), Sense::drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            self.settings.sidebar_width = (self.settings.sidebar_width + r.drag_delta().x).clamp(160.0, 700.0);
        }
        if r.drag_stopped() {
            self.settings.save();
        }
        ui.painter().vline(side.right(), side.y_range(), Stroke::new(1.0, if r.hovered() || r.dragged() { t.accent } else { t.border }));
    }

    fn status_bar(&mut self, ui: &mut Ui, bar: Rect, lk: &Look) {
        let t = &lk.t;
        let s = lk.size;
        let p = ui.painter_at(bar);
        p.rect_filled(bar, 0.0, t.bg);
        p.hline(bar.x_range(), bar.top(), Stroke::new(1.0, t.border));
        let y = bar.center().y;
        let mut right = String::new();
        let mut pdf_at: Option<f32> = None;
        let mut lang: Option<String> = None;
        let mut problems = (0usize, 0usize);
        let mut ai_at: Option<f32> = None;
        let mut fault = None;
        // A la izquierda, sus botones en el orden elegido.
        let side = bar.height() * 1.25;
        let mut bx = bar.left() + 4.0;
        for key in bar_order(&self.settings.bottom_buttons, BOTTOM_BUTTONS) {
            let r = Rect::from_min_max(pos2(bx, bar.top() + 3.0), pos2(bx + side, bar.bottom() - 2.0));
            bx += side + 3.0;
            match key {
                "sidebar" => {
                    let resp = icon_button(ui, r, Id::unique("status-sidebar"), Icon::Sidebar, lk, if self.zen { self.zen_side } else { self.settings.sidebar }, true);
                    if resp.clicked() {
                        self.actions.push(Action::ToggleSidebar);
                    }
                    resp.on_hover_text(tr("Barra lateral (Ctrl+B)"));
                }
                "terminal" => {
                    let resp = icon_button(ui, r, Id::unique("status-term"), Icon::Terminal, lk, self.term_open, true);
                    if resp.clicked() {
                        if self.term_open {
                            self.term_open = false;
                            self.focus = Focus::Editor;
                        } else {
                            self.actions.push(Action::ToggleTerminal);
                        }
                    }
                    resp.on_hover_text(tr("Terminal (Ctrl+J)"));
                }
                "fullscreen" => {
                    let full = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
                    let resp = icon_button(ui, r, Id::unique("status-f11"), Icon::Fullscreen, lk, full, true);
                    if resp.clicked() {
                        self.actions.push(Action::ToggleFullscreen);
                    }
                    resp.on_hover_text(tr("Pantalla completa (F11)"));
                }
                "split" => {
                    let has = self.doc().is_some();
                    let resp = icon_button(ui, r, Id::unique("status-split"), Icon::Split, lk, self.split.view.is_some(), true);
                    if resp.clicked() && has {
                        self.actions.push(Action::ToggleSplit);
                    }
                    resp.on_hover_text(tr("Vista partida (Ctrl+\\)"));
                }
                "wrap" => {
                    let resp = icon_button(ui, r, Id::unique("status-wrap"), Icon::Wrap, lk, self.settings.wrap, true);
                    if resp.clicked() {
                        self.actions.push(Action::ToggleWrap);
                    }
                    resp.on_hover_text(tr("Ajustar las líneas largas (Alt+Z)"));
                }
                // Mostrar: encender y apagar lo que se ve y las sugerencias (el
                // menú se abre hacia arriba, encima de la barra).
                "show" => {
                    let open = self.menu.is_some() && self.show_at.is_some_and(|a| (a.x - r.left()).abs() < 1.0);
                    let resp = icon_button(ui, r, Id::unique("status-show"), Icon::Eye, lk, open, true);
                    if resp.clicked() {
                        let row_h = (lk.size * 2.25).round();
                        let seps = crate::show::ALL.iter().filter(|a| a.4).count() + 1;
                        let h = (crate::show::ALL.len() + 1) as f32 * row_h + seps as f32 * 9.0 + 12.0;
                        let at = pos2(r.left(), bar.top() - h - 4.0);
                        self.show_at = Some(at);
                        self.menu = Some(self.show_menu(at));
                    }
                    resp.on_hover_text(tr("Mostrar u ocultar: minimapa, cabecera fija, guías, sugerencias, IA…"));
                }
                _ => bx -= side + 3.0,
            }
        }
        let mut x = bx + 11.0;
        // Una tarea en marcha con su salida oculta: su nombre y el tiempo (clic: verla).
        if self.output.running && !(self.term_open && self.show_output) {
            let secs = self.output.started.map(|s| s.elapsed().as_secs_f32()).unwrap_or(0.0);
            let text = format!("{} · {}", self.output.title, crate::tasks::duration(secs));
            let w = text_w(&p, &text, ui_font(s)) + 26.0;
            let r = Rect::from_min_size(pos2(x - 4.0, bar.top() + 3.0), vec2(w, bar.height() - 5.0));
            let resp = ui.interact(r, Id::unique("status-task"), Sense::click());
            p.rect_filled(r, 4.0, alpha(t.warn, if resp.hovered() { 0.28 } else { 0.16 }));
            p.circle_filled(pos2(r.left() + 10.0, y), 3.5, t.warn);
            p.text(pos2(r.left() + 19.0, y), Align2::LEFT_CENTER, &text, ui_font(s), t.fg);
            if resp.clicked() {
                self.show_output = true;
                self.term_open = true;
            }
            x = r.right() + 12.0;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        if let Some(doc) = self.doc() {
            let dirty = doc.dirty() || doc.note.as_ref().is_some_and(|n| n.dirty);
            p.circle_filled(pos2(x, y), 4.0, if dirty { t.warn } else { t.green });
            x += 14.0;
            let state = if let Some(nv) = &doc.note {
                if nv.dirty {
                    "Nota · guardando…"
                } else {
                    "Nota · guardada"
                }
            } else if doc.diff.is_some() {
                "Comparación"
            } else if doc.pdf.as_ref().is_some_and(|p| p.editable && !doc.office) {
                if dirty {
                    "Sin guardar"
                } else {
                    "PDF"
                }
            } else if doc.is_media() || doc.temp || doc.office {
                "Solo lectura"
            } else if doc.preview.is_some() {
                "Vista previa"
            } else if dirty {
                "Sin guardar"
            } else if doc.path.is_some() {
                "Guardado"
            } else {
                "Nuevo"
            };
            let state = tr(state);
            let state: &str = &state;
            p.text(pos2(x, y), Align2::LEFT_CENTER, state, ui_bold(s), t.fg);
            x += text_w(&p, state, ui_bold(s)) + 18.0;
            // Lo que no se pudo guardar o subir se queda a la vista: al
            // pulsarlo dice qué pasó, qué se conserva y cómo seguir.
            if let Some(f) = &doc.fault {
                let name = tr(f.title());
                let w = text_w(&p, &name, ui_bold(s * 0.9)) + 14.0;
                let r = Rect::from_min_size(pos2(x - 4.0, bar.top() + 4.0), vec2(w, bar.height() - 7.0));
                let resp = ui.interact(r, Id::unique("status-fault"), Sense::click());
                p.rect_filled(r, 4.0, alpha(t.red, if resp.hovered() { 0.36 } else { 0.22 }));
                p.text(r.center(), Align2::CENTER_CENTER, &name, ui_bold(s * 0.9), t.red);
                fault = resp.clicked().then_some(doc.id);
                resp.on_hover_text(tr("Ver qué ha pasado y qué se puede hacer"));
                x = r.right() + 14.0;
            }
            // Las sugerencias de la IA (solo con código): el botón va aquí.
            if self.is_ai_code() {
                ai_at = Some(x - 4.0);
                x += text_w(&p, &tr("IA"), ui_bold(s * 0.9)) + s * 1.2 + 30.0;
            }
            // El modo Vim: el modo en una ficha y, al lado, lo que se está tecleando.
            if self.settings.vim && doc.pdf.is_none() && doc.note.is_none() && doc.diff.is_none() && !doc.is_media() {
                let v = &self.vim;
                let name = tr(v.mode.name());
                let w = text_w(&p, &name, ui_bold(s * 0.9)) + 14.0;
                let r = Rect::from_min_size(pos2(x - 4.0, bar.top() + 4.0), vec2(w, bar.height() - 7.0));
                let col = match v.mode {
                    crate::vim::Mode::Normal => t.accent,
                    crate::vim::Mode::Insert => t.green,
                    crate::vim::Mode::Replace => t.red,
                    _ => t.warn,
                };
                p.rect_filled(r, 4.0, alpha(col, 0.22));
                p.text(r.center(), Align2::CENTER_CENTER, &name, ui_bold(s * 0.9), col);
                x = r.right() + 10.0;
                let st = v.status();
                if !st.is_empty() {
                    let font = crate::widgets::mono(s);
                    p.text(pos2(x, y), Align2::LEFT_CENTER, &st, font.clone(), if v.msg.is_some() && v.cmd.is_none() { t.muted } else { t.fg });
                    x += text_w(&p, &st, font) + 14.0;
                }
            }
            // En un PDF, sus botones (página, buscar…) justo al lado.
            if let Some(pdf) = doc.pdf.as_ref() {
                pdf_at = Some(x - 6.0);
                x += pdf.status_width(bar.height() - 4.0, lk, &p);
            }
            let syntax = self.syn.set.syntaxes()[doc.syn.syntax].name.clone();
            if let Some(dv) = &doc.diff {
                right = if dv.same() { tr("Son iguales").into_owned() } else { tr(&format!("{} añadidas · {} borradas · {} cambiadas", dv.added, dv.deleted, dv.changed)).into_owned() };
            } else if let Some(img) = &doc.image {
                right = img.info().to_string();
            } else if doc.pdf.is_some() {
                // La página va a la izquierda, con sus botones.
            } else if let Some(nv) = &doc.note {
                right = nv.stats();
            } else {
                let (line, col) = doc.buf.line_col(doc.caret.min(doc.buf.len_chars()));
                let sel = if doc.multi() {
                    format!(" · {} {}", doc.extra.len() + 1, tr("cursores"))
                } else {
                    doc.selection().map(|(a, b)| format!(" ({} {})", b - a, tr("elegidos"))).unwrap_or_default()
                };
                let lsp = self.lsp_name(&syntax).map(|n| format!(" · {n}")).unwrap_or_default();
                right = format!(
                    "{} {}, Col {}{sel} · {} · {} · {}{lsp}",
                    tr("Lín"),
                    line + 1,
                    col + 1,
                    if doc.indent == "\t" { "Tab".to_string() } else { format!("{} {}", doc.indent.len(), tr("esp.")) },
                    doc.encoding(),
                    if doc.cr_only { "CR" } else if doc.crlf { "CRLF" } else { "LF" }
                );
                if self.macro_rec.is_some() {
                    right = format!("● {} · {right}", tr("Grabando macro"));
                }
                lang = Some(self.syntax_name(doc));
                problems = crate::code::count(self.diags_of(doc));
            }
        }
        if let Some(id) = fault {
            self.actions.push(Action::ShowFault(id));
        }
        if let Some(px) = pdf_at {
            if let Some(pdf) = self.docs.get_mut(self.active).and_then(|d| d.pdf.as_mut()) {
                pdf.status_ui(ui, px, bar, lk);
            }
        }
        if let Some(ax) = ai_at {
            // Con OpenCode, Codex o uno de agentes.json no hay sugerencias (en pausa).
            let paused = !self.agent.suggests();
            let on = self.settings.ai_suggest && !paused;
            let label = tr("IA");
            let isz = s * 1.2;
            let w = text_w(&p, &label, ui_bold(s * 0.9)) + isz + 22.0;
            let r = Rect::from_min_size(pos2(ax, bar.top() + 3.0), vec2(w, bar.height() - 5.0));
            let resp = ui.interact(r, Id::unique("status-ai"), Sense::click());
            let col = if self.ai.error.is_some() && on { t.red } else if on { t.accent } else { t.muted };
            if on || resp.hovered() {
                p.rect_filled(r, 4.0, alpha(col, if resp.hovered() { 0.28 } else { 0.18 }));
            }
            let icon = if self.agent.suggests() { self.agent.icon() } else { Icon::Claude };
            draw_icon(&p, Rect::from_center_size(pos2(r.left() + 7.0 + isz * 0.5, y), vec2(isz, isz)), icon, col, col);
            p.text(pos2(r.left() + 11.0 + isz, y), Align2::LEFT_CENTER, &label, ui_bold(s * 0.9), col);
            if on && self.ai.busy() {
                // Pensando: un punto que late.
                let a = (ui.input(|i| i.time) * 4.0).sin() as f32 * 0.5 + 0.5;
                p.circle_filled(pos2(r.right() - 4.0, r.top() + 4.0), 2.6, alpha(col, 0.3 + 0.7 * a));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
            if resp.clicked() {
                self.actions.push(Action::ToggleAiSuggest);
            }
            let tip = match (&self.ai.error, on) {
                _ if paused && self.settings.ai_suggest => tr(&format!("Sugerencias de la IA: en pausa ({} no sugiere; las dan Claude o GitHub Copilot)", self.agent.name())).into_owned(),
                (Some(e), true) => format!("{} ({}) · {e}", tr("Sugerencias de la IA"), self.agent.name()),
                (_, true) => format!("{} · {}", tr("Sugerencias de la IA: encendidas (Tab pone lo propuesto)"), self.agent.name()),
                _ => tr("Sugerencias de la IA: apagadas").into_owned(),
            };
            resp.on_hover_text(tip);
        }
        // A la derecha del todo, el botón del agente (si está activado): el
        // que esté elegido, Claude u otro de agentes.json.
        let mut right_edge = bar.right() - 12.0;
        if self.settings.agent_panel {
            let w = bar.height() + 6.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 2.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-claude"), Sense::click());
            let on = self.agent.open;
            let color = self.agent.color();
            if resp.hovered() || on {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), if on { alpha(color, 0.22) } else { t.raised });
            }
            draw_icon(&p, Rect::from_center_size(r.center(), vec2(s * 1.05, s * 1.05)), self.agent.icon(), color, color);
            if self.agent.running {
                p.circle_filled(pos2(r.right() - 4.0, r.top() + 4.0), 3.0, t.warn);
            }
            let usage = crate::usage::has_usage(&self.agent.cur);
            if resp.clicked() {
                self.actions.push(Action::ToggleAgent);
            }
            if resp.secondary_clicked() {
                self.actions.push(if usage { Action::AgentUsage(pos2(r.right(), bar.top() - 6.0)) } else { Action::PickAgent });
            }
            if usage {
                resp.on_hover_text(tr(&format!("{} (Ctrl+Shift+A) · clic derecho: uso y modelo", self.agent.name())));
            } else {
                resp.on_hover_text(tr(&format!("{} (Ctrl+Shift+A) · clic derecho: cambiar de agente", self.agent.name())));
            }
            right_edge = self.agent_diff_status(ui, r.left() - 6.0, bar, lk) - 4.0;
        }
        // El zoom de lo que se ve (letra, vista previa, nota, imagen o PDF):
        // [−] [100 %] [+], a la izquierda del agente.
        if let Some(pct) = self.zoom_label() {
            let h = bar.height() - 5.0;
            let lw = text_w(&p, &pct, ui_font(s)).max(text_w(&p, "100 %", ui_font(s))) + 12.0;
            let plus = Rect::from_min_max(pos2(right_edge - h, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let label = Rect::from_min_max(pos2(plus.left() - lw, plus.top()), pos2(plus.left(), plus.bottom()));
            let minus = Rect::from_min_max(pos2(label.left() - h, plus.top()), pos2(label.left(), plus.bottom()));
            let rm = icon_button(ui, minus, Id::unique("status-zoom-out"), Icon::Minimize, lk, false, true);
            let rl = ui.interact(label, Id::unique("status-zoom-0"), Sense::click());
            if rl.hovered() {
                p.rect_filled(label, lk.radius.min(label.height() * 0.5), t.raised);
            }
            p.text(label.center(), Align2::CENTER_CENTER, &pct, ui_font(s), t.fg);
            let rp = icon_button(ui, plus, Id::unique("status-zoom-in"), Icon::Plus, lk, false, true);
            for (resp, d) in [(&rm, -1), (&rl, 0), (&rp, 1)] {
                if resp.clicked() {
                    self.actions.push(Action::Zoom(d));
                }
            }
            rm.on_hover_text(tr("Alejar (Ctrl+-)"));
            rl.on_hover_text(tr("Tamaño normal (Ctrl+0)"));
            rp.on_hover_text(tr("Acercar (Ctrl++)"));
            right_edge = minus.left() - 8.0;
            // En un PDF: la página entera y dos páginas a la vez.
            if let Some(two) = self.doc().and_then(|d| d.pdf.as_ref()).map(|pdf| pdf.two) {
                let fit = Rect::from_min_max(pos2(right_edge - h, plus.top()), pos2(right_edge, plus.bottom()));
                let pair = fit.translate(vec2(-(h + 3.0), 0.0));
                let rf = icon_button(ui, fit, Id::unique("status-pdf-fit"), Icon::FitPage, lk, false, true);
                let rt = icon_button(ui, pair, Id::unique("status-pdf-two"), Icon::TwoPages, lk, two, true);
                if rf.clicked() {
                    self.actions.push(Action::PdfFitPage);
                }
                if rt.clicked() {
                    self.actions.push(Action::PdfTwoPages);
                }
                rf.on_hover_text(tr(if two { "Ver las dos páginas enteras" } else { "Ver la página entera" }));
                rt.on_hover_text(tr(if two { "Una página cada vez" } else { "Dos páginas, una al lado de la otra" }));
                // Girar lo que se ve (el PDF no cambia) y leer sin nada más.
                let turned = self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.view_rot != 0);
                let turn = pair.translate(vec2(-(h + 3.0), 0.0));
                let read = turn.translate(vec2(-(h + 3.0), 0.0));
                let ro = icon_button(ui, turn, Id::unique("status-pdf-turn"), Icon::Redo, lk, turned, true);
                let rr = icon_button(ui, read, Id::unique("status-pdf-read"), Icon::Fullscreen, lk, false, true);
                if ro.clicked() {
                    self.actions.push(Action::Pdf(crate::pdftools::PdfCmd::TurnView(1)));
                }
                if ro.secondary_clicked() {
                    self.actions.push(Action::Pdf(crate::pdftools::PdfCmd::TurnView(-1)));
                }
                if rr.clicked() {
                    self.actions.push(Action::PdfReadMode);
                }
                ro.on_hover_text(tr("Girar la vista (clic derecho: al otro lado); el PDF no cambia"));
                rr.on_hover_text(tr("Modo lectura: a pantalla completa, sin nada más (Esc para salir)"));
                right_edge = read.left() - 8.0;
            }
            right_edge -= 4.0;
        }
        // Luego el lenguaje: se pulsa para cambiarlo.
        if let Some(name) = lang {
            let name = elide(&p, &name, ui_bold(s), 200.0);
            let w = text_w(&p, &name, ui_bold(s)) + 34.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-lang"), Sense::click());
            p.rect_filled(r, lk.radius.min(r.height() * 0.5), if resp.hovered() { mix(t.raised, t.border, 0.6) } else { t.raised });
            p.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, name, ui_bold(s), t.fg);
            draw_icon(&p, Rect::from_center_size(pos2(r.right() - 12.0, r.center().y + 1.0), vec2(8.0, 8.0)), Icon::ChevronDown, t.muted, t.muted);
            if resp.clicked() {
                self.actions.push(Action::PickLanguage);
            }
            right_edge = r.left() - 12.0;
        }
        // Modo restringido: sin las herramientas de la carpeta. Se pulsa para confiar.
        if self.settings.ask_trust && self.trust == Some(false) {
            let label = tr("Restringido").into_owned();
            let w = text_w(&p, &label, ui_bold(s)) + 30.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-trust"), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            draw_icon(&p, Rect::from_center_size(pos2(r.left() + 11.0, r.center().y), vec2(s * 0.8, s * 0.8)), Icon::Lock, t.warn, t.warn);
            p.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s), t.warn);
            if resp.clicked() {
                self.trust = None;
                self.trusted();
            }
            resp.on_hover_text(tr("Sin servidores de lenguaje ni formato al guardar: pulsa para confiar en la carpeta"));
            right_edge = r.left() - 12.0;
        }
        // Un documento grande va sin algunas cosas: cuáles, al pasar por encima.
        if self.doc().is_some_and(|d| d.big() && !d.is_media() && !d.office) {
            let label = tr("Archivo grande");
            let w = text_w(&p, &label, ui_bold(s)) + 16.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-big"), Sense::hover());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s), t.warn);
            resp.on_hover_text(tr(BIG_NOTE));
            right_edge = r.left() - 12.0;
        }
        // Los errores y avisos del fichero: se pulsan para verlos en lista.
        if problems != (0, 0) {
            let label = match problems {
                (e, 0) => format!("{e} err."),
                (0, w) => format!("{w} av."),
                (e, w) => format!("{e} err. · {w} av."),
            };
            let label = tr(&label).into_owned();
            let w = text_w(&p, &label, ui_bold(s)) + 30.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-problems"), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            let color = if problems.0 > 0 { t.red } else { t.warn };
            p.circle_filled(pos2(r.left() + 10.0, r.center().y), 4.0, color);
            p.text(pos2(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER, label, ui_bold(s), color);
            if resp.clicked() {
                self.actions.push(Action::ShowProblems);
            }
            right_edge = r.left() - 12.0;
        }
        // La rama de git: se pulsa para abrir su panel.
        if self.git.repo.is_some() && !self.git.branch.is_empty() {
            let name = elide(&p, &self.git.branch, ui_font(s), 160.0);
            let w = text_w(&p, &name, ui_font(s)) + 32.0;
            let r = Rect::from_min_max(pos2(right_edge - w, bar.top() + 3.0), pos2(right_edge, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-git"), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            draw_icon(&p, Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), vec2(s * 0.95, s * 0.95)), Icon::Git, t.muted, t.muted);
            p.text(pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, name, ui_font(s), t.fg);
            if resp.clicked() {
                self.actions.push(Action::ShowSide(SideTab::Git));
            }
            right_edge = r.left() - 12.0;
        }
        // En una ventana estrecha no cabe todo: se acorta en vez de pisar lo de la izquierda.
        let room = (right_edge - x - 8.0).max(0.0);
        if text_w(&p, &right, ui_font(s)) > room {
            right = if room < 40.0 { String::new() } else { elide(&p, &right, ui_font(s), room) };
        }
        let rw = text_w(&p, &right, ui_font(s));
        // Pulsarlo: la codificación y el fin de línea.
        if self.doc().is_some_and(|d| !d.is_media() && !d.temp) && !right.is_empty() {
            let r = Rect::from_min_max(pos2(right_edge - rw - 6.0, bar.top() + 3.0), pos2(right_edge + 6.0, bar.bottom() - 2.0));
            let resp = ui.interact(r, Id::unique("status-enc"), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, lk.radius.min(r.height() * 0.5), t.raised);
            }
            if resp.clicked() {
                self.actions.push(Action::EncodingMenu(pos2(r.left(), bar.top())));
            }
            resp.on_hover_text(tr("Codificación y fin de línea"));
        }
        p.text(pos2(right_edge, y), Align2::RIGHT_CENTER, &right, ui_font(s), t.muted);
        let avail = (right_edge - rw - 20.0 - x).max(0.0);
        // Un aviso se queda unos segundos y deja su sitio a la ruta.
        // Un trabajo largo (exportar, imprimir): qué es y su barra de progreso.
        if let Some((label, frac, more)) = self.print.working() {
            let label = if more > 0 { format!("{label}  (+{more})") } else { label.to_string() };
            let bar_w = 130.0f32.min(avail * 0.4);
            let pct = frac.map(|f| format!("{} %", (f * 100.0).round() as u32)).unwrap_or_default();
            let pw = if pct.is_empty() { 0.0 } else { text_w(&p, "100 %", ui_font(s)) + 8.0 };
            let label = elide(&p, &label, ui_font(s), (avail - bar_w - pw - 14.0).max(0.0));
            let lw = text_w(&p, &label, ui_font(s));
            p.text(pos2(x, y), Align2::LEFT_CENTER, &label, ui_font(s), t.fg);
            let track = Rect::from_min_size(pos2(x + lw + 10.0, y - 3.0), vec2(bar_w, 6.0));
            p.rect_filled(track, 3.0, t.raised);
            let fill = match frac {
                Some(f) => Rect::from_min_size(track.min, vec2(bar_w * f.clamp(0.0, 1.0), 6.0)),
                // Sin saber por dónde va: un trozo que va y viene.
                None => {
                    let k = (ui.input(|i| i.time) * 0.8).rem_euclid(2.0) as f32;
                    let k = if k > 1.0 { 2.0 - k } else { k };
                    Rect::from_min_size(pos2(track.left() + (bar_w * 0.7) * k, track.top()), vec2(bar_w * 0.3, 6.0))
                }
            };
            p.rect_filled(fill, 3.0, t.accent);
            if !pct.is_empty() {
                p.text(pos2(track.right() + 8.0, y), Align2::LEFT_CENTER, pct, ui_font(s), t.muted);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(if frac.is_some() { 200 } else { 33 }));
            return;
        }
        if let Some(at) = self.note_at {
            // El de un trabajo acabado se queda más rato.
            if at.elapsed().as_secs_f32() > if self.note_done { 15.0 } else { 6.0 } {
                self.note.clear();
                self.note_at = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        let (text, color) = if !self.note.is_empty() {
            (self.note.clone(), if self.note_bad { t.red } else if self.note_done { t.green } else { t.muted })
        } else {
            let path = self.doc().and_then(|d| d.path.as_ref()).map(|p| short_path(&p.to_string_lossy())).unwrap_or_else(|| short_path(&self.root.to_string_lossy()));
            (path, t.muted)
        };
        let text = elide(&p, &text, ui_font(s), avail);
        p.text(pos2(x, y), Align2::LEFT_CENTER, text, ui_font(s), color);
    }
}

/// Una orden en una línea, con ~ en lugar de la carpeta personal.
fn short_cmd(cmd: &str) -> String {
    home_short(&cmd.replace('\n', " "))
}

/// La orden con ~ en lugar de la carpeta personal.
pub fn home_short(cmd: &str) -> String {
    match crate::fsutil::home_var() {
        Ok(home) if home.len() > 1 => cmd.replace(&format!("'{home}/"), "'~/").replace(&format!("'{home}'"), "'~'").replace(&format!(" {home}/"), " ~/"),
        _ => cmd.to_string(),
    }
}

/// La ruta con ~ en lugar de la carpeta personal.
pub fn short_path(path: &str) -> String {
    match crate::fsutil::home_var() {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

/// Los botones de la barra de arriba que se pueden ordenar: (clave, nombre, icono).
pub const TOP_BUTTONS: &[(&str, &str, Icon)] = &[
    ("edit", "Edición", Icon::Edit),
    ("save", "Guardar", Icon::Save),
    ("print", "Imprimir", Icon::Print),
    ("undo", "Deshacer", Icon::Undo),
    ("redo", "Rehacer", Icon::Redo),
    ("preview", "Vista previa", Icon::Eye),
    ("run", "Ejecutar o compilar", Icon::Play),
    ("annotate", "Anotar (en un PDF)", Icon::Note),
    ("pdftools", "Herramientas (de un PDF)", Icon::Gear),
    ("sign", "Firmar (en un PDF)", Icon::Edit),
    ("pdfexport", "Exportar (un PDF)", Icon::Export),
    ("new", "Nuevo", Icon::Plus),
];

/// Los de la izquierda de la barra de abajo.
pub const BOTTOM_BUTTONS: &[(&str, &str, Icon)] = &[
    ("sidebar", "Barra lateral", Icon::Sidebar),
    ("terminal", "Terminal", Icon::Terminal),
    ("fullscreen", "Pantalla completa", Icon::Fullscreen),
    ("split", "Vista partida", Icon::Split),
    ("wrap", "Ajustar las líneas", Icon::Wrap),
    ("show", "Mostrar", Icon::Eye),
];

/// El orden guardado (sin las claves que ya no existen), y detrás los
/// botones que falten (los nuevos de otra versión).
pub fn bar_order(saved: &[String], all: &[(&'static str, &'static str, Icon)]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = saved.iter().filter_map(|k| all.iter().find(|(a, _, _)| a == k).map(|(a, _, _)| *a)).collect();
    out.dedup();
    for (k, _, _) in all {
        if !out.contains(k) {
            out.push(k);
        }
    }
    out
}
