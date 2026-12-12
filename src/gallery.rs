//! Plantillas (menú de Cid → Plantillas…): las de ficheros nuevos y los
//! esqueletos de código (funciones, clases, bucles, pruebas…), por lenguaje,
//! con lo que quedaría a la vista. Las de fichero crean uno; las demás se
//! escriben donde está el cursor.

use crate::app::{Action, App};
use crate::i18n::tr;
use crate::widgets::{button, mono, outline_button, ui_bold, ui_font, Look};
use egui::{pos2, vec2, Align2, Id, Key, Rect, Sense, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Function,
    Type,
    Control,
    Test,
    Other,
}

pub const KINDS: &[(Option<Kind>, &str)] = &[
    (None, "Todas"),
    (Some(Kind::File), "Ficheros"),
    (Some(Kind::Function), "Funciones"),
    (Some(Kind::Type), "Clases y tipos"),
    (Some(Kind::Control), "Control"),
    (Some(Kind::Test), "Pruebas"),
    (Some(Kind::Other), "Otras"),
];

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub kind: Kind,
    /// Con la sintaxis de los esqueletos (`$0`, `\t`) o, si es de fichero,
    /// la de las plantillas (`${cursor}`, `${nombre}`…).
    pub body: String,
    /// De fichero: la extensión del que se crea.
    pub file: Option<String>,
    /// Tuya (de `snippets.toml` o de `~/.config/cid/plantillas`).
    pub user: bool,
}

pub struct Lang {
    pub name: &'static str,
    /// El nombre de su sintaxis (para los esqueletos).
    pub syntax: &'static str,
    /// Las extensiones con plantilla de fichero.
    pub exts: &'static [&'static str],
}

const fn l(name: &'static str, syntax: &'static str, exts: &'static [&'static str]) -> Lang {
    Lang { name, syntax, exts }
}

pub const LANGS: &[Lang] = &[
    l("C", "C", &["c", "h"]),
    l("C++", "C++", &["cpp", "hpp"]),
    l("Rust", "Rust", &["rs"]),
    l("Python", "Python", &["py"]),
    l("JavaScript", "JavaScript", &["js"]),
    l("TypeScript", "TypeScript", &["ts"]),
    l("Java", "Java", &["java"]),
    l("Go", "Go", &["go"]),
    l("Ada", "Ada", &["adb", "ads", "gpr"]),
    l("Shell", "Bourne Again Shell (bash)", &["sh"]),
    l("HTML", "HTML", &["html"]),
    l("CSS", "CSS", &["css"]),
    l("PHP", "PHP", &["php"]),
    l("C#", "C#", &["cs"]),
    l("Kotlin", "Kotlin", &["kt"]),
    l("Lua", "Lua", &["lua"]),
    l("Ruby", "Ruby", &["rb"]),
    l("SQL", "SQL", &["sql"]),
    l("Fortran", "Fortran", &["f90"]),
    l("Zig", "Zig", &["zig"]),
    l("Makefile", "Makefile", &[]),
    l("Markdown", "Markdown", &["md"]),
    l("LaTeX", "LaTeX", &["tex"]),
];

