//! Las tipografías: las que trae Cid (Ubuntu para la interfaz y JetBrains
//! Mono para el editor) y las instaladas en el sistema, que se buscan con
//! fontconfig (`fc-list`) y se eligen en Ajustes.

use egui::{FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::Command;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Family {
    pub name: String,
    pub mono: bool,
    regular: (PathBuf, u32),
    bold: Option<(PathBuf, u32)>,
    italic: Option<(PathBuf, u32)>,
}

/// Una cara de una familia, con las medidas de fontconfig (peso 80 la
/// normal y 200 la negrita; ancho 100 el normal).
struct Face {
    family: String,
    mono: bool,
    weight: f32,
    slant: f32,
    width: f32,
    file: PathBuf,
    index: u32,
}

/// Las caras instaladas, de `fc-list`.
#[cfg(not(windows))]
fn faces() -> Vec<Face> {
    let Ok(out) = Command::new("fc-list").args(["--format", "%{family[0]}\t%{weight}\t%{slant}\t%{spacing}\t%{index}\t%{width}\t%{file}\n"]).output() else {
        return vec![];
    };
    let mut v = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 || f[0].is_empty() {
            continue;
        }
        let file = PathBuf::from(f[6]);
        let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
            continue;
        }
        let num = |s: &str, d: f32| s.split(['[', ' ']).find_map(|x| x.parse::<f32>().ok()).unwrap_or(d);
        v.push(Face {
            family: f[0].to_string(),
            mono: num(f[3], 0.0) >= 100.0,
            weight: num(f[1], 80.0),
            slant: num(f[2], 0.0),
            width: num(f[5], 100.0),
            file,
            index: num(f[4], 0.0) as u32 & 0xffff,
        });
    }
    v
}

/// Las caras instaladas en Windows (no hay fontconfig): se leen las tablas
/// `name`, `OS/2` y `post` de cada fichero de las carpetas de tipografías,
/// las del sistema y las del usuario.
#[cfg(windows)]
fn faces() -> Vec<Face> {
    let mut dirs = Vec::new();
    if let Some(w) = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")) {
        dirs.push(PathBuf::from(w).join("Fonts"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(l).join(r"Microsoft\Windows\Fonts"));
    }
    let mut v = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let file = e.path();
            let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                v.extend(sfnt::scan(&file));
            }
        }
    }
    v
}

/// Lo justo del formato de las tipografías (TrueType / OpenType) para saber
/// de cada cara su familia, su peso, si es cursiva y si es monoespaciada,
/// sin leer el fichero entero.
#[cfg(windows)]
mod sfnt {
    use super::Face;
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    use std::path::Path;

    fn u16be(b: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
    }

    fn u32be(b: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
    }

