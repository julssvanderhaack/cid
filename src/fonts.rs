//! Las tipografías: las que trae Cid (Ubuntu para la interfaz y JetBrains
//! Mono para el editor) y las instaladas en el sistema, que se buscan con
//! fontconfig (`fc-list`) y se eligen en Ajustes.

use egui::{FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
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

/// Las familias instaladas (las que egui sabe leer: TTF, OTF y TTC).
pub fn list() -> Vec<Family> {
    let Ok(out) = Command::new("fc-list").args(["--format", "%{family[0]}\t%{weight}\t%{slant}\t%{spacing}\t%{index}\t%{width}\t%{file}\n"]).output() else {
        return vec![];
    };
    struct Face {
        weight: f32,
        slant: f32,
        width: f32,
        file: PathBuf,
        index: u32,
    }
    let mut by_name: std::collections::BTreeMap<String, (bool, Vec<Face>)> = Default::default();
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
        let entry = by_name.entry(f[0].to_string()).or_insert((false, vec![]));
        entry.0 |= num(f[3], 0.0) >= 100.0;
        entry.1.push(Face { weight: num(f[1], 80.0), slant: num(f[2], 0.0), width: num(f[5], 100.0), file, index: num(f[4], 0.0) as u32 & 0xffff });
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
        v.push(Family {
            name,
            mono,
            regular: (regular.0, regular.1),
            bold: bold.map(|b| (b.0, b.1)),
            italic: italic.map(|b| (b.0, b.1)),
        });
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
    for path in [
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMonoNerdFont-Regular.ttf",
    ] {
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
    let prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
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
