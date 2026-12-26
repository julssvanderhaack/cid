//! Abrir rápido (`Ctrl+P`) y la paleta de órdenes (`Ctrl+Shift+P`): una
//! lista que se criba con búsqueda difusa. En «abrir rápido», `:N` va a la
//! línea N y `#nombre` busca funciones y tipos del proyecto.

use crate::app::{Action, App, SideTab};
use crate::dialogs::{Dialog, MenuItem};
use crate::i18n::tr;

/// Puntúa `hay` contra `needle` (letras en orden, no seguidas a la fuerza).
/// Devuelve la puntuación y qué caracteres casan; None si no casa.
pub fn fuzzy(needle: &str, hay: &str) -> Option<(i32, Vec<usize>)> {
    if needle.is_empty() {
        return Some((0, vec![]));
    }
    let h: Vec<char> = hay.chars().collect();
    let hl: Vec<char> = h.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    // Si está entero y seguido, eso vale más que letras sueltas.
    let nl: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if nl.len() <= hl.len() {
        let mut best: Option<(i32, usize)> = None;
        for i in 0..=hl.len() - nl.len() {
            if hl[i..i + nl.len()] == nl[..] {
                let start = i == 0 || matches!(h[i - 1], '/' | '_' | '-' | '.' | ' ' | '›');
                let sc = 200 + if start { 60 } else { 0 } - (i as i32).min(40) - (h.len() as i32) / 4;
                if best.is_none_or(|(b, _)| sc > b) {
                    best = Some((sc, i));
                }
            }
        }
        if let Some((sc, i)) = best {
            return Some((sc, (i..i + nl.len()).collect()));
        }
    }
    let mut hits = Vec::new();
    let mut score = 0i32;
    let mut at = 0usize;
    let mut prev: Option<usize> = None;
    for nc in needle.chars().flat_map(char::to_lowercase) {
        if nc == ' ' {
            continue;
        }
        let i = (at..hl.len()).find(|&i| hl[i] == nc)?;
        score += 10;
        if prev == Some(i.wrapping_sub(1)) {
            score += 15; // seguidas
        }
        let start = i == 0 || matches!(h[i - 1], '/' | '_' | '-' | '.' | ' ' | '›') || (h[i].is_uppercase() && h[i - 1].is_lowercase());
        if start {
            score += 12; // al empezar una palabra
        }
        if i == 0 {
            score += 8;
        }
        hits.push(i);
        prev = Some(i);
        at = i + 1;
    }
    score -= (h.len() as i32) / 4;
    score -= hits.first().map(|f| *f as i32).unwrap_or(0).min(20);
    Some((score, hits))
}

/// Aplana un menú en «Edición › Comentar», con su atajo.
fn flatten(items: &[MenuItem], prefix: &str, out: &mut Vec<(String, Action)>) {
    for it in items {
        if !it.enabled {
            continue;
        }
        let label = if prefix.is_empty() { it.label.clone() } else { format!("{prefix} › {}", it.label) };
        if !it.sub.is_empty() {
            flatten(&it.sub, &label, out);
        } else if let Some(a) = &it.action {
            let label = label.trim_end_matches('…').to_string();
            out.push((if it.hint.is_empty() { label } else { format!("{label}\t{}", it.hint) }, a.clone()));
        }
    }
}

impl App {
    pub fn quick_open(&mut self) {
        let Some(index) = self.code.index.as_ref() else {
            self.say("Aún se está leyendo el proyecto", true);
            return;
        };
        let root = index.root.clone();
        let mut items: Vec<(String, Action)> = Vec::with_capacity(index.all.len() + index.syms.len());
        // Primero los abiertos, luego el resto.
        let open: Vec<std::path::PathBuf> = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        let mut files: Vec<&std::path::PathBuf> = index.all.iter().collect();
        files.sort_by_key(|p| !open.contains(p));
        for p in files {
            let rel = p.strip_prefix(&root).unwrap_or(p);
            let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = rel.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            items.push((format!("{name}\t{dir}"), Action::OpenPath(p.clone())));
        }
        for s in &index.syms {
            let path = index.path(s);
            let rel = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().into_owned();
            items.push((format!("#{}\t{rel}:{}", s.name, s.line + 1), Action::OpenAt(path.to_path_buf(), s.line as usize, 0)));
        }
        let mut d = Dialog::picker_raw(&tr("Abrir rápido"), items);
        if let Dialog::Picker { quick, .. } = &mut d {
            *quick = true;
        }
        self.dialog = Some(d);
    }

