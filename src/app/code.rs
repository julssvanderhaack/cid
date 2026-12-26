//! El código: lo que sabe el servidor de lenguaje, el formato y git.

use super::*;

impl App {
    pub(super) fn run_code(&mut self, action: Action, _ctx: &egui::Context) {
        match action {
            Action::Merge => self.open_merge(),
            Action::CallHierarchy(incoming) => self.call_hierarchy(incoming),
            Action::Goto(what) => self.goto(what),
            Action::RenameSymbol => self.rename_prompt(),
            Action::CodeActions => self.code_actions(),
            Action::RunCodeAction(i) => self.run_code_action(i),
            Action::ShowProblems => self.show_problems(),
            Action::Git(op) => self.git_op(op),
            Action::FormatDoc => {
                if let Some(d) = self.doc() {
                    if d.format.as_ref().is_some_and(|j| j.save) {
                        self.say("Hay un guardado en curso", true);
                    } else if let Some(path) = d.path.clone() {
                        self.begin_format(self.active, &path, false, false, false);
                    }
                }
            }
            other => missing(&other),
        }
    }
}