/// Otras plantillas de fichero, además de la de cada extensión: (lenguaje, nombre, extensión, tipo, texto).
const EXTRA: &[(&str, &str, &str, Kind, &str)] = &[
    ("Rust", "Programa (main.rs)", "rs", Kind::File, "fn main() {\n    ${cursor}\n}\n"),
    ("Rust", "Biblioteca con pruebas", "rs", Kind::Test, "pub fn ${nombre}() {\n    ${cursor}\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn funciona() {\n        ${nombre}();\n    }\n}\n"),
    ("Python", "Script con argumentos", "py", Kind::File, "import argparse\n\n\ndef main():\n    parser = argparse.ArgumentParser(description=\"${nombre}\")\n    parser.add_argument(\"fichero\")\n    args = parser.parse_args()\n    ${cursor}\n\n\nif __name__ == \"__main__\":\n    main()\n"),
    ("Python", "Pruebas (pytest)", "py", Kind::Test, "import pytest\n\n\ndef test_${nombre}():\n    ${cursor}\n    assert True\n"),
    ("JavaScript", "Módulo", "js", Kind::File, "export function ${nombre}() {\n  ${cursor}\n}\n"),
    ("JavaScript", "Pruebas (node:test)", "js", Kind::Test, "import { test } from \"node:test\";\nimport assert from \"node:assert/strict\";\n\ntest(\"${nombre}\", () => {\n  ${cursor}\n  assert.equal(1 + 1, 2);\n});\n"),
    ("TypeScript", "Módulo", "ts", Kind::File, "export function ${nombre}(): void {\n  ${cursor}\n}\n"),
    ("TypeScript", "Pruebas (vitest)", "ts", Kind::Test, "import { describe, expect, it } from \"vitest\";\n\ndescribe(\"${nombre}\", () => {\n  it(\"funciona\", () => {\n    ${cursor}\n    expect(1 + 1).toBe(2);\n  });\n});\n"),
    ("Go", "Pruebas (_test.go)", "go", Kind::Test, "package main\n\nimport \"testing\"\n\nfunc Test${nombre}(t *testing.T) {\n\t${cursor}\n}\n"),
    ("C", "Pruebas con assert", "c", Kind::Test, "#include <assert.h>\n#include <stdio.h>\n\nstatic void prueba_${nombre}(void)\n{\n    ${cursor}\n    assert(1 + 1 == 2);\n}\n\nint main(void)\n{\n    prueba_${nombre}();\n    puts(\"OK\");\n    return 0;\n}\n"),
    ("C++", "Clase (.hpp)", "hpp", Kind::Type, "#pragma once\n\nclass ${nombre} {\npublic:\n    ${nombre}();\n    ~${nombre}();\n\nprivate:\n    ${cursor}\n};\n"),
    ("Java", "Interfaz", "java", Kind::Type, "public interface ${nombre} {\n    ${cursor}\n}\n"),
    ("Java", "Pruebas (JUnit 5)", "java", Kind::Test, "import org.junit.jupiter.api.Test;\nimport static org.junit.jupiter.api.Assertions.*;\n\nclass ${nombre} {\n    @Test\n    void funciona() {\n        ${cursor}\n        assertEquals(2, 1 + 1);\n    }\n}\n"),
    ("Shell", "Script con opciones", "sh", Kind::File, "#!/usr/bin/env bash\nset -euo pipefail\n\nuso() {\n    echo \"Uso: $0 [-v] fichero\" >&2\n    exit 1\n}\n\nverbose=0\nwhile getopts \"vh\" opt; do\n    case $opt in\n        v) verbose=1 ;;\n        *) uso ;;\n    esac\ndone\nshift $((OPTIND - 1))\n[ $# -ge 1 ] || uso\n\n${cursor}\n"),
    ("CSS", "Hoja base", "css", Kind::File, "*,\n*::before,\n*::after {\n  box-sizing: border-box;\n}\n\nbody {\n  margin: 0;\n  font-family: system-ui, sans-serif;\n  line-height: 1.5;\n}\n\n${cursor}\n"),
    ("LaTeX", "Presentación (beamer)", "tex", Kind::File, "\\documentclass{beamer}\n\\usepackage[spanish]{babel}\n\\usetheme{metropolis}\n\n\\title{${nombre}}\n\\author{${autor}}\n\\date{\\today}\n\n\\begin{document}\n\n\\maketitle\n\n\\begin{frame}{Primera}\n  ${cursor}\n\\end{frame}\n\n\\end{document}\n"),
    ("LaTeX", "Carta", "tex", Kind::File, "\\documentclass[12pt]{letter}\n\\usepackage[spanish]{babel}\n\n\\signature{${autor}}\n\\address{Dirección}\n\n\\begin{document}\n\\begin{letter}{Destinatario}\n\\opening{Estimado/a:}\n\n${cursor}\n\n\\closing{Un saludo,}\n\\end{letter}\n\\end{document}\n"),
    ("Makefile", "Makefile de C", "Makefile", Kind::File, "CC ?= cc\nCFLAGS ?= -Wall -Wextra -O2 -g\nSRC := $(wildcard src/*.c)\nOBJ := $(SRC:.c=.o)\n\n${nombre}: $(OBJ)\n\t$(CC) $(CFLAGS) -o $@ $^\n\n.PHONY: clean\nclean:\n\trm -f $(OBJ) ${nombre}\n${cursor}"),
];

/// Qué es un esqueleto, por su nombre.
fn kind_of(label: &str) -> Kind {
    let l = label.to_lowercase();
    let first = l.split([' ', '/']).next().unwrap_or("");
    if l.contains("test") || l.contains("prueba") {
        return Kind::Test;
    }
    if matches!(first, "main" | "function" | "función" | "fn" | "def" | "func" | "fun" | "método" | "procedure" | "lambda" | "async") {
        return Kind::Function;
    }
    if matches!(first, "class" | "clase" | "struct" | "enum" | "interface" | "trait" | "impl" | "record" | "data" | "namespace" | "package" | "create" | "módulo") {
        return Kind::Type;
    }
    if matches!(first, "if" | "for" | "while" | "switch" | "case" | "try" | "match" | "loop" | "foreach" | "each" | "select" | "when" | "do" | "begin" | "with" | "exception" | "declare" | "lista") {
        return Kind::Control;
    }
    Kind::Other
}

