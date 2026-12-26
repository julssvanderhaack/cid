//! Lo que se lanza: tareas, el programa, las pruebas, el depurador y las terminales.

use super::*;

impl App {
    pub(super) fn run_launch(&mut self, action: Action, ctx: &egui::Context) {
        match action {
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
            Action::AskDebug => self.ask_debug(),
            Action::RunFile(k) => self.run_file(k, ctx),
            Action::RunInTerminal(cmd, dir) => self.run_in_terminal(&cmd, &dir, ctx),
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
            Action::RunProject => {
                if self.trusted() {
                    self.turn_act(crate::turn::TurnAct::Run, ctx);
                }
            }
            Action::TermCopy => {
                if let Some(t) = self.terms.get(self.term_cur).and_then(|tp| tp.selected()) {
                    ctx.copy_text(t);
                }
            }
            Action::TermPaste => {
                self.focus = Focus::Terminal;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            other => missing(&other),
        }
    }
}
