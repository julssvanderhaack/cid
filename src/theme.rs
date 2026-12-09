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
    /// El color de los botones «Windows clásico» de la ventana (sin él, el acento).
    pub classic: Option<Color32>,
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
        classic: None,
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
        classic: None,
    }
}

/// Los temas de SkyTermX (core/theme.c), en su orden: los de su
/// especificación, los dos de Indra y CWP con todos sus tokens, y detrás los
/// que salen de una paleta de terminal (Cobalt2 y los de Omarchy).
pub fn builtin() -> Vec<Theme> {
    let mut v = vec![
        tokens(
            "Tokyo Night",
            false,
            [0x16161e, 0x1a1b26, 0x24283b, 0x3b4261, 0xc0caf5, 0x9aa5ce, 0x7aa2f7, 0x73daca, 0xff9e64, 0x9ece6a, 0xe0af68, 0xf7768e, 0x7aa2f7, 0x16161e],
            Some([0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6, 0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5]),
        ),
        tokens(
            "Catppuccin Mocha",
            false,
            [0x11111b, 0x1e1e2e, 0x313244, 0x45475a, 0xcdd6f4, 0xa6adc8, 0xcba6f7, 0x94e2d5, 0xfab387, 0xa6e3a1, 0xf9e2af, 0xf38ba8, 0x89b4fa, 0x11111b],
            None,
        ),
        tokens(
            "Gruvbox",
            false,
            [0x1d2021, 0x282828, 0x3c3836, 0x504945, 0xebdbb2, 0xbdae93, 0xfabd2f, 0x8ec07c, 0xfe8019, 0xb8bb26, 0xfabd2f, 0xfb4934, 0x83a598, 0x1d2021],
            None,
        ),
        tokens(
            "Nord",
            false,
            [0x242933, 0x2e3440, 0x3b4252, 0x4c566a, 0xeceff4, 0xc0c8d6, 0x88c0d0, 0x8fbcbb, 0xd08770, 0xa3be8c, 0xebcb8b, 0xbf616a, 0x81a1c1, 0x242933],
            None,
        ),
        tokens(
            "Everforest",
            false,
            [0x232a2e, 0x2d353b, 0x3d484d, 0x4f5b58, 0xd3c6aa, 0xa7b0a5, 0xa7c080, 0x83c092, 0xe69875, 0xa7c080, 0xdbbc7f, 0xe67e80, 0x7fbbb3, 0x232a2e],
            None,
        ),
        tokens(
            "Matte Black",
            false,
            [0x0a0a0a, 0x121212, 0x1e1e1e, 0x333333, 0xeaeaea, 0xa0a0a0, 0xd6d6d6, 0x8fb8a8, 0xe0a043, 0x8fbf7f, 0xe0b050, 0xe06c6c, 0x8fa8c8, 0x0a0a0a],
            None,
        ),
        tokens(
            "Catppuccin Latte",
            true,
            [0xdce0e8, 0xeff1f5, 0xe6e9ef, 0xbcc0cc, 0x4c4f69, 0x5c5f77, 0x8839ef, 0x137a7f, 0xc94f0a, 0x2f7d1f, 0xa86a10, 0xd20f39, 0x1e66f5, 0xeff1f5],
            None,
        ),
        // Los de la marca de Indra: el petróleo de su texto y su logo sobre
        // blanco y gris cálido; y el oscuro, con las terminales en el petróleo más hondo.
        tokens(
            "Indra Claro",
            true,
            [0xe3e2da, 0xffffff, 0xf1f0eb, 0xcfcdc3, 0x00475d, 0x6e7073, 0x6b6959, 0x00798c, 0xb5602a, 0x2e7d32, 0x9a6700, 0xb3261e, 0x00639a, 0xffffff],
            Some([0x00475d, 0xb3261e, 0x2e7d32, 0x9a6700, 0x00639a, 0x7b3f8c, 0x00798c, 0x8a877a, 0x6e7073, 0xd13438, 0x3d8b40, 0xb7791f, 0x0078b4, 0x9154a3, 0x00899e, 0x6b6959]),
        ),
        tokens(
            "Indra Oscuro",
            false,
            [0x00242f, 0x00161e, 0x073140, 0x164756, 0xe3e2da, 0x93a5a9, 0xb3b09b, 0x5fc9d3, 0xf4a261, 0x8bc48a, 0xe9c46a, 0xf07167, 0x6cb4ee, 0x00161e],
            Some([0x073140, 0xf07167, 0x8bc48a, 0xe9c46a, 0x6cb4ee, 0xc39bd3, 0x5fc9d3, 0xc9c7bd, 0x5f7f88, 0xff8a80, 0xa8d5a2, 0xf4d58d, 0x90caf9, 0xd7b4e2, 0x8edce3, 0xf2f1ec]),
        ),
        // CWP: una posición de control de tráfico aéreo; los botones de
        // «Windows clásico», en el gris claro de las ventanas de Windows.
        Theme {
            classic: Some(rgb(0xc0c0c0)),
            ..tokens(
                "CWP",
                false,
                [0x222222, 0x181a1c, 0x2c3134, 0x3a4549, 0x8ab0b9, 0x5e7f87, 0x45e6f0, 0x3dc0ca, 0xe3ea2c, 0x1db31d, 0xff9a1a, 0xdc2222, 0x3a7ee6, 0x181a1c],
                Some([0x2c3134, 0xdc2222, 0x1db31d, 0xe3ea2c, 0x3a7ee6, 0xc58af0, 0x3dc0ca, 0x8ab0b9, 0x5e7f87, 0xff4a4a, 0x3ee03e, 0xf2f81b, 0x6aa2ff, 0xdcaaff, 0x45e6f0, 0xf2f4f4]),
            )
        },
    ];
    v.extend(SEEDS.iter().map(|&(name, light, bg, fg, accent, ansi)| seed(name, light, bg, fg, accent, ansi)));
    v
}