/// Todo lo de un lenguaje: primero las de fichero y luego los esqueletos.
pub fn items(lang: &Lang, user: &crate::snippets::UserSnippets) -> Vec<Item> {
    let mut out = Vec::new();
    // Las tuyas de ~/.config/cid/plantillas (plantilla.<ext>).
    for ext in lang.exts {
        if let Some(body) = crate::templates::user_template(ext) {
            out.push(Item { label: format!("plantilla.{ext}"), kind: Kind::File, body, file: Some(ext.to_string()), user: true });
        }
    }
    for ext in lang.exts {
        if let Some(body) = crate::templates::builtin(ext) {
            out.push(Item { label: format!("{} (.{ext})", tr("Fichero nuevo")), kind: Kind::File, body: body.into(), file: Some(ext.to_string()), user: false });
        }
    }
    for (name, label, ext, kind, body) in EXTRA.iter().filter(|e| e.0 == lang.name) {
        let _ = name;
        out.push(Item { label: tr(label).into_owned(), kind: *kind, body: body.to_string(), file: Some(ext.to_string()), user: false });
    }
    for (label, body) in user.for_lang(lang.syntax) {
        out.push(Item { kind: kind_of(&label), label, body, file: None, user: true });
    }
    for s in crate::snippets::for_syntax(lang.syntax) {
        out.push(Item { label: tr(s.label).into_owned(), kind: kind_of(s.label), body: s.body.to_string(), file: None, user: false });
    }
    out
}

/// Cómo quedaría (sin las marcas del cursor ni las variables).
pub fn preview(it: &Item, stem: &str) -> String {
    let mut t = it.body.replace("${cursor}", "").replace("$0", "").replace('\t', "    ");
    if it.file.is_some() {
        let (date, year) = crate::templates::today();
        let guard = format!("{}_{}", stem.to_uppercase(), it.file.as_deref().unwrap_or("").to_uppercase());
        for (k, v) in [("${nombre}", stem), ("${fichero}", stem), ("${fecha}", &date), ("${año}", &year), ("${GUARDA}", &guard), ("${licencia}", ""), ("${autor}", "")] {
            t = t.replace(k, v);
        }
    }
    t
}

pub struct Gallery {
    pub lang: usize,
    pub kind: usize,
    pub sel: usize,
    lang_scroll: f32,
    list_scroll: f32,
    first: bool,
}

impl Gallery {
    /// Con el lenguaje del fichero que se ve, si está.
    pub fn new(syntax: Option<&str>) -> Self {
        let lang = syntax
            .and_then(|s| {
                let s = s.to_lowercase();
                LANGS.iter().position(|l| l.syntax.to_lowercase() == s || l.name.to_lowercase() == s).or_else(|| {
                    if s.contains("javascript") {
                        Some(4)
                    } else if s.contains("typescript") {
                        Some(5)
                    } else if s.contains("bash") || s.contains("shell") {
                        LANGS.iter().position(|l| l.name == "Shell")
                    } else {
                        None
                    }
                })
            })
            .unwrap_or(0);
        Self { lang, kind: 0, sel: 0, lang_scroll: 0.0, list_scroll: 0.0, first: true }
    }
}

impl App {
    pub fn open_gallery(&mut self) {
        let syntax = self.doc().filter(|d| !d.is_media()).map(|d| self.syn.name(d.syn.syntax).to_string());
        self.dialog = Some(crate::dialogs::Dialog::Gallery(Box::new(Gallery::new(syntax.as_deref()))));
    }

    /// Usar una plantilla: crear el fichero (pidiendo el nombre) o escribirla en el cursor.
    fn use_template(&mut self, it: &Item) {
        match &it.file {
            Some(ext) => {
                let dir = self.doc().and_then(|d| d.path.as_ref()).and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or_else(|| self.root.clone());
                let name = if ext.contains('.') || ext.chars().next().is_some_and(|c| c.is_uppercase()) { ext.clone() } else { format!("nuevo.{ext}") };
                self.dialog = Some(crate::dialogs::Dialog::prompt("Nuevo archivo", name, crate::dialogs::PromptKind::NewFileFrom(dir, it.body.clone())));
            }
            None => {
                if self.doc().is_none_or(|d| d.is_media() || d.preview.is_some() || d.temp) {
                    self.new_doc();
                }
                self.actions.push(Action::InsertSnippet(it.body.clone()));
            }
        }
    }