    fn read_at(f: &mut File, at: u64, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    /// La familia: mejor la tipográfica (16, que junta todos los pesos) que
    /// la de siempre (1); en inglés si la hay.
    fn family(name: &[u8]) -> Option<String> {
        let count = u16be(name, 2)? as usize;
        let strings = u16be(name, 4)? as usize;
        let mut best: Option<(u32, String)> = None;
        for i in 0..count {
            let r = 6 + i * 12;
            let (platform, lang, id) = (u16be(name, r)?, u16be(name, r + 4)?, u16be(name, r + 6)?);
            if id != 1 && id != 16 {
                continue;
            }
            let (len, off) = (u16be(name, r + 8)? as usize, u16be(name, r + 10)? as usize);
            let Some(raw) = name.get(strings + off..strings + off + len) else { continue };
            let text = match platform {
                // Windows y Unicode: UTF-16; Macintosh: (casi) ASCII.
                0 | 3 => String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
                1 => raw.iter().map(|b| *b as char).collect(),
                _ => continue,
            };
            if text.trim().is_empty() {
                continue;
            }
            let score = if id == 16 { 100 } else { 0 } + if platform == 3 { 10 } else { 0 } + if lang == 0x409 || platform != 3 { 5 } else { 0 };
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, text.trim().to_string()));
            }
        }
        best.map(|b| b.1)
    }

    fn face(f: &mut File, at: u64, file: &Path, index: u32) -> Option<Face> {
        let head = read_at(f, at, 12)?;
        let tables = u16be(&head, 4)? as usize;
        let dir = read_at(f, at + 12, tables * 16)?;
        let table = |f: &mut File, tag: &[u8; 4], max: usize| -> Option<Vec<u8>> {
            let r = (0..tables).map(|i| i * 16).find(|r| &dir[*r..*r + 4] == tag)?;
            let (off, len) = (u32be(&dir, r + 8)? as u64, u32be(&dir, r + 12)? as usize);
            read_at(f, off, len.min(max))
        };
        let family = family(&table(f, b"name", 2_000_000)?)?;
        // Las ocultas y las verticales.
        if family.starts_with(['.', '@']) {
            return None;
        }
        let os2 = table(f, b"OS/2", 96).unwrap_or_default();
        let class = u16be(&os2, 4).unwrap_or(400) as f32;
        // El peso de OpenType (400, 700) en el de fontconfig (80, 200).
        let weight = match class as u32 {
            0..=150 => 0.0,
            151..=250 => 40.0,
            251..=350 => 50.0,
            351..=450 => 80.0,
            451..=550 => 100.0,
            551..=650 => 180.0,
            651..=750 => 200.0,
            751..=850 => 205.0,
            _ => 210.0,
        };
        let width = match u16be(&os2, 6).unwrap_or(5) {
            1 => 50.0,
            2 => 62.5,
            3 => 75.0,
            4 => 87.5,
            6 => 112.5,
            7 => 125.0,
            8 => 150.0,
            9 => 200.0,
            _ => 100.0,
        };
        let italic = u16be(&os2, 62).is_some_and(|s| s & 0x201 != 0);
        let post = table(f, b"post", 32).unwrap_or_default();
        // Monoespaciada: lo dice `post` o la clasificación Panose.
        let mono = u32be(&post, 12).is_some_and(|x| x != 0) || os2.get(35) == Some(&9);
        Some(Face { family, mono, weight, slant: if italic { 100.0 } else { 0.0 }, width, file: file.to_path_buf(), index })
    }

    /// Las caras de un fichero (una, o las de una colección `.ttc`).
    pub fn scan(file: &Path) -> Vec<Face> {
        let Ok(mut f) = File::open(file) else { return vec![] };
        let Some(head) = read_at(&mut f, 0, 12) else { return vec![] };
        let offsets: Vec<u64> = if &head[..4] == b"ttcf" {
            let n = u32be(&head, 8).unwrap_or(0).min(64) as usize;
            let Some(table) = read_at(&mut f, 12, n * 4) else { return vec![] };
            (0..n).filter_map(|i| u32be(&table, i * 4)).map(u64::from).collect()
        } else {
            vec![0]
        };
        offsets.into_iter().enumerate().filter_map(|(i, at)| face(&mut f, at, file, i as u32)).collect()
    }
}

