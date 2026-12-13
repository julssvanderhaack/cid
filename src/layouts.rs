//! Las disposiciones con nombre: qué paneles se ven y de qué tamaño (la barra
//! lateral y su apartado, la terminal, el panel de Claude, la vista partida).
//! Se guardan en los ajustes y se recuperan desde el menú de Cid.

use crate::app::{Action, App, SideTab};
use crate::dialogs::MenuItem;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Layout {
    pub name: String,
    pub sidebar: bool,
    pub side: String,
    pub sidebar_width: f32,
    pub terminal: bool,
    pub terminal_height: f32,
    pub agent: bool,
    pub agent_width: f32,
    pub split: bool,
}

const SIDES: &[(SideTab, &str)] = &[
    (SideTab::Explorer, "explorador"),
    (SideTab::Tabs, "pestañas"),
    (SideTab::Outline, "navegar"),
    (SideTab::Snippets, "fragmentos"),
    (SideTab::Search, "buscar"),
    (SideTab::Git, "git"),
    (SideTab::Notes, "notas"),
    (SideTab::Tests, "pruebas"),
    (SideTab::Pdf, "pdf"),
];

impl App {
    /// Cómo están ahora los paneles.
    pub fn current_layout(&self, name: &str) -> Layout {
        Layout {
            name: name.to_string(),
            sidebar: self.settings.sidebar,
            side: SIDES.iter().find(|s| s.0 == self.side).map(|s| s.1).unwrap_or("explorador").to_string(),
            sidebar_width: self.settings.sidebar_width,
            terminal: self.term_open,
            terminal_height: self.settings.terminal_height,
            agent: self.agent.open,
            agent_width: self.settings.agent_width,
            split: self.split.view.is_some(),
        }
    }

    pub fn save_layout(&mut self, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let l = self.current_layout(&name);
        match self.settings.layouts.iter_mut().find(|x| x.name == name) {
            Some(old) => *old = l,
            None => self.settings.layouts.push(l),
        }
        self.settings_dirty = true;
        self.say(format!("{} «{name}»", tr("Disposición guardada:")), false);
    }

    pub fn apply_layout(&mut self, i: usize) {
        let Some(l) = self.settings.layouts.get(i).cloned() else { return };
        self.settings.sidebar = l.sidebar;
        if let Some(s) = SIDES.iter().find(|s| s.1 == l.side) {
            self.side = s.0;
        }
        if l.sidebar_width > 0.0 {
            self.settings.sidebar_width = l.sidebar_width;
        }
        if l.terminal_height > 0.0 {
            self.settings.terminal_height = l.terminal_height;
        }
        if l.agent_width > 0.0 {
            self.settings.agent_width = l.agent_width;
        }
        if l.terminal != self.term_open {
            if l.terminal {
                self.actions.push(Action::ToggleTerminal);
            } else {
                self.term_open = false;
            }
        }
        if l.agent != self.agent.open && self.settings.agent_panel {
            self.toggle_agent();
        }
        if l.split != self.split.view.is_some() {
            self.toggle_split();
        }
        self.settings_dirty = true;
        self.say(format!("{} «{}»", tr("Disposición:"), l.name), false);
    }

    pub fn delete_layout(&mut self, i: usize) {
        if i < self.settings.layouts.len() {
            self.settings.layouts.remove(i);
            self.settings_dirty = true;
        }
    }

    /// El submenú «Disposiciones» del menú de Cid.
    pub fn layouts_menu(&self) -> Vec<MenuItem> {
        let mut v: Vec<MenuItem> = self.settings.layouts.iter().enumerate().map(|(i, l)| MenuItem::new(&l.name, "", Action::LayoutApply(i))).collect();
        let mut save = MenuItem::new("Guardar la disposición actual…", "", Action::LayoutSave);
        if !v.is_empty() {
            save = save.sep();
        }
        v.push(save);
        if !self.settings.layouts.is_empty() {
            let del = self.settings.layouts.iter().enumerate().map(|(i, l)| MenuItem::new(&l.name, "", Action::LayoutDelete(i))).collect();
            v.push(MenuItem::sub("Borrar", del));
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_guardan_en_los_ajustes() {
        let mut s = crate::settings::Settings::default();
        s.layouts.push(Layout { name: "Escribir".into(), sidebar: false, side: "git".into(), terminal: true, terminal_height: 300.0, ..Default::default() });
        let text = toml::to_string(&s).unwrap();
        let back: crate::settings::Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.layouts, s.layouts);
    }
}
