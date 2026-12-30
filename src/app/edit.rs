//! Escribir: deshacer, copiar, buscar, ir a un sitio, comparar textos.

use super::*;

impl App {
    pub(super) fn run_edit(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::SearchTab => self.search_to_tab(),
            // En un PDF, su propia barra de buscar.
            Action::Find if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.open_find();
                }
            }
            Action::FindNext | Action::FindPrev if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.find_step(matches!(action, Action::FindNext));
                }
            }
            Action::GotoLine if self.doc().and_then(|d| d.pdf.as_ref()).is_some_and(|p| p.chrome) => {
                if let Some(pdf) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    pdf.ask_page();
                }
            }
            // Ya buscando en el proyecto: reemplazar en él.
            Action::Replace if self.settings.sidebar && self.side == SideTab::Search && self.psearch.on => {
                self.psearch.replacing = true;
                self.psearch.focus_replace = true;
            }
            Action::Find | Action::Replace => {
                self.settings.sidebar = true;
                if self.zen {
                    self.zen_side = true;
                }
                self.side = SideTab::Search;
                self.psearch.on = false;
                self.search.focus = if matches!(action, Action::Replace) { 2 } else { 1 };
                let picked = self.doc().and_then(|d| match d.note.as_ref() {
                    Some(nv) => Some(nv.selected_plain()),
                    None => d.selected_text(),
                });
                if let Some(sel) = picked {
                    if !sel.contains('\n') && !sel.is_empty() {
                        self.search.query = sel;
                    }
                }
            }
            Action::FindNext => self.find_step(true),
            Action::FindPrev => self.find_step(false),
            Action::GotoLine => {
                if self.doc().is_some() {
                    self.dialog = Some(Dialog::prompt("Ir a la línea", String::new(), PromptKind::GotoLine));
                }
            }
            Action::Complete => self.update_completion(ctx, true),
            // En un PDF: los cambios hechos al PDF (anotar, páginas…).
            Action::Undo if self.doc().is_some_and(|d| d.pdf.as_ref().is_some_and(|p| p.can_undo())) => {
                if let Some(p) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    p.undo_op();
                }
            }
            Action::Redo if self.doc().is_some_and(|d| d.pdf.as_ref().is_some_and(|p| p.can_redo())) => {
                if let Some(p) = self.doc_mut().and_then(|d| d.pdf.as_mut()) {
                    p.redo_op();
                }
            }
            Action::Undo => self.edit(|d| d.undo()),
            Action::Redo => self.edit(|d| d.redo()),
            Action::Cut => {
                if let Some(s) = self.doc_mut().and_then(|d| d.cut()) {
                    ctx.copy_text(s);
                }
            }
            Action::Copy => {
                if let Some(s) = self.doc().and_then(Doc::selected_all) {
                    ctx.copy_text(s);
                }
            }
            Action::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Action::Delete => self.edit(Doc::delete_selected),
            Action::SelectAll => self.edit(|d| d.select_all()),
            Action::PickLanguage => {
                if self.doc().is_some() {
                    let mut items = vec![("Texto plano".to_string(), Action::SetLanguage(self.syn.plain))];
                    items.extend(self.syn.names.iter().filter(|(_, i)| *i != self.syn.plain).map(|(n, i)| (n.clone(), Action::SetLanguage(*i))));
                    self.dialog = Some(Dialog::picker("Lenguaje", items));
                }
            }
            Action::SetLanguage(i) => {
                if let Some(d) = self.doc_mut() {
                    d.syn.set_syntax(i);
                }
            }
            Action::CopyText(s) => ctx.copy_text(s),
            Action::ViewSelectAll(target) => self.view_select_all(target),
            Action::CopyImage(p) => self.copy_image(&p, ctx),
            Action::InsertSnippet(body) => {
                self.edit(|d| d.insert_snippet(&body));
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::GotoLineN(line) => {
                self.edit(|d| {
                    d.goto_line(line);
                    d.center = true;
                });
                // Con la vista previa (en lugar del código o al lado), que vaya ahí también.
                let id = self.doc().map(|d| d.id);
                if let Some(pv) = self.doc_mut().and_then(|d| d.preview.as_mut()) {
                    pv.goto_line(line);
                }
                if let Some((pid, pv)) = self.split.preview.as_mut() {
                    if Some(*pid) == id {
                        pv.goto_line(line);
                    }
                }
                self.focus = Focus::Editor;
                release_focus(ctx);
            }
            Action::ExpandSel(grow) => self.edit(|d| if grow { d.expand_selection() } else { d.shrink_selection() }),
            Action::Tool(tool) => {
                let syntax = self.doc().map(|d| self.syntax_name(d)).unwrap_or_default();
                self.edit(|d| d.apply_tool(tool, &syntax));
            }
            Action::FindInProject => self.find_in_project(),
            Action::Fold(fold) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.fold_here(fold);
                }
            }
            Action::FoldAll(fold) => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.fold_all(fold);
                }
            }
            Action::ToggleBookmark => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.toggle_mark();
                }
            }
            Action::NextBookmark(down) => {
                if !self.docs.get_mut(self.active).is_some_and(|d| d.next_mark(down)) {
                    self.say("No hay marcadores (Ctrl+F2 pone uno)", false);
                }
            }
            Action::ClearBookmarks => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.folds.marks.clear();
                }
            }
            Action::MacroRecord => match self.macro_rec.take() {
                Some(evs) => {
                    let n = evs.len();
                    self.macro_last = evs;
                    self.say(format!("{} {n}", tr("Macro grabada; pasos:")), false);
                }
                None => {
                    self.macro_rec = Some(Vec::new());
                    self.say("Grabando la macro… (Ctrl+Shift+R para parar)", false);
                }
            },
            Action::MacroPlay => self.play_macro(ctx),
            Action::SpellReplace(a, b, w) => {
                if let Some(d) = self.doc_mut() {
                    if b <= d.buf.len_chars() && a < b {
                        d.replace_range(a, b, &w);
                    }
                }
            }
            Action::SpellAdd(w) => self.spell_add(w),
            Action::PasteHistory => self.paste_history(),
            Action::PasteClip(s) => self.paste_clip(s, ctx),
            Action::PickCompare(s) => {
                let name = self.side_name(&s);
                self.compare_pick = Some(s);
                self.say(format!("{} «{name}»", tr("Elegido para comparar:")), false);
            }
            Action::CompareSides(a, b) => self.compare_sides(a, b),
            Action::EditSnippets => {
                if let Some(path) = crate::snippets::user_path() {
                    if !path.exists() {
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = std::fs::write(&path, crate::snippets::TEMPLATE);
                    }
                    self.open_path(&path);
                }
            }
            Action::Compare => self.compare_menu(),
            Action::CompareWith(with) => self.compare_with(with),
            other => missing(&other),
        }
    }
}
