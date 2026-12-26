//! Las sesiones remotas.

use super::*;

impl App {
    pub(super) fn run_remote(&mut self, action: Action, ctx: &egui::Context) {
        match action {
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
            other => missing(&other),
        }
    }
}
