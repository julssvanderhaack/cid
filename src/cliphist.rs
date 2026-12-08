//! El historial de lo copiado: lo último que se ha copiado o cortado en Cid
//! (y lo que se ha pegado de fuera), para volver a pegarlo (Ctrl+Alt+V). Solo
//! en memoria: no se guarda en el disco.

use crate::app::{Action, App};
use crate::i18n::tr;
use std::collections::VecDeque;

const MAX: usize = 20;

#[derive(Default)]
pub struct Clips {
    pub list: VecDeque<String>,
    /// Lo que se pega en el fotograma siguiente (cuando ya se ha cerrado la lista).
    paste_next: Option<String>,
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
        if let Some(s) = self.clips.paste_next.take() {
            ctx.input_mut(|i| i.events.push(egui::Event::Paste(s)));
        }
    }

    /// Al final del fotograma: lo que se ha copiado o pegado.
    pub fn clips_end(&mut self, ctx: &egui::Context) {
        let mut got: Vec<String> = ctx.output(|o| {
            o.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect()
        });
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
        self.clips.paste_next = Some(s);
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
