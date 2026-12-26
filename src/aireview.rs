//! Revisar con la IA lo que va a ir en el commit: mira los cambios y deja
//! notas en sus líneas (un fallo, un descuido, algo que falta). Cada una se
//! aplica si trae arreglo, se lleva al agente o se descarta. No bloquea nada.

use crate::ai::Job;
use crate::app::{Action, App};
use crate::doc::Doc;
use crate::i18n::tr;
use egui::{FontId, RichText};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub path: PathBuf,
    /// La línea (desde 0) y lo que ponía: si el texto se mueve, se busca.
    pub line: usize,
    said: String,
    /// 1 fallo, 2 aviso, 3 idea.
    pub level: u8,
    pub text: String,
    /// Lo que hay que cambiar y por qué.
    pub fix: Option<(String, String)>,
}

#[derive(Default)]
pub struct Review {
    pub job: Option<Job>,
    pub notes: Vec<Note>,
    pub cur: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteAct {
    Next(bool),
    Apply,
    Agent,
    Drop,
    Close,
}

/// El diff con el número que tiene ahora cada línea delante: así la IA dice
/// bien dónde está cada cosa.
fn numbered(diff: &str) -> String {
    let mut out = String::with_capacity(diff.len() * 5 / 4);
    let mut n = 0usize;
    for l in diff.lines() {
        if let Some(h) = l.strip_prefix("@@ ") {
            n = h.split('+').nth(1).and_then(|p| p.split([',', ' ']).next()).and_then(|p| p.parse().ok()).unwrap_or(1);
            out.push_str(l);
        } else if n == 0 || l.starts_with("diff ") {
            n = 0;
            out.push_str(l);
        } else if l.starts_with('-') || l.starts_with('\\') {
            out.push_str(&format!("     {l}"));
        } else {
            out.push_str(&format!("{n:>4} {l}"));
            n += 1;
        }
        out.push('\n');
    }
    out
}

fn prompt(repo: &Path, max: usize) -> Result<String, String> {
    use crate::git::git;
    let staged = git(repo, &["diff", "--cached", "--no-ext-diff", "--no-color", "-U12"])?;
    let mut diff = if !staged.trim().is_empty() {
        staged
    } else {
        let mut d =
            git(repo, &["diff", "--no-ext-diff", "--no-color", "-U12", "HEAD"]).or_else(|_| git(repo, &["diff", "--no-ext-diff", "--no-color", "-U12"]))?;
        // Los nuevos, que `git diff` no enseña: los de texto que no sean enormes.
        for f in git(repo, &["ls-files", "--others", "--exclude-standard"])?.lines().take(30) {
            let p = repo.join(f);
            if !std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file() && m.len() < 40_000) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(&p) else { continue };
            d.push_str(&format!("diff --git a/{f} b/{f}\nnew file\n+++ b/{f}\n@@ -0,0 +1,{} @@\n", t.lines().count()));
            t.lines().for_each(|l| d.push_str(&format!("+{l}\n")));
        }
        d
    };
    if diff.trim().is_empty() {
        return Err(tr("No hay cambios que revisar").into_owned());
    }
    diff = numbered(&diff);
    let cut = crate::ai::cut_to(&diff, max.saturating_sub(3_000));
    let more = if cut.len() < diff.len() { "\n[… el diff sigue, está cortado: revisa solo lo que se ve]" } else { "" };
    let lang = if crate::i18n::english() { "inglés" } else { "español" };
    Ok(format!(
        "Revisa estos cambios antes de que vayan en un commit. Busca solo cosas que importen: fallos de verdad, casos que se olvidan, errores que no se miran, \
         memoria o recursos que se pierden, algo que se rompe en otro sitio, restos de depuración. Nada de estilo ni de alabanzas; si dudas, no lo pongas. Como mucho 12 notas.\n\
         Delante de cada línea va el número que tiene ahora en el fichero (las quitadas, con «-», no llevan).\n\
         Contesta SOLO con una lista JSON (vacía, [], si está todo bien) de objetos así:\n\
         {{\"file\": \"ruta tal como sale en el diff, sin a/ ni b/\", \"line\": 12, \"level\": \"error\" | \"aviso\" | \"idea\", \"text\": \"qué pasa y por qué, en {lang}, en una o dos frases\", \
         \"old\": \"las líneas enteras que cambiarías, copiadas tal cual y sin su número (o nada)\", \"new\": \"cómo quedarían (o nada)\"}}\n\
         «old» y «new» solo si el arreglo es claro y cabe en unas pocas líneas seguidas.\n\n<diff>\n{cut}{more}\n</diff>\n"
    ))
}