    pub fn command_palette(&mut self) {
        let mut items = Vec::new();
        let at = egui::Pos2::ZERO;
        flatten(&self.logo_menu(at).items, "", &mut items);
        flatten(&self.edit_menu(at).items, &tr("Edición"), &mut items);
        // Lo que tiene botón propio y ya no está en los menús.
        let prev = self.doc().is_some_and(|d| d.can_preview());
        let has = self.doc().is_some();
        let view = vec![
            MenuItem::new("Vista previa", "Ctrl+Shift+V", Action::TogglePreview).enabled(prev),
            MenuItem::new("Vista previa al lado", "", Action::SplitPreview).enabled(prev),
            MenuItem::new("Vista partida", "Ctrl+\\", Action::ToggleSplit).enabled(has),
            MenuItem::new("Ajustar las líneas largas", "Alt+Z", Action::ToggleWrap),
            MenuItem::new("Mostrar u ocultar la barra lateral", "Ctrl+B", Action::ToggleSidebar),
            MenuItem::new("Mostrar u ocultar la terminal", "Ctrl+J", Action::ToggleTerminal),
            MenuItem::new("Buscar en el proyecto…", "Ctrl+Shift+F", Action::FindInProject),
        ];
        flatten(&view.into_iter().filter(|i| i.enabled).collect::<Vec<_>>(), "", &mut items);
        if self.doc().is_some_and(|d| !d.is_media()) {
            let code = [
                ("Ir a la definición", "F12", Action::Goto(crate::code::Goto::Definition)),
                ("Ver la definición aquí", "Alt+F12", Action::Goto(crate::code::Goto::Peek)),
                ("Ir a la declaración", "Ctrl+F12", Action::Goto(crate::code::Goto::Declaration)),
                ("Ir a la implementación", "", Action::Goto(crate::code::Goto::Implementation)),
                ("Buscar sus usos", "Shift+F12", Action::Goto(crate::code::Goto::References)),
                ("Renombrar…", "F2", Action::RenameSymbol),
                ("Errores y avisos", "", Action::ShowProblems),
            ];
            flatten(&code.into_iter().map(|(l, h, a)| MenuItem::new(l, h, a)).collect::<Vec<_>>(), "", &mut items);
        }
        if self.git.repo.is_some() {
            flatten(&self.more_menu(at).items, "Git", &mut items);
        }
        let panels = [
            ("Explorador", "Ctrl+Shift+E", SideTab::Explorer),
            ("Pestañas", "Ctrl+Shift+T", SideTab::Tabs),
            ("Navegar", "Ctrl+Shift+N", SideTab::Outline),
            ("Esqueletos", "", SideTab::Snippets),
            ("Buscar", "Ctrl+F", SideTab::Search),
            ("Git", "Ctrl+Shift+G", SideTab::Git),
        ];
        let panels: Vec<MenuItem> = panels.into_iter().map(|(l, h, t)| MenuItem::new(l, h, Action::ShowSide(t))).collect();
        flatten(&panels, &tr("Panel"), &mut items);
        let themes: Vec<MenuItem> = self.themes.iter().map(|t| MenuItem::new(t.name, "", Action::SetTheme(t.name.to_string()))).collect();
        flatten(&themes, &tr("Tema"), &mut items);
        let langs = vec![MenuItem::new("Español", "", Action::SetLang("es".into())), MenuItem::new("English", "", Action::SetLang("en".into()))];
        flatten(&langs, &tr("Idioma"), &mut items);
        let more = vec![
            MenuItem::new("Abrir rápido", "Ctrl+P", Action::QuickOpen),
            MenuItem::new("Cambiar el lenguaje del fichero", "", Action::PickLanguage),
            MenuItem::new("Pantalla completa", "F11", Action::ToggleFullscreen),
            MenuItem::new("Tus propios esqueletos (snippets.toml)", "", Action::EditSnippets),
        ];
        flatten(&more, "", &mut items);
        // Ejecutar, tareas, lanzadores y pruebas.
        if let Some(m) = self.run_menu(at) {
            flatten(&m.items, &tr("Ejecutar"), &mut items);
        }
        let file = self.doc().and_then(|d| d.path.clone());
        for t in crate::launch::tasks(&self.root, file.as_deref()) {
            items.push((format!("{} › {}\t{}", tr("Tarea"), t.name, t.cmd), Action::RunTask(t.name, t.cmd)));
        }
        for l in crate::launch::launches(&self.root, file.as_deref()) {
            items.push((format!("{} › {}", tr("Depurar"), l.cfg.name), Action::DebugWith(Box::new(l.cfg), l.before)));
        }
        items.push((tr("Tareas").into_owned() + "\tF5", Action::Tasks));
        if !self.doc_tests().is_empty() {
            flatten(
                &[
                    MenuItem::new("Ejecutar esta prueba", "", Action::RunTest(None)),
                    MenuItem::new("Ejecutar las pruebas del fichero", "", Action::RunFileTests),
                ],
                "",
                &mut items,
            );
        }
        // Y cualquier orden con atajo que aún no esté.
        let label = |s: &str| s.split('\t').next().unwrap_or("").rsplit(" › ").next().unwrap_or("").to_string();
        let have: std::collections::HashSet<String> = items.iter().map(|(l, _)| label(l)).collect();
        let rest: Vec<MenuItem> = crate::keys::COMMANDS
            .iter()
            .filter(|c| !have.contains(tr(c.name).trim_end_matches('…')))
            .map(|c| MenuItem::new(c.name, c.keys, (c.action)()))
            .collect();
        flatten(&rest, "", &mut items);
        let mut seen = std::collections::HashSet::new();
        items.retain(|(l, _)| seen.insert(l.clone()));
        self.dialog = Some(Dialog::picker_raw(&tr("Órdenes"), items));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_ranks() {
        assert!(fuzzy("xyz", "util.c").is_none());
        let (a, hits) = fuzzy("utc", "util.c").unwrap();
        assert_eq!(hits, vec![0, 1, 5]);
        let (b, _) = fuzzy("utc", "src/mucho/ruta/larga/utilidades.cpp").unwrap();
        assert!(a > b);
        assert!(fuzzy("Gco", "Git › Comparar").is_some());
    }
}
