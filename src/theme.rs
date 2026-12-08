//! Los temas: los mismos tokens de color que SkyTermX (core/theme.c), de los
//! que salen la interfaz, el coloreado de sintaxis y los colores ANSI de la
//! terminal.

use egui::Color32;

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: &'static str,
    pub light: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub ssh: Color32,
    pub vnc: Color32,
    pub green: Color32,
    pub warn: Color32,
    pub red: Color32,
    pub blue: Color32,
    pub on_accent: Color32,
    pub ansi: [Color32; 16],
}

impl Theme {
    /// Los colores de las pestañas, sacados de la paleta del tema: cian para
    /// el código, amarillo para las cabeceras y magenta para los documentos
    /// (PDF, HTML, Markdown y notas).
    pub fn tab_colors(&self) -> [Color32; 3] {
        let pick = |normal: usize, bright: usize| if self.light { self.ansi[normal] } else { self.ansi[bright] };
        [pick(6, 14), pick(3, 11), pick(5, 13)]
    }

    /// Los de las pestañas con los que haya elegido el usuario («#rrggbb») encima.
    pub fn tab_colors_with(&self, custom: &[String; 3]) -> [Color32; 3] {
        let mut c = self.tab_colors();
        for (k, hex) in custom.iter().enumerate() {
            if let Some(v) = parse_hex(hex) {
                c[k] = v;
            }
        }
        c
    }
}

/// «#rrggbb» (o «rrggbb») a color.
pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok().map(rgb)
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Negro o blanco, lo que mejor se lea encima de ese color.
pub fn ink_on(c: Color32) -> Color32 {
    let l = 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
    if l > 150.0 {
        rgb(0x14181a)
    } else {
        Color32::WHITE
    }
}


pub fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// from + (to - from) * amount, por canal.
pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let ch = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount + 0.5) as u8;
    Color32::from_rgb(ch(from.r(), to.r()), ch(from.g(), to.g()), ch(from.b(), to.b()))
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0) as u8)
}

/// Token order: bg surface raised border fg muted accent ssh vnc green warn red blue onAccent.
fn tokens(name: &'static str, light: bool, t: [u32; 14], ansi: Option<[u32; 16]>) -> Theme {
    let c = t.map(rgb);
    let mut th = Theme {
        name,
        light,
        bg: c[0],
        surface: c[1],
        raised: c[2],
        border: c[3],
        fg: c[4],
        muted: c[5],
        accent: c[6],
        ssh: c[7],
        vnc: c[8],
        green: c[9],
        warn: c[10],
        red: c[11],
        blue: c[12],
        on_accent: c[13],
        ansi: [Color32::BLACK; 16],
    };
    th.ansi = match ansi {
        Some(a) => a.map(rgb),
        // Sin paleta propia: sale de sus tokens (sky_theme_derive_ansi).
        None => [
            if light { th.fg } else { th.raised },
            th.red,
            th.green,
            th.warn,
            th.blue,
            th.accent,
            th.ssh,
            if light { th.raised } else { th.muted },
            th.border,
            th.red,
            th.green,
            th.warn,
            th.blue,
            th.accent,
            th.ssh,
            if light { th.surface } else { th.fg },
        ],
    };
    th
}

/// Un tema a partir de una paleta de terminal (seed_theme de SkyTermX).
fn seed(name: &'static str, light: bool, background: u32, foreground: u32, accent: u32, ansi: [u32; 16]) -> Theme {
    let (bgc, fgc) = (rgb(background), rgb(foreground));
    let a = ansi.map(rgb);
    Theme {
        name,
        light,
        surface: bgc,
        bg: mix(bgc, Color32::BLACK, if light { 0.06 } else { 0.30 }),
        raised: mix(bgc, fgc, 0.08),
        border: mix(bgc, fgc, 0.22),
        fg: fgc,
        muted: mix(fgc, bgc, 0.38),
        accent: rgb(accent),
        ssh: a[6],
        vnc: mix(a[1], a[3], 0.5),
        green: a[2],
        warn: a[3],
        red: a[1],
        blue: a[4],
        on_accent: bgc,
        ansi: a,
    }
}

pub fn builtin() -> Vec<Theme> {
    vec![
        tokens(
            "CWP",
            false,
            [
                0x222222, 0x181a1c, 0x2c3134, 0x3a4549, 0x8ab0b9, 0x5e7f87, 0x45e6f0, 0x3dc0ca, 0xe3ea2c, 0x1db31d,
                0xff9a1a, 0xdc2222, 0x3a7ee6, 0x181a1c,
            ],
            Some([
                0x2c3134, 0xdc2222, 0x1db31d, 0xe3ea2c, 0x3a7ee6, 0xc58af0, 0x3dc0ca, 0x8ab0b9, 0x5e7f87, 0xff4a4a,
                0x3ee03e, 0xf2f81b, 0x6aa2ff, 0xdcaaff, 0x45e6f0, 0xf2f4f4,
            ]),
        ),
        seed(
            "Roadster",
            false,
            0x121214,
            0xf4f1ec,
            0xd4b56e,
            [
                0x3a2428, 0xff3340, 0x7dbe8a, 0xe7c48a, 0x7f97b8, 0xd08aa0, 0x8ec8c6, 0xe4e0da, 0x9c9894, 0xff5a63,
                0x9ad4a4, 0xf3d7a4, 0xa3b8d4, 0xe4b0c0, 0xb4e4e2, 0xfbfbfb,
            ],
        ),
        tokens(
            "Catppuccin Latte",
            true,
            [
                0xdce0e8, 0xeff1f5, 0xe6e9ef, 0xbcc0cc, 0x4c4f69, 0x5c5f77, 0x8839ef, 0x137a7f, 0xc94f0a, 0x2f7d1f,
                0xa86a10, 0xd20f39, 0x1e66f5, 0xeff1f5,
            ],
            None,
        ),
    ]
}

