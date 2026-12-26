//! Los iconos del explorador: una carpeta (abierta o cerrada) o, para un
//! fichero, según su tipo: una imagen, un documento, un paquete… o una
//! chapita con las letras del lenguaje, en su color de siempre.

use crate::theme::{mix, rgb, Theme};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Shape, Stroke, StrokeKind};

enum Glyph {
    /// Unas letras sobre una chapita de color.
    Badge(&'static str),
    /// Una hoja con la esquina doblada y unas rayas (texto, documentos).
    Page,
    /// Un cuadro con un monte y un sol.
    Image,
    /// Una caja (comprimidos, paquetes).
    Archive,
    /// La rama de git.
    Git,
    /// Una rueda dentada (configuración).
    Gear,
    /// Un candado (los .lock).
    Lock,
    /// Una nota musical / un triángulo de reproducir (audio y vídeo).
    Media,
    /// La terminal: `>_`.
    Shell,
}

/// Qué icono y de qué color lleva un fichero, por su nombre.
fn kind(name: &str) -> (Glyph, Color32) {
    let lower = name.to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    use Glyph::*;
    // Por el nombre entero.
    match lower.as_str() {
        "makefile" | "gnumakefile" | "cmakelists.txt" | "justfile" | "meson.build" => return (Gear, rgb(0x6d8086)),
        "dockerfile" | "containerfile" | "compose.yaml" | "docker-compose.yml" | "docker-compose.yaml" => return (Badge("D"), rgb(0x2496ed)),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => return (Git, rgb(0xf05032)),
        "license" | "licence" | "copying" | "license.md" | "license.txt" => return (Page, rgb(0xd4a72c)),
        "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | "poetry.lock" | "uv.lock" | "flake.lock" => return (Lock, rgb(0x8a8f98)),
        "cargo.toml" => return (Badge("rs"), rgb(0xdea584)),
        "package.json" => return (Badge("{}"), rgb(0x8bc34a)),
        "pkgbuild" => return (Badge("A"), rgb(0x1793d1)),
        _ => {}
    }
    if lower.starts_with("readme") {
        return (Page, rgb(0x42a5f5));
    }
    if lower.starts_with(".env") {
        return (Gear, rgb(0xd4a72c));
    }
    match ext {
        "c" => (Badge("C"), rgb(0x5c8dd6)),
        "h" | "hh" | "hpp" | "hxx" | "inl" => (Badge("h"), rgb(0xa074c4)),
        "cpp" | "cc" | "cxx" | "c++" => (Badge("C+"), rgb(0xf34b7d)),
        "rs" => (Badge("rs"), rgb(0xdea584)),
        "py" | "pyi" | "pyw" => (Badge("py"), rgb(0x3776ab)),
        "ipynb" => (Badge("nb"), rgb(0xf37626)),
        "js" | "mjs" | "cjs" => (Badge("JS"), rgb(0xd8b80f)),
        "jsx" => (Badge("JX"), rgb(0x61dafb)),
        "ts" | "mts" | "cts" => (Badge("TS"), rgb(0x3178c6)),
        "tsx" => (Badge("TX"), rgb(0x3178c6)),
        "go" => (Badge("go"), rgb(0x00add8)),
        "java" => (Badge("J"), rgb(0xb07219)),
        "kt" | "kts" => (Badge("K"), rgb(0xa97bff)),
        "cs" => (Badge("C#"), rgb(0x178600)),
        "adb" | "ads" | "ada" | "gpr" => (Badge("A"), rgb(0x02a8ef)),
        "f" | "f90" | "f95" | "f03" | "f08" | "for" => (Badge("F"), rgb(0x734f96)),
        "zig" => (Badge("Z"), rgb(0xf7a41d)),
        "swift" => (Badge("S"), rgb(0xf05138)),
        "rb" => (Badge("rb"), rgb(0xcc342d)),
        "php" => (Badge("php"), rgb(0x777bb4)),
        "lua" => (Badge("lua"), rgb(0x000080)),
        "pl" | "pm" => (Badge("pl"), rgb(0x39457e)),
        "r" => (Badge("R"), rgb(0x198ce7)),
        "jl" => (Badge("jl"), rgb(0x9558b2)),
        "hs" => (Badge("hs"), rgb(0x5e5086)),
        "ex" | "exs" => (Badge("ex"), rgb(0x6e4a7e)),
        "erl" => (Badge("er"), rgb(0xb83998)),
        "scala" => (Badge("sc"), rgb(0xc22d40)),
        "dart" => (Badge("D"), rgb(0x00b4ab)),
        "vue" => (Badge("V"), rgb(0x41b883)),
        "svelte" => (Badge("S"), rgb(0xff3e00)),
        "nix" => (Badge("nix"), rgb(0x7e7eff)),
        "sql" => (Badge("sql"), rgb(0xe38c00)),
        "vhd" | "vhdl" | "v" | "sv" => (Badge("hdl"), rgb(0x8e8e3a)),
        "asm" | "s" => (Badge("asm"), rgb(0x6e4c13)),
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => (Shell, rgb(0x89e051)),
        "html" | "htm" | "xhtml" => (Badge("<>"), rgb(0xe34c26)),
        "css" => (Badge("#"), rgb(0x563d7c)),
        "scss" | "sass" | "less" => (Badge("#"), rgb(0xc6538c)),
        "json" | "jsonc" | "json5" => (Badge("{}"), rgb(0xcbcb41)),
        "xml" | "svg" | "xsl" | "plist" => (Badge("<>"), rgb(0xe37933)),
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "properties" | "desktop" | "editorconfig" => (Gear, rgb(0x8a8f98)),
        "md" | "markdown" | "mdown" | "mkd" | "rst" | "adoc" => (Badge("M"), rgb(0x42a5f5)),
        "tex" | "bib" | "sty" | "cls" => (Badge("TeX"), rgb(0x3d6117)),
        "pdf" => (Page, rgb(0xe5252a)),
        "doc" | "dot" | "docx" | "docm" | "dotx" | "dotm" | "odt" | "ott" | "fodt" | "rtf" => (Badge("W"), rgb(0x2b579a)),
        "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" => (Badge("X"), rgb(0x21a366)),
        "csv" | "tsv" => (Page, rgb(0x21a366)),
        "ppt" | "pptx" | "odp" => (Page, rgb(0xd24726)),
        "txt" | "log" | "out" => (Page, rgb(0x8a8f98)),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "avif" | "heic" | "xcf" | "psd" => (Image, rgb(0x26a69a)),
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "opus" | "mp4" | "mkv" | "webm" | "mov" | "avi" => (Media, rgb(0xab47bc)),
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "7z" | "rar" | "deb" | "rpm" | "jar" | "whl" => (Archive, rgb(0xaf8b5a)),
        "lock" => (Lock, rgb(0x8a8f98)),
        "ttf" | "otf" | "woff" | "woff2" => (Badge("Aa"), rgb(0xe53935)),
        "o" | "a" | "so" | "dll" | "exe" | "bin" | "elf" | "wasm" | "class" | "pyc" => (Gear, rgb(0x6d6d6d)),
        _ => (Page, rgb(0x8a8f98)),
    }
}

/// El icono de una fila del explorador, en `rect` (cuadrado, unos 15 px).
pub fn draw(p: &Painter, rect: Rect, name: &str, dir: bool, open: bool, t: &Theme) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let at = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);
    if dir {
        // La carpeta: una pestaña arriba a la izquierda y el cuerpo.
        let col = if name.starts_with('.') { mix(t.accent, t.muted, 0.6) } else { mix(t.accent, t.warn, 0.35) };
        let back = Rect::from_min_max(at(-0.95, -0.55), at(0.95, 0.75));
        let tab = Rect::from_min_max(at(-0.95, -0.78), at(-0.1, -0.4));
        p.rect_filled(tab, 1.5, mix(col, t.bg, 0.25));
        if open {
            p.rect_filled(back, 1.5, mix(col, t.bg, 0.35));
            // La tapa, abierta e inclinada hacia delante.
            let lid = vec![at(-0.7, -0.15), at(1.0, -0.15), at(0.75, 0.75), at(-0.95, 0.75)];
            p.add(Shape::convex_polygon(lid, col, Stroke::NONE));
        } else {
            p.rect_filled(back, 1.5, col);
        }
        return;
    }
    let (glyph, col) = kind(name);
    // En los temas claros, un poco más oscuro para que se lea.
    let col = if t.light { mix(col, Color32::BLACK, 0.12) } else { col };
    let s = Stroke::new(1.3, col);
    match glyph {
        Glyph::Badge(text) => {
            let n = text.chars().count();
            let w = if n >= 3 { 1.0 } else { 0.85 };
            let b = Rect::from_min_max(at(-w, -0.8), at(w, 0.8));
            p.rect_filled(b, 2.5, col);
            let fs = r * if n >= 3 {
                0.95
            } else if n == 2 {
                1.15
            } else {
                1.4
            };
            let ink = if luma(col) > 150.0 { rgb(0x1b1b1b) } else { Color32::WHITE };
            p.text(c + vec2(0.0, 0.5), Align2::CENTER_CENTER, text, crate::widgets::ui_bold(fs), ink);
        }
        Glyph::Page => {
            let pts = vec![at(-0.65, -0.9), at(0.25, -0.9), at(0.7, -0.45), at(0.7, 0.9), at(-0.65, 0.9)];
            p.add(Shape::closed_line(pts, s));
            p.line(vec![at(0.25, -0.9), at(0.25, -0.45), at(0.7, -0.45)], s);
            for y in [-0.1, 0.25, 0.6] {
                p.line_segment([at(-0.35, y), at(0.4, y)], Stroke::new(1.0, col));
            }
        }
        Glyph::Image => {
            let b = Rect::from_min_max(at(-0.9, -0.75), at(0.9, 0.75));
            p.rect_stroke(b, 2.0, s, StrokeKind::Inside);
            p.add(Shape::convex_polygon(vec![at(-0.75, 0.6), at(-0.2, -0.05), at(0.25, 0.6)], col, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(0.05, 0.6), at(0.4, 0.15), at(0.75, 0.6)], col, Stroke::NONE));
            p.circle_filled(at(0.4, -0.35), r * 0.17, col);
        }
        Glyph::Archive => {
            let b = Rect::from_min_max(at(-0.8, -0.45), at(0.8, 0.85));
            p.rect_stroke(b, 1.5, s, StrokeKind::Inside);
            p.rect_filled(Rect::from_min_max(at(-0.9, -0.85), at(0.9, -0.45)), 1.5, col);
            p.line_segment([at(0.0, -0.45), at(0.0, 0.4)], Stroke::new(1.3, col));
        }
        Glyph::Git => {
            p.line_segment([at(-0.35, -0.75), at(-0.35, 0.75)], s);
            p.line(vec![at(0.4, -0.35), at(0.4, 0.0), at(-0.35, 0.45)], s);
            for (x, y) in [(-0.35, -0.75), (-0.35, 0.75), (0.4, -0.45)] {
                p.circle_filled(at(x, y), r * 0.22, col);
            }
        }
        Glyph::Gear => {
            for k in 0..6 {
                let a = k as f32 * std::f32::consts::PI / 3.0;
                p.line_segment([at(0.5 * a.cos(), 0.5 * a.sin()), at(0.9 * a.cos(), 0.9 * a.sin())], Stroke::new(2.2, col));
            }
            p.circle_stroke(c, r * 0.55, Stroke::new(1.6, col));
        }
        Glyph::Lock => {
            p.rect_filled(Rect::from_min_max(at(-0.7, -0.1), at(0.7, 0.85)), 2.0, col);
            let arc: Vec<_> = (0..=10)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                    at(0.42 * a.cos(), -0.1 + 0.6 * a.sin())
                })
                .collect();
            p.line(arc, s);
        }
        Glyph::Media => {
            p.add(Shape::convex_polygon(vec![at(-0.5, -0.75), at(0.8, 0.0), at(-0.5, 0.75)], col, Stroke::NONE));
        }
        Glyph::Shell => {
            let b = Rect::from_min_max(at(-0.95, -0.8), at(0.95, 0.8));
            p.rect_stroke(b, 2.0, s, StrokeKind::Inside);
            p.line(vec![at(-0.6, -0.35), at(-0.2, 0.0), at(-0.6, 0.35)], s);
            p.line_segment([at(0.0, 0.4), at(0.55, 0.4)], s);
        }
    }
}

fn luma(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

#[cfg(test)]
mod tests {
    #[test]
    fn tipos() {
        assert!(matches!(super::kind("main.rs").0, super::Glyph::Badge("rs")));
        assert!(matches!(super::kind("Makefile").0, super::Glyph::Gear));
        assert!(matches!(super::kind("foto.JPG").0, super::Glyph::Image));
        assert!(matches!(super::kind(".gitignore").0, super::Glyph::Git));
        assert!(matches!(super::kind("informe.pdf").0, super::Glyph::Page));
    }
}
