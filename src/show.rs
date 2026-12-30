//! Lo que se enciende y se apaga desde el botón «Mostrar» de la barra de
//! arriba, cada cosa con su atajo (que se cambia en Ajustes → Atajos, como los
//! demás): las ayudas que se ven en el editor y las sugerencias al escribir.

use crate::settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Minimap,
    Sticky,
    Crumbs,
    Guides,
    Rainbow,
    Colors,
    Unicode,
    Hints,
    Values,
    RefCounts,
    GitGutter,
    Blame,
    Wrap,
    Words,
    Snippets,
    Ai,
}

/// Cada interruptor: lo que es, cómo se llama en el menú, el nombre de su
/// orden (el de Ajustes → Atajos y la paleta) y su atajo de fábrica. Una raya
/// separa los grupos (lo que se ve, git, las líneas y las sugerencias).
pub const ALL: &[(Show, &str, &str, &str, bool)] = &[
    (Show::Minimap, "Minimapa", "Mostrar u ocultar el minimapa", "Ctrl+Alt+M", false),
    (Show::Sticky, "Cabecera fija", "Mostrar u ocultar la cabecera fija", "Ctrl+Alt+H", false),
    (Show::Crumbs, "Ruta y símbolos", "Mostrar u ocultar la ruta y los símbolos", "Ctrl+Alt+R", false),
    (Show::Guides, "Guías de sangría", "Mostrar u ocultar las guías de sangría", "Ctrl+Alt+G", false),
    (Show::Rainbow, "Paréntesis de colores", "Mostrar u ocultar los paréntesis de colores", "Ctrl+Alt+B", false),
    (Show::Colors, "Muestras de los colores", "Mostrar u ocultar las muestras de los colores", "", false),
    (Show::Unicode, "Caracteres invisibles", "Mostrar u ocultar los caracteres invisibles", "Ctrl+Alt+U", false),
    (Show::Hints, "Tipos deducidos", "Mostrar u ocultar los tipos deducidos", "Ctrl+Alt+Y", false),
    (Show::Values, "Valores al depurar", "Mostrar u ocultar los valores al depurar", "", false),
    (Show::RefCounts, "Cuántas veces se usa cada función", "Mostrar u ocultar cuántas veces se usa cada función", "", false),
    (Show::GitGutter, "Marcas de git en el margen", "Mostrar u ocultar las marcas de git", "", true),
    (Show::Blame, "Autor de cada línea (git)", "Mostrar u ocultar el autor de cada línea", "Ctrl+Alt+A", false),
    (Show::Wrap, "Ajustar las líneas largas", "Ajustar las líneas largas", "Alt+Z", true),
    (Show::Words, "Sugerir palabras al escribir", "Sugerir o no palabras al escribir", "Ctrl+Alt+W", true),
    (Show::Snippets, "Sugerir esqueletos (if, switch…)", "Sugerir o no los esqueletos", "Ctrl+Alt+S", false),
    (Show::Ai, "Sugerencias de la IA", "Encender o apagar las sugerencias de la IA", "Ctrl+Alt+I", false),
];

impl Show {
    /// Cómo está ahora.
    pub fn get(self, s: &Settings) -> bool {
        match self {
            Show::Minimap => s.minimap,
            Show::Sticky => s.sticky_header,
            Show::Crumbs => s.breadcrumbs,
            Show::Guides => s.indent_guides,
            Show::Rainbow => s.rainbow,
            Show::Colors => s.css_colors,
            Show::Unicode => s.unicode_marks,
            Show::Hints => s.inlay_hints,
            Show::Values => s.debug_values,
            Show::RefCounts => s.ref_counts,
            Show::GitGutter => s.git_gutter,
            Show::Blame => s.inline_blame,
            Show::Wrap => s.wrap,
            Show::Words => s.suggest_words,
            Show::Snippets => s.suggest_snippets,
            Show::Ai => s.ai_suggest,
        }
    }

    /// Le da la vuelta (lo de ajustar las líneas y la IA lo hacen sus acciones).
    pub fn flip(self, s: &mut Settings) {
        let v = match self {
            Show::Minimap => &mut s.minimap,
            Show::Sticky => &mut s.sticky_header,
            Show::Crumbs => &mut s.breadcrumbs,
            Show::Guides => &mut s.indent_guides,
            Show::Rainbow => &mut s.rainbow,
            Show::Colors => &mut s.css_colors,
            Show::Unicode => &mut s.unicode_marks,
            Show::Hints => &mut s.inlay_hints,
            Show::Values => &mut s.debug_values,
            Show::RefCounts => &mut s.ref_counts,
            Show::GitGutter => &mut s.git_gutter,
            Show::Blame => &mut s.inline_blame,
            Show::Wrap => &mut s.wrap,
            Show::Words => &mut s.suggest_words,
            Show::Snippets => &mut s.suggest_snippets,
            Show::Ai => &mut s.ai_suggest,
        };
        *v = !*v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_interruptor_cambia_lo_suyo() {
        let mut s = Settings::default();
        for (sh, ..) in ALL {
            let before = sh.get(&s);
            sh.flip(&mut s);
            assert_ne!(before, sh.get(&s), "{sh:?}");
        }
        // Sin atajos repetidos.
        let keys: Vec<&str> = ALL.iter().map(|a| a.3).filter(|k| !k.is_empty()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys.len(), sorted.len());
    }
}
