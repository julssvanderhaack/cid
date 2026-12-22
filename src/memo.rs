//! La memoria del proyecto: cuando le corriges algo al agente («no uses esa
//! biblioteca», «siempre con tabuladores»), Cid ofrece apuntarlo en el
//! fichero que el agente lee al empezar (`CLAUDE.md`, o `AGENTS.md` los
//! demás), para no repetírselo en cada conversación. También con
//! `/recuerda …`.

use crate::app::App;
use crate::i18n::tr;
use std::path::Path;

const HEAD: &str = "## Preferencias";

/// Lo que en un mensaje suena a una regla para siempre: esa frase.
pub fn rule(text: &str) -> Option<String> {
    use std::sync::LazyLock;
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(^|[\s,;:(¿¡])(siempre|nunca|jamás|de ahora en adelante|a partir de ahora|desde ahora|recuerda que|que no se te olvide|no uses|no utilices|no toques|no añadas|no pongas|no hagas|no quiero que|prefiero|usa siempre|en este proyecto|always|never|from now on|remember (that|to)|don'?t (use|add|touch)|do not (use|add|touch)|i prefer|in this project)\b",
        )
        .unwrap()
    });
    // El código pegado no son reglas.
    let text = text.split("```").step_by(2).collect::<Vec<_>>().join("\n");
    let mut from = 0;
    let mut parts = Vec::new();
    for (i, c) in text.char_indices() {
        let end = c == '\n' || (matches!(c, '.' | '!' | '?') && text[i + c.len_utf8()..].starts_with([' ', '\n']));
        if end {
            parts.push(&text[from..i + if c == '\n' { 0 } else { c.len_utf8() }]);
            from = i + c.len_utf8();
        }
    }
    parts.push(&text[from..]);
    parts
        .into_iter()
        .map(|p| p.trim().trim_start_matches(['-', '*', ' ']))
        .find(|p| {
            let n = p.chars().count();
            // Una pregunta no es una regla, y «no funciona nunca» no manda nada…
            (12..=240).contains(&n) && !p.ends_with('?') && !p.starts_with('/') && RE.is_match(p) && !p.to_lowercase().contains("funciona")
        })
        .map(str::to_string)
}

/// El texto del fichero con la regla añadida en su apartado; `None` si ya está.
fn with_rule(text: &str, rule: &str) -> Option<String> {
    let rule = rule.split_whitespace().collect::<Vec<_>>().join(" ");
    let item = format!("- {rule}");
    if text.lines().any(|l| l.trim().eq_ignore_ascii_case(&item)) {
        return None;
    }
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<&str> = text.lines().collect();
    match lines.iter().position(|l| l.trim() == HEAD) {
        Some(h) => {
            // Al final del apartado, antes de las líneas en blanco que lo cierran.
            let end = lines[h + 1..].iter().position(|l| l.starts_with('#')).map_or(lines.len(), |k| h + 1 + k);
            let at = lines[..end].iter().rposition(|l| !l.trim().is_empty()).unwrap_or(h) + 1;
            if at == h + 1 {
                lines.insert(at, "");
                lines.insert(at + 1, &item);
            } else {
                lines.insert(at, &item);
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push("");
            }
            lines.extend([HEAD, "", &item]);
        }
    }
    Some(format!("{}{nl}", lines.join(nl)))
}