/// Las notas de la respuesta que hablan de ficheros que existen.
fn parse(answer: &str, repo: &Path) -> Option<Vec<Note>> {
    let v = crate::ai::json_in(answer)?;
    let one = [v.clone()];
    let list = match v.as_array() {
        Some(l) => l.as_slice(),
        None => &one,
    };
    let root = std::fs::canonicalize(repo).ok()?;
    let mut out: Vec<Note> = Vec::new();
    for n in list {
        let (Some(file), Some(text)) = (n["file"].as_str(), n["text"].as_str().filter(|t| !t.trim().is_empty())) else { continue };
        let Some(path) = std::fs::canonicalize(repo.join(file)).ok().and_then(|p| p.strip_prefix(&root).ok().map(|r| repo.join(r))).filter(|p| p.is_file())
        else {
            continue;
        };
        let line = (n["line"].as_u64().unwrap_or(1) as usize).saturating_sub(1);
        let body = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        let s = |k: &str| n[k].as_str().unwrap_or("").trim_matches('\n').to_string();
        let (old, new) = (s("old"), s("new"));
        let level = match n["level"].as_str().unwrap_or("") {
            "error" => 1,
            "idea" => 3,
            _ => 2,
        };
        out.push(Note {
            line,
            said: body.lines().nth(line).unwrap_or("").to_string(),
            level,
            text: text.trim().to_string(),
            // Solo si lo que quiere cambiar está de verdad.
            fix: (!old.trim().is_empty() && old != new && body.contains(&old)).then_some((old, new)),
            path,
        });
    }
    out.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Some(out)
}

/// Dónde está ahora la línea de una nota: la que ponga lo mismo más cerca.
fn find_line(d: &Doc, n: &Note) -> usize {
    let last = d.buf.len_lines().saturating_sub(1);
    if n.said.trim().is_empty() {
        return n.line.min(last);
    }
    (0..=400usize)
        .flat_map(|k| [n.line.checked_sub(k), Some(n.line + k)])
        .flatten()
        .filter(|l| *l <= last)
        .find(|l| d.buf.line_text(*l) == n.said)
        .unwrap_or(n.line.min(last))
}

/// Cambia `old` por `new` donde esté más cerca de la línea.
fn apply_fix(d: &mut Doc, line: usize, old: &str, new: &str) -> bool {
    let text = d.buf.text();
    let here = d.buf.line_start(line.min(d.buf.len_lines().saturating_sub(1)));
    let Some(at) = text.match_indices(old).map(|(b, _)| text[..b].chars().count()).min_by_key(|c| c.abs_diff(here)) else { return false };
    d.buf.break_group();
    d.replace_range(at, at + old.chars().count(), new);
    d.buf.break_group();
    true
}