/// Las familias instaladas (las que egui sabe leer: TTF, OTF y TTC).
pub fn list() -> Vec<Family> {
    let mut by_name: std::collections::BTreeMap<String, (bool, Vec<Face>)> = Default::default();
    for f in faces() {
        let entry = by_name.entry(f.family.clone()).or_insert((false, vec![]));
        entry.0 |= f.mono;
        entry.1.push(f);
    }
    let mut v = Vec::new();
    for (name, (mono, faces)) in by_name {
        let pick = |italic: bool, weight: f32| {
            faces
                .iter()
                .filter(|f| (f.slant > 0.0) == italic)
                .min_by(|a, b| {
                    let k = |f: &Face| (f.weight - weight).abs() + (f.width - 100.0).abs() * 2.0;
                    k(a).partial_cmp(&k(b)).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|f| (f.file.clone(), f.index, f.weight))
        };
        let Some(regular) = pick(false, 80.0) else { continue };
        let bold = pick(false, 200.0).filter(|b| b.2 > regular.2 + 40.0);
        let italic = pick(true, 80.0);
        v.push(Family { name, mono, regular: (regular.0, regular.1), bold: bold.map(|b| (b.0, b.1)), italic: italic.map(|b| (b.0, b.1)) });
    }
    v
}

fn load(fonts: &mut FontDefinitions, key: &str, face: &(PathBuf, u32)) -> bool {
    match std::fs::read(&face.0) {
        Ok(bytes) => {
            let mut data = FontData::from_owned(bytes);
            data.index = face.1;
            fonts.font_data.insert(key.to_string(), Arc::new(data));
            true
        }
        Err(_) => false,
    }
}

/// La tipografía de emojis en color del sistema (se lee una vez).
fn emoji_font() -> Option<Vec<u8>> {
    static FONT: std::sync::OnceLock<Option<Arc<Vec<u8>>>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        let mut paths: Vec<PathBuf> = [
            "/usr/share/fonts/noto/NotoColorEmoji.ttf",
            "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
            "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf",
            "/usr/share/fonts/google-noto-emoji/NotoColorEmoji.ttf",
            "/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf",
            "/usr/share/fonts/joypixels/JoyPixels.ttf",
            "/usr/share/fonts/twemoji/twemoji.ttf",
            "/System/Library/Fonts/Apple Color Emoji.ttc",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        if let Some(home) = crate::sys::home() {
            paths.push(home.join(".local/share/fonts/NotoColorEmoji.ttf"));
            paths.push(home.join(".fonts/NotoColorEmoji.ttf"));
        }
        if let Some(win) = std::env::var_os("WINDIR") {
            paths.insert(0, PathBuf::from(win).join("Fonts").join("seguiemj.ttf"));
        }
        paths.iter().find_map(|p| std::fs::read(p).ok()).map(Arc::new)
    })
    .as_ref()
    .map(|b| b.as_ref().clone())
}