/// Las paletas de terminal de SkyTermX (nombre, si es claro, fondo, texto,
/// acento y los 16 ANSI); de dónde viene cada una, en su core/theme.c.
#[rustfmt::skip]
const SEEDS: &[(&str, bool, u32, u32, u32, [u32; 16])] = &[
    ("Amber Console", false, 0x100600, 0xff6b08, 0xffa86d,
     [0x1b0c02, 0xff3b1f, 0xa8c44a, 0xffc23d, 0x6f9fd8, 0xe070a0, 0x5fc4b0, 0xffa86d, 0xdd5800, 0xff6a4d, 0xc4dc6a, 0xffd876, 0x9dbde6, 0xf09cc0, 0x8edccb, 0xffa86d]),
    ("Amberbyte", false, 0x1b1112, 0xf2e8e8, 0xe87f7f,
     [0x1a0e0e, 0xd9585a, 0x9fbf7f, 0xe6b36e, 0x8a9fd9, 0xd17fb5, 0x7fbfbf, 0xf2e8e8, 0x7a5f5f, 0xe87f7f, 0xb8d49a, 0xf2c98e, 0xa9b9ea, 0xe3a0cc, 0x9fd6d4, 0xfff1f1]),
    ("Beirut", false, 0x171118, 0xf0e5d3, 0xe8a63f,
     [0x3e3141, 0xd9744e, 0xa3af62, 0xe8a63f, 0x92a0b9, 0xcd87a2, 0x88ada2, 0xcbbfab, 0x6d6478, 0xe88a63, 0xb5c077, 0xf2b855, 0xa5b3ca, 0xdc9bb4, 0x9cbfb4, 0xfff8ea]),
    ("Cobalt2", false, 0x193549, 0xffffff, 0xffc600,
     [0x000000, 0xff628c, 0x3ad900, 0xffc600, 0x0088ff, 0xfb94ff, 0x80fcff, 0xffffff, 0x0050a4, 0xff628c, 0x3ad900, 0xffc600, 0x0088ff, 0xfb94ff, 0x80fcff, 0xffffff]),
    ("Commit", false, 0x0b0f14, 0x7cffb2, 0x5af78e,
     [0x1b2635, 0xff5c57, 0x5af78e, 0xf3f99d, 0x57c7ff, 0xff6ac1, 0x9aedfe, 0xa9ffcd, 0x5c739b, 0xff8a85, 0x8dffb4, 0xfaffc8, 0x8fdbff, 0xff9bd6, 0xc4f5ff, 0xf1f1f0]),
    ("dotrb", false, 0x121212, 0xf5f5f5, 0xb14242,
     [0x121212, 0xd65a4a, 0x8fae6a, 0xf0be66, 0x5a7fb0, 0xb07aa1, 0x5fa8a8, 0xd5d5d5, 0x949494, 0xe07a6a, 0xa8c486, 0xf0be66, 0x7899c4, 0xc896b9, 0x82c0c0, 0xd5d5d5]),
    ("Ethereal", false, 0x060b1e, 0xffcead, 0x7d82d9,
     [0x3c486d, 0xed5b5a, 0x92a593, 0xe9bb4f, 0x7d82d9, 0xc89dc1, 0xa3bfd1, 0xf99957, 0x6d7db6, 0xfaaaa9, 0xc4cfc4, 0xf7dc9c, 0xc2c4f0, 0xead7e7, 0xdfeaf0, 0xffcead]),
    ("Flexoki Light", true, 0xfffcf0, 0x100f0f, 0x205ea6,
     [0xdad8ce, 0xd14d41, 0x879a39, 0xd0a215, 0x205ea6, 0xce5d97, 0x3aa99f, 0xb7b5ac, 0x100f0f, 0xd14d41, 0x879a39, 0xd0a215, 0x4385be, 0xce5d97, 0x3aa99f, 0xcecdc3]),
    ("Hackerman", false, 0x0b0c16, 0xddf7ff, 0x82fb9c,
     [0x3e4058, 0xff5c7a, 0x4fe88f, 0xe8e26a, 0x829dd4, 0xc78bf2, 0x7cf8f7, 0x85e1fb, 0x6a6e95, 0xff8599, 0x9cf7c2, 0xf2ee9c, 0xc4d2ed, 0xdbb3fa, 0xd1fffe, 0xddf7ff]),
    ("Harbor", true, 0xdfe4c4, 0x1c2d28, 0x5e81ac,
     [0xdfe4c4, 0xb14752, 0x556753, 0xdc8164, 0x4c6c94, 0x8a5b81, 0x3d727d, 0x384f54, 0x7d8794, 0xb14752, 0x556753, 0xdc8164, 0x4c6c94, 0x8a5b81, 0x3d727d, 0x1c2d28]),
    ("Ingolstadt 1792", false, 0x1c1226, 0xcbbfe8, 0xa78bfa,
     [0x1c1226, 0xff6b7f, 0xa0dc7e, 0xf0b45e, 0x86a6f6, 0xc39cf2, 0x76d0ec, 0xcbbfe8, 0x584a7c, 0xff8b9b, 0xbcef9c, 0xffc97a, 0xa3bcff, 0xd6b6ff, 0x9be4f7, 0xebe4fa]),
    ("Kanagawa", false, 0x1f1f28, 0xdcd7ba, 0x7e9cd8,
     [0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093, 0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba]),
    ("Living Ink", true, 0xeee8da, 0x161715, 0xb43e32,
     [0xd3c9b8, 0xb43e32, 0x5f7d54, 0xa67d24, 0x526f8b, 0x7f5a75, 0x4e807a, 0x3d3e39, 0x77766f, 0xcb5548, 0x76936b, 0xbb9137, 0x6a87a2, 0x96708b, 0x669892, 0x050605]),
    ("Lumon", false, 0x16242d, 0xd6e2ee, 0x8bc9eb,
     [0x1b2d40, 0xd9707a, 0x7fc4a0, 0xd9c27a, 0x6fb8e3, 0xa99be0, 0x6fd0d6, 0xd6e2ee, 0x304860, 0xe8939b, 0xa3d9bc, 0xe8d6a0, 0x9ccfee, 0xc4b9ee, 0xa0e2e6, 0xffffff]),
    ("Miasma", false, 0x222222, 0xc2c2b0, 0x78824b,
     [0x000000, 0xa65d4b, 0x5f875f, 0xc9a554, 0x6f8794, 0xa06a7e, 0x7a9a86, 0xd7c483, 0x666666, 0xbf7360, 0x76a076, 0xd7b96a, 0x8aa0ab, 0xb8879a, 0x95b3a0, 0xd7c483]),
    ("Munch Solen Light", true, 0xf7eed7, 0x1a1e32, 0xc44838,
     [0xf7eed7, 0xb84838, 0x5e7241, 0x7a6e3a, 0x4f5a72, 0x795669, 0x5e6778, 0x1a1e32, 0x7c6c5b, 0xc44838, 0x6a8144, 0x94843c, 0x6a7a92, 0x795669, 0x6f798a, 0x0e101c]),
    ("Neon Dusk", false, 0x16122a, 0xcfc7e8, 0xe85faf,
     [0x38265c, 0xf2596c, 0x4be09a, 0xeec06a, 0x7b8ff2, 0xc77df5, 0x5cc8f5, 0xb3a9d2, 0x7c719c, 0xff7c88, 0x7df0bd, 0xffd894, 0x9dabff, 0xdca5ff, 0x8adcf7, 0xf0eaff]),
    ("Osaka Jade", false, 0x111c18, 0xc1c497, 0x509475,
     [0x23372b, 0xff5345, 0x549e6a, 0xc9a43a, 0x5b8fb5, 0xd2689c, 0x2dd5b7, 0xf6f5dd, 0x53685b, 0xdb9f9c, 0x63b07a, 0xe5c736, 0x8cb4d6, 0xe08ab4, 0x8cd3cb, 0x9eebb3]),
    ("Reds Not Dead", false, 0x000000, 0xf60101, 0xf60101,
     [0x4d0000, 0xf60101, 0x8fce5c, 0xffb02e, 0x6f8dff, 0xff4fa3, 0x45cfd6, 0xf60101, 0x800000, 0xff4a3d, 0xb0e08a, 0xffcb66, 0x9db2ff, 0xff85c0, 0x86e3e8, 0xffffff]),
    ("Retro 82", false, 0x05182e, 0xf6dcac, 0xfaa968,
     [0x303442, 0xf85525, 0x7fb069, 0xe8b04a, 0x5d8fd6, 0xc76a9e, 0x2aa1ad, 0xa7c9c6, 0x134e5a, 0xff7a50, 0x9cc786, 0xf6cc72, 0x85abe6, 0xdb8fb8, 0x8cbfb8, 0xf6dcac]),
    ("Ristretto", false, 0x2c2525, 0xe6d9db, 0xf38d70,
     [0x72696a, 0xfd6883, 0xadda78, 0xf9cc6c, 0xf38d70, 0xa8a9eb, 0x85dacc, 0xe6d9db, 0x948a8b, 0xff8297, 0xc8e292, 0xfcd675, 0xf8a788, 0xbebffd, 0x9bf1e1, 0xf1e5e7]),
    ("Roadster", false, 0x121214, 0xf4f1ec, 0xd4b56e,
     [0x3a2428, 0xff3340, 0x7dbe8a, 0xe7c48a, 0x7f97b8, 0xd08aa0, 0x8ec8c6, 0xe4e0da, 0x9c9894, 0xff5a63, 0x9ad4a4, 0xf3d7a4, 0xa3b8d4, 0xe4b0c0, 0xb4e4e2, 0xfbfbfb]),
    ("Rosé Pine Dawn", true, 0xfaf4ed, 0x575279, 0x56949f,
     [0xf2e9e1, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279, 0x9893a5, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279]),
    ("Sadame", false, 0x181a2f, 0xe6dac6, 0xe8798f,
     [0x2f3263, 0xe5566f, 0xa8c48c, 0xeab56c, 0x8496ec, 0xd683d6, 0x7fc0c8, 0xefe4d1, 0x8e89ad, 0xf27a8d, 0xc0dba5, 0xf6d08f, 0xa6b4f6, 0xeaa3e6, 0xa2d8de, 0xfbefdc]),
    ("TempleOS", true, 0xffffff, 0x0000aa, 0x0000aa,
     [0xe4e4e4, 0xaa0000, 0x00aa00, 0xaa5500, 0x0000aa, 0xaa00aa, 0x00aaaa, 0x000000, 0x555555, 0xff5555, 0x55ff55, 0xffff55, 0x5555ff, 0xff55ff, 0x55ffff, 0x000000]),
    ("Vantablack", false, 0x000000, 0xffffff, 0x8d8d8d,
     [0x404040, 0xd07a7a, 0x8cc08c, 0xd0bf7a, 0x7f9bd0, 0xc28ac2, 0x7fc0c0, 0xececec, 0x5c5c5c, 0xe09a9a, 0xaad4aa, 0xe0d49a, 0xa0b6e0, 0xd6a8d6, 0xa0d6d6, 0xffffff]),
    ("White", true, 0xffffff, 0x000000, 0x6e6e6e,
     [0xc0c0c0, 0xa03434, 0x2f7a34, 0x8a6512, 0x2f55a0, 0x86358a, 0x1f7878, 0x000000, 0xc0c0c0, 0xb84a4a, 0x418f46, 0xa07a20, 0x456bb5, 0x9c4aa0, 0x318d8d, 0x000000]),
];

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
            classic: None,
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
    if let Some(h) = crate::sys::home() {
        dirs.push(h.join(".config/omarchy/themes"));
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
    let by = |n: &str| all.iter().find(|t| t.name.eq_ignore_ascii_case(n)).cloned();
    by(name).or_else(|| by("CWP")).unwrap_or_else(|| all[0].clone())
}
