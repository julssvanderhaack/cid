//! Cid Text Editor: un editor de código ligero en Rust, con el aspecto de
//! SkyTermX. `cid [carpeta o fichero]` abre esa carpeta como proyecto (o la
//! actual) y, si es un fichero, lo abre.

mod agenda;
mod agent;
mod app;
mod run;
mod buffer;
mod chrome;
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
mod files;
mod fold;
mod fonts;
mod fsutil;
mod gestures;
mod git;
mod gitline;
mod i18n;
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
mod tasks;
mod terminal;
mod theme;
mod tools;
mod widgets;


/// Las letras: Ubuntu en la interfaz y JetBrains Mono en el texto, como
/// SkyTermX; detrás, las de egui (símbolos y emojis) y, si está instalada,
/// la JetBrains Mono Nerd Font para los iconos del prompt de la terminal.
impl eframe::App for app::App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
        let ctx = ui.ctx().clone();
        self.color_picker_ui(&ctx);
        self.hunk_view_ui(&ctx);
        self.gitline_tick(&ctx);
        self.output_tick();
        self.files_tick(&ctx);
        self.agent_tick();
        self.remote_tick();
        self.spell_tick(&ctx);
        self.print_tick();
        self.debug_tick();
        self.notes_tick();
        self.agenda_tick();
        self.agent_usage_ui(&ctx);
    }

    /// Con el teclado en el editor o en la terminal, Tab es suyo: egui no
    /// debe usarlo para pasar el foco a otro control.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !self.own_keys {
            return;
        }
        let tabs = &mut self.tabs;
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
        self.theme.bg.to_normalized_gamma_f32()
    }
}

fn main() -> eframe::Result {
    // El primer argumento que no sea «--» (omarchy-launch-editor lanza «cid -- fichero»).
    let arg = std::env::args_os().skip(1).find(|a| a != "--").map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::APP_NAME)
            .with_app_id("cid")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([520.0, 320.0])
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(app::APP_NAME, options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, arg)))))
}