    /// El diálogo. Devuelve si se cierra.
    pub fn gallery_ui(&mut self, ui: &mut Ui, full: Rect, g: &mut Gallery, lk: &Look, id: Id, enter: bool, bh: f32) -> bool {
        let t = lk.t.clone();
        let s = lk.size;
        let rect = crate::dialogs::dialog_frame(ui, full, vec2(980.0, 600.0), lk, id, "Plantillas");
        self.user_snippets.refresh();
        let lang = &LANGS[g.lang.min(LANGS.len() - 1)];
        let all = items(lang, &self.user_snippets);
        let want = KINDS[g.kind].0;
        let shown: Vec<&Item> = all.iter().filter(|it| want.is_none_or(|k| k == it.kind)).collect();
        g.sel = g.sel.min(shown.len().saturating_sub(1));
        let row_h = (s * 1.9).round();
        let top = rect.top() + 84.0;
        let bottom = rect.bottom() - 24.0 - bh - 14.0;
        let p = ui.painter().clone();

        // El lenguaje, a la izquierda.
        let lcol = Rect::from_min_max(pos2(rect.left() + 16.0, top), pos2(rect.left() + 166.0, bottom));
        p.text(pos2(lcol.left() + 8.0, top - 8.0), Align2::LEFT_BOTTOM, tr("Lenguaje"), ui_font(s * 0.85), t.muted);
        let lresp = ui.interact(lcol, id.with("gal-langs"), Sense::hover());
        if lresp.hovered() {
            g.lang_scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        g.lang_scroll = g.lang_scroll.clamp(0.0, (LANGS.len() as f32 * row_h - lcol.height()).max(0.0));
        let lp = p.with_clip_rect(lcol);
        for (i, l) in LANGS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(lcol.left(), lcol.top() + i as f32 * row_h - g.lang_scroll), vec2(lcol.width(), row_h));
            if !r.intersects(lcol) {
                continue;
            }
            let resp = ui.interact(r.intersect(lcol), id.with(("gal-lang", i)), Sense::click());
            let on = i == g.lang;
            if on {
                lp.rect_filled(r.shrink2(vec2(0.0, 1.0)), lk.radius, crate::theme::alpha(t.accent, 0.25));
            } else if resp.hovered() {
                lp.rect_filled(r.shrink2(vec2(0.0, 1.0)), lk.radius, t.raised);
            }
            lp.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, l.name, if on { ui_bold(s) } else { ui_font(s) }, t.fg);
            if resp.clicked() && !on {
                g.lang = i;
                g.sel = 0;
                g.list_scroll = 0.0;
            }
        }

        // El tipo, arriba.
        let mut x = lcol.right() + 18.0;
        for (k, (_, name)) in KINDS.iter().enumerate() {
            let w = crate::widgets::text_w(&p, &tr(name), ui_font(s)) + 22.0;
            let r = Rect::from_min_size(pos2(x, top - 6.0), vec2(w, row_h));
            let n = all.iter().filter(|it| KINDS[k].0.is_none_or(|kk| kk == it.kind)).count();
            if button(ui, r, id.with(("gal-kind", k)), name, lk, n > 0, k == g.kind).clicked() {
                g.kind = k;
                g.sel = 0;
                g.list_scroll = 0.0;
            }
            x = r.right() + 6.0;
        }

        // La lista y, al lado, lo que quedaría.
        let body_top = top + row_h + 8.0;
        let list = Rect::from_min_max(pos2(lcol.right() + 18.0, body_top), pos2(lcol.right() + 18.0 + 280.0, bottom));
        let view = Rect::from_min_max(pos2(list.right() + 14.0, body_top), pos2(rect.right() - 20.0, bottom));
        p.rect_filled(view, lk.radius, t.bg);
        // Las flechas mueven la elección; Intro la usa.
        let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
        if down && g.sel + 1 < shown.len() {
            g.sel += 1;
        }
        if up && g.sel > 0 {
            g.sel -= 1;
        }
        let lresp = ui.interact(list, id.with("gal-list"), Sense::hover());
        if lresp.hovered() {
            g.list_scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        if up || down {
            let y = g.sel as f32 * row_h;
            g.list_scroll = g.list_scroll.clamp(y + row_h - list.height(), y);
        }
        g.list_scroll = g.list_scroll.clamp(0.0, (shown.len() as f32 * row_h - list.height()).max(0.0));
        let cp = p.with_clip_rect(list);
        let mut chosen = None;
        if shown.is_empty() {
            p.text(pos2(list.left() + 8.0, list.top() + row_h * 0.5), Align2::LEFT_CENTER, tr("No hay plantillas de este tipo"), ui_font(s), t.muted);
        }
        for (i, it) in shown.iter().enumerate() {
            let r = Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * row_h - g.list_scroll), vec2(list.width(), row_h));
            if !r.intersects(list) {
                continue;
            }
            let resp = ui.interact(r.intersect(list), id.with(("gal-item", g.lang, g.kind, i)), Sense::click());
            let on = i == g.sel;
            if on {
                cp.rect_filled(r.shrink2(vec2(0.0, 1.0)), lk.radius, crate::theme::alpha(t.accent, 0.25));
            } else if resp.hovered() {
                cp.rect_filled(r.shrink2(vec2(0.0, 1.0)), lk.radius, t.raised);
            }
            // Un punto de color: qué hace (crea un fichero, o se escribe en el cursor).
            let dot = if it.file.is_some() { t.green } else { t.accent };
            cp.circle_filled(pos2(r.left() + 10.0, r.center().y), 3.0, dot);
            let mut label = it.label.clone();
            if it.user {
                label = format!("{label} · {}", tr("tuya"));
            }
            let font = ui_font(s);
            cp.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, crate::widgets::elide(&cp, &label, font.clone(), r.width() - 30.0), font, t.fg);
            if resp.clicked() {
                g.sel = i;
            }
            if resp.double_clicked() {
                chosen = Some(i);
            }
        }
        if let Some(it) = shown.get(g.sel) {
            let text = preview(it, "nombre");
            let vp = p.with_clip_rect(view.shrink(6.0));
            let lh = (s * 1.45).round();
            let font = mono(s * 0.95);
            let note = if it.file.is_some() { tr("Crea un fichero nuevo") } else { tr("Se escribe donde está el cursor") };
            vp.text(pos2(view.left() + 12.0, view.top() + 10.0), Align2::LEFT_TOP, note, ui_font(s * 0.85), t.muted);
            for (k, line) in text.lines().enumerate() {
                let y = view.top() + 34.0 + k as f32 * lh;
                if y > view.bottom() {
                    break;
                }
                vp.text(pos2(view.left() + 12.0, y), Align2::LEFT_TOP, line, font.clone(), t.fg);
            }
        }
        if g.first {
            g.first = false;
            crate::app::release_focus(ui.ctx());
        }

        // Los botones.
        let yb = rect.bottom() - 24.0 - bh;
        let ok = Rect::from_min_size(pos2(rect.right() - 26.0 - 150.0, yb), vec2(150.0, bh));
        let cancel = Rect::from_min_size(pos2(ok.left() - 120.0, yb), vec2(110.0, bh));
        let hint = tr("Las tuyas: snippets.toml y ~/.config/cid/plantillas");
        p.text(pos2(rect.left() + 26.0, yb + bh * 0.5), Align2::LEFT_CENTER, hint, ui_font(s * 0.85), t.muted);
        if outline_button(ui, cancel, id.with("gal-cancel"), "Cancelar", lk, false).clicked() {
            return true;
        }
        let label = if shown.get(g.sel).is_some_and(|it| it.file.is_some()) { "Crear fichero…" } else { "Insertar" };
        if (outline_button(ui, ok, id.with("gal-ok"), label, lk, true).clicked() || enter) && !shown.is_empty() {
            chosen = Some(g.sel);
        }
        if let Some(i) = chosen {
            let it = shown[i].clone();
            self.use_template(&it);
            // Si se abre el diálogo del nombre, este ya no vuelve.
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plantillas_por_lenguaje() {
        let user = crate::snippets::UserSnippets::default();
        let c = items(&LANGS[0], &user);
        assert!(c.iter().any(|i| i.kind == Kind::File && i.file.as_deref() == Some("h")));
        assert!(c.iter().any(|i| i.kind == Kind::Control));
        assert!(c.iter().any(|i| i.kind == Kind::Test));
        let rust = items(LANGS.iter().find(|l| l.name == "Rust").unwrap(), &user);
        assert!(rust.iter().any(|i| i.kind == Kind::Function));
        assert!(rust.iter().any(|i| i.kind == Kind::Type));
        assert_eq!(kind_of("if / else"), Kind::Control);
        assert_eq!(kind_of("struct"), Kind::Type);
        assert_eq!(kind_of("módulo de tests"), Kind::Test);
        assert!(preview(&c[0], "lista").contains("main") || preview(&c[0], "lista").contains("LISTA"));
        assert_eq!(Gallery::new(Some("Rust")).lang, 2);
    }
}