/// «#7aa2f7» → color.
fn hex(v: Option<&toml::Value>) -> Option<Color32> {
    let s = v?.as_str()?.trim().trim_start_matches('#');
    let n = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some(rgb(n))
}

/// «tokyo-night» → «Tokyo Night».
fn pretty(dir: &str) -> String {
    dir.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Un tema de Omarchy, por su colors.toml (o, si no tiene, su alacritty.toml).
fn omarchy_theme(dir: &std::path::Path) -> Option<Theme> {
    let name: &'static str = Box::leak(pretty(&dir.file_name()?.to_string_lossy()).into_boxed_str());
    let light_file = dir.join("light.mode").exists();
    if let Some(v) = std::fs::read_to_string(dir.join("colors.toml")).ok().and_then(|t| t.parse::<toml::Table>().ok()) {
        let g = |k: &str| hex(v.get(k));
        let bgc = g("background")?;
        let fgc = g("foreground")?;
        let light = light_file || v.get("mode").and_then(|m| m.as_str()) == Some("light");
        let red = g("red").unwrap_or(rgb(0xdc2222));
        let green = g("green").unwrap_or(rgb(0x1db31d));
        let yellow = g("yellow").unwrap_or(rgb(0xe3ea2c));
        let blue = g("blue").unwrap_or(rgb(0x3a7ee6));
        let magenta = g("magenta").unwrap_or(blue);
        let cyan = g("cyan").unwrap_or(blue);
        let br = |k: &str, d: Color32| g(k).unwrap_or(d);
        let raised = g("lighter_background").unwrap_or(mix(bgc, fgc, 0.08));
        let ansi = [
            if light { fgc } else { raised },
            red,
            green,
            yellow,
            blue,
            magenta,
            cyan,
            br("light_foreground", fgc),
            br("dark_foreground", mix(fgc, bgc, 0.4)),
            br("bright_red", red),
            br("bright_green", green),
            br("bright_yellow", yellow),
            br("bright_blue", blue),
            br("bright_magenta", magenta),
            br("bright_cyan", cyan),
            br("bright_foreground", fgc),
        ];
        return Some(Theme {
            name,
            light,
            surface: bgc,
            bg: g("dark_background").unwrap_or(mix(bgc, Color32::BLACK, if light { 0.06 } else { 0.30 })),
            raised,
            border: mix(bgc, fgc, 0.22),
            fg: fgc,
            muted: g("dark_foreground").unwrap_or(mix(fgc, bgc, 0.38)),
            accent: g("accent").unwrap_or(blue),
            ssh: cyan,
            vnc: g("orange").unwrap_or(mix(red, yellow, 0.5)),
            green,
            warn: g("orange").unwrap_or(yellow),
            red,
            blue,
            on_accent: bgc,
            ansi,
        });
    }
    // Solo alacritty.toml: su paleta de terminal.
    let v = std::fs::read_to_string(dir.join("alacritty.toml")).ok()?.parse::<toml::Table>().ok()?;
    let c = v.get("colors")?;
    let bgc = hex(c.get("primary")?.get("background"))?;
    let fgc = hex(c.get("primary")?.get("foreground"))?;
    let names = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
    let mut ansi = [Color32::BLACK; 16];
    for (k, part) in ["normal", "bright"].iter().enumerate() {
        for (i, n) in names.iter().enumerate() {
            ansi[k * 8 + i] = hex(c.get(part).and_then(|p| p.get(n))).unwrap_or(if i == 7 { fgc } else { bgc });
        }
    }
    let light = light_file || bgc.r() as u32 + bgc.g() as u32 + bgc.b() as u32 > 384;
    let accent = hex(c.get("cursor").and_then(|p| p.get("cursor"))).unwrap_or(ansi[4]);
    let to_u = |c: Color32| ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | c.b() as u32;
    Some(seed(name, light, to_u(bgc), to_u(fgc), to_u(accent), ansi.map(to_u)))
}

/// Los temas de Omarchy: los del usuario (~/.config/omarchy/themes) y los del
/// sistema (/usr/share/omarchy/themes); si se llaman igual, gana el del usuario.
pub fn omarchy() -> Vec<Theme> {
    let mut dirs = Vec::new();
    if let Some(h) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(h).join(".config/omarchy/themes"));
    }
    dirs.push("/usr/share/omarchy/themes".into());
    dirs.push("/usr/local/share/omarchy/themes".into());
    let mut out: Vec<Theme> = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        entries.sort();
        for p in entries {
            if let Some(t) = omarchy_theme(&p) {
                if !out.iter().any(|o| o.name.eq_ignore_ascii_case(t.name)) {
                    out.push(t);
                }
            }
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// Los propios y, detrás, los de Omarchy (sin repetir los que ya hay).
pub fn all() -> Vec<Theme> {
    let mut v = builtin();
    for t in omarchy() {
        if !v.iter().any(|b| b.name.eq_ignore_ascii_case(t.name)) {
            v.push(t);
        }
    }
    v
}

pub fn find(name: &str) -> Theme {
    let all = all();
    all.iter().find(|t| t.name.eq_ignore_ascii_case(name)).cloned().unwrap_or_else(|| all[0].clone())
}