/// Pone las tipografías de egui: `editor` y `ui` son nombres de familia del
/// sistema, o vacío para las que trae Cid (que quedan siempre de respaldo).
/// `extra` son las que usan las notas: cada una queda como `nf:Nombre`,
/// `nf:Nombre:b` y `nf:Nombre:i`. Devuelve cuáles tienen cursiva propia.
pub fn install(ctx: &egui::Context, editor: &str, ui: &str, extra: &[String]) -> std::collections::HashMap<String, bool> {
    let mut italic = std::collections::HashMap::new();
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, data: &'static [u8]| {
        fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_static(data)));
    };
    add("ubuntu", include_bytes!("../assets/fonts/Ubuntu-Regular.ttf"));
    add("ubuntu-bold", include_bytes!("../assets/fonts/Ubuntu-Bold.ttf"));
    add("jbmono", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"));
    add("jbmono-bold", include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"));
    add("jbmono-italic", include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"));
    let mut nerd = false;
    let mut nerd_paths = vec![
        PathBuf::from("/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMonoNerdFont-Regular.ttf"),
    ];
    if cfg!(windows) {
        nerd_paths.clear();
        for (var, rel) in [("LOCALAPPDATA", r"Microsoft\Windows\Fonts"), ("WINDIR", "Fonts")] {
            if let Some(base) = std::env::var_os(var) {
                nerd_paths.push(PathBuf::from(base).join(rel).join("JetBrainsMonoNerdFont-Regular.ttf"));
            }
        }
    }
    for path in nerd_paths {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("nerd".into(), Arc::new(FontData::from_owned(bytes)));
            nerd = true;
            break;
        }
    }
    // Las elegidas, por delante de las propias.
    let mut ed: [Option<&str>; 3] = [None; 3];
    let mut uf: [Option<&str>; 2] = [None; 2];
    let mut note_fams: Vec<(String, [String; 3])> = Vec::new();
    if !editor.is_empty() || !ui.is_empty() || !extra.is_empty() {
        let all = list();
        for name in extra {
            if let Some(f) = all.iter().find(|f| &f.name == name) {
                let k = format!("nf-{name}");
                if load(&mut fonts, &k, &f.regular) {
                    let b = if f.bold.as_ref().is_some_and(|b| load(&mut fonts, &format!("{k}-b"), b)) { format!("{k}-b") } else { k.clone() };
                    let has_i = f.italic.as_ref().is_some_and(|b| load(&mut fonts, &format!("{k}-i"), b));
                    let i = if has_i { format!("{k}-i") } else { k.clone() };
                    italic.insert(name.clone(), has_i);
                    note_fams.push((name.clone(), [k, b, i]));
                }
            }
        }
        if let Some(f) = all.iter().find(|f| f.name == editor) {
            if load(&mut fonts, "ed", &f.regular) {
                ed[0] = Some("ed");
                ed[1] = Some(if f.bold.as_ref().is_some_and(|b| load(&mut fonts, "ed-bold", b)) { "ed-bold" } else { "ed" });
                ed[2] = Some(if f.italic.as_ref().is_some_and(|b| load(&mut fonts, "ed-italic", b)) { "ed-italic" } else { "ed" });
            }
        }
        if let Some(f) = all.iter().find(|f| f.name == ui) {
            if load(&mut fonts, "uif", &f.regular) {
                uf[0] = Some("uif");
                uf[1] = Some(if f.bold.as_ref().is_some_and(|b| load(&mut fonts, "uif-bold", b)) { "uif-bold" } else { "uif" });
            }
        }
    }
    let mut prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    // Las flechas, los vistos y las rayas de las cajas no están en Ubuntu ni en
    // las de egui: de la del editor.
    prop.push("jbmono".to_string());
    // Los emojis, en color: con la tipografía de emojis del sistema, por
    // delante de los de un solo color que trae egui.
    if let Some(bytes) = emoji_font() {
        fonts.font_data.insert("emoji-color".into(), Arc::new(FontData::from_owned(bytes)));
        prop.insert(0, "emoji-color".to_string());
        mono.insert(0, "emoji-color".to_string());
    }
    let with = |chosen: Option<&str>, own: &str, rest: &[String], nerd: bool| {
        let mut v: Vec<String> = chosen.iter().map(|s| s.to_string()).collect();
        v.push(own.to_string());
        if nerd {
            v.push("nerd".to_string());
        }
        v.extend(rest.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, with(uf[0], "ubuntu", &prop, false));
    fonts.families.insert(FontFamily::Name("ui-bold".into()), with(uf[1], "ubuntu-bold", &prop, false));
    fonts.families.insert(FontFamily::Monospace, with(ed[0], "jbmono", &mono, nerd));
    fonts.families.insert(FontFamily::Name("mono-bold".into()), with(ed[1], "jbmono-bold", &mono, nerd));
    fonts.families.insert(FontFamily::Name("mono-italic".into()), with(ed[2], "jbmono-italic", &mono, nerd));
    for (name, [r, b, i]) in note_fams {
        fonts.families.insert(FontFamily::Name(format!("nf:{name}").into()), with(Some(&r), "ubuntu", &prop, false));
        fonts.families.insert(FontFamily::Name(format!("nf:{name}:b").into()), with(Some(&b), "ubuntu-bold", &prop, false));
        fonts.families.insert(FontFamily::Name(format!("nf:{name}:i").into()), with(Some(&i), "ubuntu", &prop, false));
    }
    ctx.set_fonts(fonts);
    italic
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Las de Windows: Arial con su negrita y su cursiva, y Consolas monoespaciada.
    #[test]
    fn del_sistema() {
        let all = list();
        let arial = all.iter().find(|f| f.name == "Arial").expect("Arial");
        assert!(!arial.mono && arial.bold.is_some() && arial.italic.is_some());
        assert!(all.iter().any(|f| f.name == "Consolas" && f.mono));
        assert!(all.iter().all(|f| !f.name.starts_with('@')));
    }
}
