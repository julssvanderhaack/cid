//! Las notas y la agenda.

use super::*;

impl App {
    pub(super) fn run_notes(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NoteGoto(b) => {
                if let Some(nv) = self.doc_mut().and_then(|d| d.note.as_mut()) {
                    let at = crate::rich::model::Pos::new(b, 0);
                    nv.show(at, at, true);
                }
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::NewNote => self.new_note(),
            Action::AskEvent(d) => self.ask_event(d),
            Action::EventNote(id) => self.event_note(id),
            Action::DeleteEvent(id) => self.delete_event(id),
            Action::ToggleEvent(id) => self.toggle_event(id),
            Action::EditEvent(id) => self.edit_event(id),
            Action::DayNote(d) => self.day_note(d),
            Action::OpenNote(p) => self.open_note(p),
            Action::DeleteNote(p) => self.delete_note(p),
            Action::ToggleNoteTask(p, b) => self.toggle_note_task(p, b),
            Action::AgendaDay(d) => self.agenda_day(d),
            Action::NoteCmd(c) => self.note_cmd(c),
            Action::NewNoteFolder(p) => self.ask_note_folder(p),
            Action::AskImportNotes(d) => self.ask_import_notes(d),
            Action::ImportNotes(files) => self.import_notes(files),
            Action::RenameNoteFolder(p) => self.ask_rename_note_folder(p),
            Action::DeleteNoteFolder(p) => self.delete_note_folder(p),
            Action::MoveNote(p, to) => self.move_note(p, to),
            Action::NewNoteIn(dir) => self.new_note_in(dir),
            other => missing(&other),
        }
    }
}
