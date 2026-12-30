//! El agente y las preguntas sueltas a la IA.

use super::*;

impl App {
    pub(super) fn run_agent(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::ToggleAiSuggest => {
                self.settings.ai_suggest = !self.settings.ai_suggest;
                self.ai.clear();
                self.ai.error = None;
                self.settings.save();
            }
            Action::OpenAgentLink(url) => self.open_agent_link(&url),
            Action::ToggleAgent => {
                if self.settings.agent_panel {
                    self.toggle_agent();
                }
            }
            Action::AgentUsage(at) => self.open_usage(at, ctx),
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
            Action::ReviewDecided => self.review_decided(),
            Action::AgentAsk(k) => self.agent_ask(k, ctx),
            Action::AiCommitMessage(amend) => self.ai_commit_message(amend, ctx),
            Action::AiFixOutput => self.ai_fix_output(ctx),
            Action::AiFixTest(p, n) => self.ai_fix_test(&p, &n, ctx),
            Action::AiFixOrder(n) => self.ai_fix_order(n, ctx),
            Action::AiTerminal(explain) => self.ai_terminal(explain, ctx),
            Action::AiInline => self.inline_open(),
            Action::AiReview => self.ai_review(ctx),
            Action::NewProject => self.new_project(),
            Action::PrepareProject => self.guide_prepare(),
            Action::ProjectReady => self.ready_start(true, ctx),
            Action::ShotProgram => self.shot_take(ctx),
            Action::AiNote(a) => self.note_act(a, ctx),
            Action::AiMark(a) => self.mark_act(a),
            Action::AgentRewind(turn) => self.agent_rewind(turn),
            Action::AgentShowChange(p) => self.agent_diff_open(Some(p)),
            Action::AgentAttach(p) => {
                if !self.agent.open {
                    self.toggle_agent();
                }
                self.agent_attach(vec![p]);
            }
            other => missing(&other),
        }
    }
}