fn write(file: &Path, rule: &str) -> Result<bool, String> {
    let old = match std::fs::read(file) {
        Ok(b) => String::from_utf8(b).map_err(|_| "no es texto UTF-8".to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    match with_rule(&old, rule) {
        None => Ok(false),
        // Se escribe donde apunte, si es un enlace (CLAUDE.md → AGENTS.md).
        Some(t) => {
            let real = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
            crate::fsutil::write_atomic(&real, t.as_bytes()).map(|_| true).map_err(|e| e.to_string())
        }
    }
}

impl App {
    /// El fichero que lee el agente de ahora.
    pub fn memo_file(&self) -> &'static str {
        if self.agent.is_claude() { "CLAUDE.md" } else { "AGENTS.md" }
    }

    /// Al mandar un mensaje: si trae una regla, se ofrece apuntarla.
    pub fn memo_look(&mut self, text: &str) {
        self.memo = if self.settings.agent_memory && self.agent.is_cli() { rule(text) } else { None };
    }

    /// Apunta la regla. Devuelve lo que hay que decir y si ha ido mal.
    pub fn memo_save(&mut self, rule: &str) {
        let name = self.memo_file();
        let file = self.root.join(name);
        self.memo = None;
        if rule.trim().is_empty() {
            return;
        }
        if self.docs.iter().any(|d| d.path.as_ref() == Some(&file) && d.dirty()) {
            self.memo = Some(rule.to_string());
            self.say(tr(&format!("Guarda antes {name}: tiene cambios")).into_owned(), true);
            return;
        }
        match write(&file, rule) {
            Ok(true) => self.say(tr(&format!("Apuntado en {name}")).into_owned(), false),
            Ok(false) => self.say(tr(&format!("Ya estaba en {name}")).into_owned(), false),
            Err(e) => self.say(format!("{name}: {e}"), true),
        }
        self.watch.last_check = None;
        self.explorer.refresh();
    }
}

/// La tarjeta que lo ofrece: `Some(true)`, apuntarlo.
pub fn card(rule: &mut String, file: &str, ui: &mut egui::Ui, t: &crate::theme::Theme, s: f32) -> Option<bool> {
    use egui::{FontId, RichText};
    let small = FontId::proportional(s * 0.9);
    let mut act = None;
    egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add(egui::Label::new(RichText::new(tr(&format!("¿Lo apunto en {file}, para no tener que repetírselo?"))).font(small.clone()).color(t.fg)).wrap());
        ui.add(egui::TextEdit::multiline(rule).id(egui::Id::unique("memo-rule")).desired_rows(1).desired_width(f32::INFINITY).font(FontId::proportional(s)).text_color(t.fg));
        ui.horizontal(|ui| {
            if crate::aiedit::cbtn(ui, "Apuntarlo", t, s * 0.9, true, !rule.trim().is_empty()) {
                act = Some(true);
            }
            if crate::aiedit::cbtn(ui, "Ahora no", t, s * 0.9, false, true) {
                act = Some(false);
            }
        });
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn que_es_una_regla() {
        assert_eq!(rule("Bien. No uses boost, con la estándar basta. Y arregla lo otro.").as_deref(), Some("No uses boost, con la estándar basta."));
        assert_eq!(rule("a partir de ahora los comentarios en español").as_deref(), Some("a partir de ahora los comentarios en español"));
        assert_eq!(rule("Please never add new dependencies").as_deref(), Some("Please never add new dependencies"));
        for no in ["arregla la suma", "¿por qué nunca sale el botón?", "esto no funciona nunca bien", "mira:\n```\n// no uses esto jamás\n```", "siempre"] {
            assert_eq!(rule(no), None, "{no}");
        }
    }

    #[test]
    fn se_apunta_en_su_sitio() {
        let one = with_rule("# Proyecto\n\nHola.\n", "No  uses\nboost.").unwrap();
        assert_eq!(one, "# Proyecto\n\nHola.\n\n## Preferencias\n\n- No uses boost.\n");
        let two = with_rule(&format!("{one}\n## Otra\n\nfin\n"), "Tabuladores.").unwrap();
        assert_eq!(two, "# Proyecto\n\nHola.\n\n## Preferencias\n\n- No uses boost.\n- Tabuladores.\n\n## Otra\n\nfin\n");
        assert_eq!(with_rule(&two, "tabuladores."), None);
        assert_eq!(with_rule("", "Sí.").unwrap(), "## Preferencias\n\n- Sí.\n");
    }
}