impl App {
    /// Pide la revisión (o la deja, si está en marcha).
    pub fn ai_review(&mut self, ctx: &egui::Context) {
        if self.ai_review.job.take().is_some() {
            return;
        }
        let Some(repo) = self.git.repo.clone() else {
            return self.say(tr("La carpeta no está en un repositorio de git"), true);
        };
        // Lo que se revisa es lo del disco.
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            if d.dirty() && !d.temp && d.note.is_none() && !d.is_media() && d.path.as_ref().is_some_and(|p| p.starts_with(&repo)) {
                return self.say(format!("{} {}", tr("Guarda antes de revisar:"), self.docs[i].name), true);
            }
        }
        let Some(ai) = self.quick_ai_or_say() else { return };
        let max = ai.room();
        self.ai_review.notes.clear();
        self.ai_review.job = Some(ai.ask_with(move || prompt(&repo, max), ctx));
        self.say(tr("La IA está revisando los cambios…"), false);
    }

    /// La línea que hay que marcar en este documento, si es el de la nota.
    pub fn review_note(&self, d: &Doc) -> Option<usize> {
        let n = self.ai_review.notes.get(self.ai_review.cur)?;
        (d.path.as_ref() == Some(&n.path) && !d.is_media()).then(|| find_line(d, n))
    }

    fn note_go(&mut self) {
        let Some(n) = self.ai_review.notes.get(self.ai_review.cur) else { return };
        let line = self.docs.iter().find(|d| d.path.as_ref() == Some(&n.path)).map_or(n.line, |d| find_line(d, n));
        self.actions.push(Action::OpenAt(n.path.clone(), line, 0));
    }

    pub fn note_act(&mut self, act: NoteAct, ctx: &egui::Context) {
        let k = self.ai_review.cur;
        let total = self.ai_review.notes.len();
        let Some(n) = self.ai_review.notes.get(k).cloned() else { return };
        match act {
            NoteAct::Close => return self.ai_review.notes.clear(),
            NoteAct::Next(down) => self.ai_review.cur = if down { (k + 1) % total } else { (k + total - 1) % total },
            NoteAct::Apply => {
                let Some((old, new)) = &n.fix else { return };
                let Some(d) = self.docs.iter_mut().find(|d| d.path.as_ref() == Some(&n.path)) else { return self.note_go() };
                let line = find_line(d, &n);
                if !apply_fix(d, line, old, new) {
                    return self.say(tr("El texto ha cambiado mientras tanto: no se ha tocado nada"), true);
                }
                self.ai_review.notes.remove(k);
            }
            NoteAct::Agent => {
                let rel = n.path.strip_prefix(&self.root).unwrap_or(&n.path).to_string_lossy().into_owned();
                let line = self.docs.iter().find(|d| d.path.as_ref() == Some(&n.path)).map_or(n.line, |d| find_line(d, &n));
                let text = format!("{rel}, línea {}: {}\n\n{}", line + 1, n.text, n.said);
                self.ai_review.notes.remove(k);
                self.ask_about_output(&tr("Nota de la revisión"), text, "Mira esta nota de la revisión de mis cambios y, si tiene razón, arréglalo.", ctx);
            }
            NoteAct::Drop => {
                self.ai_review.notes.remove(k);
            }
        }
        let left = self.ai_review.notes.len();
        if left == 0 {
            return self.say(tr("No quedan notas de la revisión"), false);
        }
        self.ai_review.cur = self.ai_review.cur.min(left - 1);
        // Al aplicar, que se vea lo que ha cambiado; en lo demás, a la nota.
        if act != NoteAct::Apply && act != NoteAct::Agent {
            self.note_go();
        }
    }

    pub fn ai_review_ui(&mut self, ctx: &egui::Context) {
        if let Some(r) = self.ai_review.job.as_ref().and_then(|j| j.poll()) {
            self.ai_review.job = None;
            let repo = self.git.repo.clone().unwrap_or_else(|| self.root.clone());
            match r.map(|t| parse(&t, &repo)) {
                Ok(Some(notes)) if notes.is_empty() => self.say(tr("La revisión no ha encontrado nada que decir"), false),
                Ok(Some(notes)) => {
                    self.say(format!("{}: {}", tr("Notas de la revisión"), notes.len()), false);
                    self.ai_review.notes = notes;
                    self.ai_review.cur = 0;
                    self.note_go();
                }
                Ok(None) => self.say(tr("No se ha entendido lo que ha contestado la IA"), true),
                Err(e) => self.say(e, true),
            }
        }
        let k = self.ai_review.cur;
        let Some(n) = self.ai_review.notes.get(k).cloned() else { return };
        if self.menu.is_some() || self.dialog.is_some() || self.inline.is_some() {
            return;
        }
        let total = self.ai_review.notes.len();
        let here = self.doc().is_some_and(|d| d.path.as_ref() == Some(&n.path) && d.id == self.ai_rows.doc);
        let Some(ed) = self.ai_rows.ed else { return };
        // Donde está ahora: lo escrito desde la revisión la ha podido mover.
        let line = self.docs.iter().find(|d| d.path.as_ref() == Some(&n.path)).map_or(n.line, |d| find_line(d, &n));
        let anchor = if here { self.ai_rows.at(line) } else { None };
        let t = self.theme.clone();
        let s = self.settings.ui_font_size * 0.95;
        let code = self.settings.font_size * 0.9;
        let rel = n.path.strip_prefix(&self.root).unwrap_or(&n.path).to_string_lossy().into_owned();
        let mut act = None;
        crate::aiedit::card(ctx, "review", anchor, ed, &t, 620.0, |ui| {
            use crate::{
                aiedit::{cbtn, diff_lines, ibtn},
                widgets::Icon,
            };
            let (what, col) = match n.level {
                1 => ("Fallo", t.red),
                2 => ("Aviso", t.warn),
                _ => ("Idea", t.blue),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr(what)).font(FontId::proportional(s)).strong().color(col));
                ui.label(RichText::new(format!("{} {} {total} · {rel}:{}", k + 1, tr("de"), line + 1)).font(FontId::proportional(s * 0.92)).color(t.muted));
            });
            ui.label(RichText::new(&n.text).font(FontId::proportional(s)).color(t.fg));
            if let Some((old, new)) = &n.fix {
                diff_lines(ui, old, new, &t, code, ed.height() * 0.3);
            }
            ui.horizontal_wrapped(|ui| {
                if n.fix.is_some() && here && cbtn(ui, "Aplicar", &t, s, true, true) {
                    act = Some(NoteAct::Apply);
                }
                if cbtn(ui, "Llevar al agente", &t, s, n.fix.is_none(), true) {
                    act = Some(NoteAct::Agent);
                }
                if cbtn(ui, "Descartar", &t, s, false, true) {
                    act = Some(NoteAct::Drop);
                }
                if total > 1 && ibtn(ui, Icon::Up, &t, s) {
                    act = Some(NoteAct::Next(false));
                }
                if (total > 1 || !here) && ibtn(ui, Icon::Down, &t, s) {
                    act = Some(NoteAct::Next(true));
                }
                if cbtn(ui, "Cerrar la revisión", &t, s, false, true) {
                    act = Some(NoteAct::Close);
                }
            });
        });
        if let Some(a) = act {
            self.note_act(a, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_diff_con_sus_lineas() {
        let d = "diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -3,3 +7,3 @@ fn f\n uno\n-dos\n+DOS\n tres\ndiff --git a/y b/y\n";
        let n = numbered(d);
        assert!(n.contains("   7  uno\n     -dos\n   8 +DOS\n   9  tres\ndiff --git a/y"), "{n}");
        assert!(n.contains("\n--- a/x\n+++ b/x\n"));
    }

    #[test]
    fn notas_y_arreglos() {
        let dir = std::env::temp_dir().join(format!("cid-notas-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.rs"), "uno\ndos\ntres\ndos\n").unwrap();
        let ans = r#"Aquí van:
[{"file":"a.rs","line":4,"level":"error","text":"mal","old":"dos","new":"DOS"},
 {"file":"a.rs","line":1,"level":"idea","text":"otra","old":"no está","new":"x"},
 {"file":"../../etc/passwd","line":1,"text":"fuera"},{"file":"no.rs","line":1,"text":"no existe"}]"#;
        let mut n = parse(ans, &dir).unwrap();
        assert_eq!(n.iter().map(|n| (n.line, n.level, n.fix.is_some())).collect::<Vec<_>>(), vec![(0, 3, false), (3, 1, true)]);
        assert_eq!(parse("[]", &dir).unwrap(), vec![]);
        assert!(parse("Todo bien", &dir).is_none());
        // Dos líneas nuevas arriba: la nota baja con su línea, y el arreglo
        // va a la de esa línea y no a la otra que pone lo mismo.
        let syn = crate::syntax::Syntaxes::new();
        let mut d = Doc::scratch(1, "a.rs", "x\ny\nuno\ndos\ntres\ndos\n", &syn);
        (n[0].line, n[0].said) = (2, "tres".into());
        assert_eq!(find_line(&d, &n[0]), 4);
        let line = 5;
        assert!(apply_fix(&mut d, line, "dos", "DOS"));
        assert_eq!(d.buf.text(), "x\ny\nuno\ndos\ntres\nDOS\n");
        assert!(!apply_fix(&mut d, 0, "nada", "x"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
