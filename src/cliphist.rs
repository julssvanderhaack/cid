//! El historial de lo copiado: lo último que se ha copiado o cortado en Cid
//! (y lo que se ha pegado de fuera), para volver a pegarlo (Ctrl+Alt+V). Solo
//! en memoria: no se guarda en el disco.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::collections::VecDeque;

const MAX: usize = 20;

/// Normalizar antes de contar las filas. Conservar también las vacías.
pub fn line_endings(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        s.into()
    }
}

/// Algunas aplicaciones ofrecen a la vez texto y un HTML parcial. Usar
/// la versión enriquecida solo si mantiene las filas en el mismo orden.
pub fn covers_lines(plain: &str, rich: &str) -> bool {
    if !plain.contains('\n') {
        return true;
    }
    let mut rows = rich.split('\n');
    plain.split('\n').all(|line| {
        let Some(row) = rows.next() else { return false };
        line.split_whitespace().eq(row.split_whitespace())
    }) && rows.next().is_none()
}

#[derive(Default)]
pub struct Clips {
    pub list: VecDeque<String>,
    /// Lo que se pega en el fotograma siguiente (cuando ya se ha cerrado la lista).
    paste_next: Option<String>,
    /// El texto del historial no debe mezclarse con el HTML o la imagen
    /// de la aplicación que aún sea dueña del portapapeles.
    pub replaying: bool,
}

impl Clips {
    pub fn add(&mut self, s: &str) {
        if s.trim().is_empty() || s.len() > 1 << 20 {
            return;
        }
        self.list.retain(|x| x != s);
        self.list.push_front(s.to_string());
        self.list.truncate(MAX);
    }
}

/// Cómo se ve en la lista: la primera línea con texto, corta, y cuántas líneas tiene.
fn label(s: &str) -> String {
    let first = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut l: String = first.chars().take(70).collect();
    if first.chars().count() > 70 {
        l.push('…');
    }
    let n = s.lines().count();
    if n > 1 {
        format!("{l}\t{n} {}", tr("líneas"))
    } else {
        l
    }
}

impl App {
    /// Al principio del fotograma: pegar lo elegido.
    pub fn clips_begin(&mut self, ctx: &egui::Context) {
        // Como si se hubiera pegado: vale igual en el editor, las notas, la terminal o un campo.
        // El historial y «Pegar» desde el menú también llegan por esta vía.
        ctx.input_mut(|input| {
            for event in &mut input.events {
                if let egui::Event::Paste(text) = event {
                    if text.contains('\r') {
                        *text = line_endings(text).into_owned();
                    }
                }
            }
        });
        self.clips.replaying = self.clips.paste_next.is_some();
        if let Some(s) = self.clips.paste_next.take() {
            ctx.input_mut(|i| i.events.push(egui::Event::Paste(s)));
        }
    }

    /// Al final del fotograma: lo que se ha copiado o pegado.
    pub fn clips_end(&mut self, ctx: &egui::Context) {
        let mut got: Vec<String> =
            ctx.output(|o| o.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect());
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Paste(s) = e {
                    got.push(s.clone());
                }
            }
        });
        for s in got {
            self.clips.add(&s);
        }
    }

    pub fn paste_history(&mut self) {
        if self.clips.list.is_empty() {
            self.say(tr("Aún no se ha copiado nada").into_owned(), false);
            return;
        }
        let items = self.clips.list.iter().map(|s| (label(s), Action::PasteClip(s.clone()))).collect();
        self.dialog = Some(crate::dialogs::Dialog::picker_raw(&tr("Pegar del historial"), items));
    }

    pub fn paste_clip(&mut self, s: String, ctx: &egui::Context) {
        // También al portapapeles, para que Ctrl+V lo vuelva a pegar.
        ctx.copy_text(s.clone());
        self.clips.paste_next = Some(if s.contains('\r') { line_endings(&s).into_owned() } else { s });
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_last_twenty_without_repeats() {
        let mut c = Clips::default();
        for i in 0..25 {
            c.add(&format!("t{i}"));
        }
        c.add("t10");
        c.add("   ");
        assert_eq!(c.list.len(), MAX);
        assert_eq!(c.list[0], "t10");
        assert_eq!(c.list.iter().filter(|x| *x == "t10").count(), 1);
        assert_eq!(label("\n  hola  \nadiós\n"), format!("hola\t3 {}", tr("líneas")));
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;
    use crate::doc::Doc;
    use egui::{Context, Event, OutputCommand};

    fn copied(ctx: &Context) -> Vec<String> {
        ctx.output_mut(|o| std::mem::take(&mut o.commands))
            .into_iter()
            .filter_map(|c| match c {
                OutputCommand::CopyText(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn columna_menu_teclado_y_vim_copian_todas_las_filas() {
        let root = std::env::temp_dir().join(format!("cid-clip-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ctx = Context::default();
        let mut app = App::new_window(&ctx, root.clone(), 1);
        let mut d = Doc::from_text(1, "a12\nb34\nc56", None, "t.txt".into(), &app.syn);
        d.add_cursor_at(1);
        d.column_select(2, 3);
        app.docs = vec![d];
        app.active = 0;
        let expected = ["12\n34\n56"];
        crate::editor::handle_event(&mut app.docs[0], &Event::Copy, &ctx, 10);
        assert_eq!(copied(&ctx), expected);
        app.run(Action::Copy, &ctx);
        assert_eq!(copied(&ctx), expected);
        app.docs[0].context_caret(2);
        app.run(Action::Copy, &ctx);
        assert_eq!(copied(&ctx), expected);
        let result = app.vim.handle(&mut app.docs[0], &Event::Copy, &ctx, 10, 0);
        if result.pass {
            crate::editor::handle_event(&mut app.docs[0], &Event::Copy, &ctx, 10);
        }
        assert_eq!(copied(&ctx), expected);
        app.run(Action::Cut, &ctx);
        assert_eq!(copied(&ctx), expected);
        assert_eq!(app.docs[0].buf.text(), "a\nb\nc");
        app.paste_clip("12\r\n34\r56\r\n".into(), &ctx);
        app.clips_begin(&ctx);
        let paste = ctx.input(|i| i.events.last().unwrap().clone());
        assert!(matches!(&paste, Event::Paste(s) if s == "12\n34\n56\n"));
        crate::editor::handle_event(&mut app.docs[0], &paste, &ctx, 10);
        assert_eq!(app.docs[0].buf.text(), "a12\nb34\nc56");
        app.docs[0].undo();
        assert_eq!(app.docs[0].buf.text(), "a\nb\nc");
        app.docs[0].undo();
        assert_eq!(app.docs[0].buf.text(), "a12\nb34\nc56");
        std::fs::remove_dir_all(root).unwrap();
    }
}
