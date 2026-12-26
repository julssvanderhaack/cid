//! Los PDF, dentro de Cid (sin poppler): con hayro, que los lee y los dibuja
//! en Rust. Cuántas páginas tiene y de qué tamaño, una página hecha imagen y
//! el texto de una página con el sitio de cada palabra (para elegirlo y
//! copiarlo).

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, Point, Rect};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Los últimos PDF abiertos (leerlos cada vez sería lento con los grandes).
static OPEN: Mutex<Vec<(PathBuf, Option<SystemTime>, Arc<Pdf>)>> = Mutex::new(Vec::new());

/// Los formularios se dibujan sin sus campos (los pinta Cid encima): el PDF
/// que se dibuja en vez del del disco, mientras este no cambie.
static BARE: Mutex<Vec<(PathBuf, Option<SystemTime>, Arc<Pdf>)>> = Mutex::new(Vec::new());

/// Dibujar `path` con estos bytes (los de `pdfdoc::Structure::bare`).
pub fn set_bare(path: &Path, bytes: Vec<u8>) -> Result<(), String> {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let pdf = Arc::new(Pdf::new(bytes).map_err(|e| format!("{e:?}"))?);
    let mut bare = BARE.lock().unwrap_or_else(|e| e.into_inner());
    bare.retain(|(p, _, _)| p != path);
    bare.push((path.to_path_buf(), mtime, pdf));
    if bare.len() > 6 {
        bare.remove(0);
    }
    Ok(())
}

fn open(path: &Path) -> Result<Arc<Pdf>, String> {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some((_, _, pdf)) = BARE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, t, _)| p == path && *t == mtime) {
        return Ok(pdf.clone());
    }
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, pdf)) = open.iter().find(|(p, t, _)| p == path && *t == mtime) {
        return Ok(pdf.clone());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let pdf = Arc::new(Pdf::new(bytes).map_err(|e| format!("{} ({e:?})", crate::i18n::tr("no es un PDF que se pueda leer")))?);
    open.retain(|(p, _, _)| p != path);
    open.push((path.to_path_buf(), mtime, pdf.clone()));
    if open.len() > 4 {
        open.remove(0);
    }
    Ok(pdf)
}

/// Girar la vista `rot` cuartos de vuelta a la derecha (sin cambiar el
/// PDF): lo que lleva de la página tal como es a como se ve, y su tamaño.
fn turn(w: f64, h: f64, rot: u8) -> (Affine, f64, f64) {
    match rot % 4 {
        1 => (Affine::new([0.0, 1.0, -1.0, 0.0, h, 0.0]), h, w),
        2 => (Affine::new([-1.0, 0.0, 0.0, -1.0, w, h]), w, h),
        3 => (Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, w]), h, w),
        _ => (Affine::IDENTITY, w, h),
    }
}

/// Cuántas páginas tiene y la proporción (alto / ancho) de la primera.
pub fn info(path: &Path) -> Result<(usize, f32), String> {
    info_rot(path, 0)
}

/// Lo mismo, con la vista girada `rot` cuartos de vuelta.
pub fn info_rot(path: &Path, rot: u8) -> Result<(usize, f32), String> {
    let pdf = open(path)?;
    let pages = pdf.pages();
    let ratio = pages.first().map(|p| p.render_dimensions()).filter(|(w, _)| *w > 0.0).map(|(w, h)| h / w).unwrap_or(1.414);
    Ok((pages.len(), if rot % 2 == 1 { 1.0 / ratio } else { ratio }))
}

/// De cada página: su tamaño tal como se ve (en puntos) y lo que lleva de
/// sus coordenadas de PDF a esas (origen arriba a la izquierda, ya girada).
pub fn page_transforms(path: &Path) -> Result<Vec<(f32, f32, [f64; 6])>, String> {
    page_transforms_rot(path, 0)
}

/// Lo mismo, con la vista girada `rot` cuartos de vuelta.
pub fn page_transforms_rot(path: &Path, rot: u8) -> Result<Vec<(f32, f32, [f64; 6])>, String> {
    let pdf = open(path)?;
    Ok(pdf.pages().iter().map(|p| {
        let (w, h) = p.render_dimensions();
        let (t, vw, vh) = turn(w as f64, h as f64, rot);
        (vw as f32, vh as f32, (t * p.initial_transform(true).to_kurbo()).as_coeffs())
    }).collect())
}

/// Un trozo de la página `n` (o entera), con la vista girada `rot` cuartos
/// de vuelta: `width` es el ancho en píxeles de la página entera y
/// `region`, el trozo (de 0 a 1, como x0, y0, x1, y1). Para ver nítido con
/// mucho aumento sin dibujar la página entera, que no cabría.
pub fn render_view(path: &Path, n: usize, width: u32, rot: u8, region: Option<[f32; 4]>) -> Result<egui::ColorImage, String> {
    if rot.is_multiple_of(4) && region.is_none() {
        return render_page(path, n, width);
    }
    let pdf = open(path)?;
    let pages = pdf.pages();
    let page = pages.get(n.wrapping_sub(1)).ok_or_else(|| format!("no hay página {n}"))?;
    let (w, h) = page.render_dimensions();
    let (t, vw, vh) = turn(w as f64, h as f64, rot);
    let scale = (width as f64 / vw.max(1.0)).clamp(0.05, 64.0);
    let (fw, fh) = (vw * scale, vh * scale);
    let u = region.unwrap_or([0.0, 0.0, 1.0, 1.0]).map(|x| x.clamp(0.0, 1.0) as f64);
    let (ox, oy) = ((u[0] * fw).floor(), (u[1] * fh).floor());
    let tw = ((u[2] * fw).ceil() - ox).clamp(1.0, 16_000.0) as u16;
    let th = ((u[3] * fh).ceil() - oy).clamp(1.0, 16_000.0) as u16;
    let cache = RenderCache::new();
    let mut ctx = hayro::vello_cpu::RenderContext::new(tw, th);
    let transform = Affine::translate((-ox, -oy)) * Affine::scale(scale) * t * page.initial_transform(true).to_kurbo();
    hayro::render_into(page, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &mut ctx, transform);
    ctx.flush();
    let mut px = hayro::vello_cpu::Pixmap::new(ctx.width(), ctx.height());
    ctx.render_with(&mut px, &mut hayro::vello_cpu::Resources::default(), hayro::vello_cpu::RasterizerSettings { target_init: hayro::vello_cpu::TargetInit::Clear(WHITE), ..Default::default() });
    Ok(egui::ColorImage::from_rgba_unmultiplied([px.width() as usize, px.height() as usize], px.data_as_u8_slice()))
}

/// La página `n` (desde 1), `width` píxeles de ancho, sobre blanco.
pub fn render_page(path: &Path, n: usize, width: u32) -> Result<egui::ColorImage, String> {
    let pdf = open(path)?;
    let pages = pdf.pages();
    let page = pages.get(n.wrapping_sub(1)).ok_or_else(|| format!("no hay página {n}"))?;
    let (w, _) = page.render_dimensions();
    let scale = (width as f32 / w.max(1.0)).clamp(0.05, 16.0);
    let cache = RenderCache::new();
    let px = render(page, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE });
    // Sobre blanco no hay transparencia: lo premultiplicado es lo mismo.
    Ok(egui::ColorImage::from_rgba_unmultiplied([px.width() as usize, px.height() as usize], px.data_as_u8_slice()))
}

/// Junta las letras dibujadas (cada una con su caja en puntos de la página).
#[derive(Default)]
struct TextDev {
    glyphs: Vec<(Rect, String)>,
}

impl<'a> Device<'a> for TextDev {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            let Some(u) = g.as_unicode() else { continue };
            let s = match u {
                BfString::Char(c) => c.to_string(),
                BfString::String(s) => s,
            };
            let adv = match &**g {
                Glyph::Outline(o) => o.advance_width(),
                Glyph::Type3(t) => t.advance_width(),
            }
            .filter(|a| *a > 0.0)
            .unwrap_or(500.0) as f64;
            // La letra, en milésimas de su tamaño: de lo que baja a lo que sube.
            let t = props.transform * g.transform();
            let pts = [Point::new(0.0, -200.0), Point::new(adv, -200.0), Point::new(0.0, 800.0), Point::new(adv, 800.0)].map(|p| t * p);
            let mut r = Rect::from_points(pts[0], pts[1]);
            for p in &pts[2..] {
                r = r.union_pt(*p);
            }
            self.glyphs.push((r, s));
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Las palabras de una página (en el orden en que se dibujan, que suele ser
/// el de lectura) y el tamaño de la página en puntos.
pub fn page_words(path: &Path, n: usize) -> Option<(f32, f32, Vec<(egui::Rect, String)>)> {
    page_words_rot(path, n, 0)
}

/// Lo mismo, con la vista girada `rot` cuartos de vuelta (las palabras se
/// juntan en la página sin girar y luego se giran sus cajas).
pub fn page_words_rot(path: &Path, n: usize, rot: u8) -> Option<(f32, f32, Vec<(egui::Rect, String)>)> {
    let pdf = open(path).ok()?;
    let pages = pdf.pages();
    let page = pages.get(n.wrapping_sub(1))?;
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(page.initial_transform(true).to_kurbo(), Rect::new(0.0, 0.0, w as f64, h as f64), &cache, page.xref(), InterpreterSettings::default());
    let mut dev = TextDev::default();
    interpret_page(page, &mut ctx, &mut dev);
    let ws = words(&dev.glyphs);
    if rot.is_multiple_of(4) {
        return Some((w, h, ws));
    }
    let (t, vw, vh) = turn(w as f64, h as f64, rot);
    let ws = ws
        .into_iter()
        .map(|(r, s)| {
            let a = t * Point::new(r.min.x as f64, r.min.y as f64);
            let b = t * Point::new(r.max.x as f64, r.max.y as f64);
            (egui::Rect::from_two_pos(egui::pos2(a.x as f32, a.y as f32), egui::pos2(b.x as f32, b.y as f32)), s)
        })
        .collect();
    Some((vw as f32, vh as f32, ws))
}

/// Letras → palabras: se parte en los espacios, en los huecos (hay PDF que
/// no dibujan los espacios) y al cambiar de línea.
fn words(glyphs: &[(Rect, String)]) -> Vec<(egui::Rect, String)> {
    let mut out: Vec<(Rect, String)> = Vec::new();
    let mut open = false;
    for (r, s) in glyphs {
        if s.trim().is_empty() {
            open = false;
            continue;
        }
        let h = r.height().max(1.0);
        let joins = open
            && out.last().is_some_and(|(cur, _)| {
                let same_line = (cur.center().y - r.center().y).abs() < h * 0.5;
                let gap = r.x0 - cur.x1;
                same_line && gap < h * 0.15 && gap > -h * 0.5
            });
        if joins {
            let last = out.last_mut().unwrap();
            last.0 = last.0.union(*r);
            last.1.push_str(s);
        } else {
            out.push((*r, s.clone()));
            open = true;
        }
    }
    out.into_iter().map(|(r, s)| (egui::Rect::from_min_max(egui::pos2(r.x0 as f32, r.y0 as f32), egui::pos2(r.x1 as f32, r.y1 as f32)), s)).collect()
}

/// Todo el texto, con sus líneas (y una página en blanco entre páginas),
/// como lo da `pdftotext`.
pub fn plain_text(path: &Path) -> Result<String, String> {
    let (pages, _) = info(path)?;
    let mut out = String::new();
    for n in 1..=pages {
        let Some((_, _, ws)) = page_words(path, n) else { continue };
        let mut prev: Option<egui::Rect> = None;
        for (r, s) in ws {
            if let Some(p) = prev {
                let same = (p.center().y - r.center().y).abs() < p.height().min(r.height()).max(1.0) * 0.6;
                out.push(if same { ' ' } else { '\n' });
            }
            out.push_str(&s);
            prev = Some(r);
        }
        out.push_str("\n\u{c}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn girar_la_vista_y_trozos() {
        let dir = std::env::temp_dir().join(format!("cid-pdfrot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.pdf");
        std::fs::write(&p, crate::pdfdoc::tests::sample()).unwrap();
        let (_, r0) = info_rot(&p, 0).unwrap();
        let (_, r1) = info_rot(&p, 1).unwrap();
        assert!((r0 * r1 - 1.0).abs() < 1e-4);
        let g = page_transforms_rot(&p, 1).unwrap();
        assert!(g[0].0 > g[0].1);
        let full = render_view(&p, 1, 400, 1, None).unwrap();
        assert!(full.resolution()[0] == 400 && full.resolution()[1] < 400);
        let half = render_view(&p, 1, 400, 1, Some([0.5, 0.0, 1.0, 1.0])).unwrap();
        assert_eq!(half.resolution()[0], 200);
        // Las palabras, giradas, dentro de la página girada.
        let (w, h, ws) = page_words_rot(&p, 1, 1).unwrap();
        assert!(ws.iter().all(|(r, _)| r.min.x >= -1.0 && r.max.x <= w + 1.0 && r.max.y <= h + 1.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn letras_a_palabras() {
        let g = |x0: f64, x1: f64, y: f64, s: &str| (Rect::new(x0, y, x1, y + 10.0), s.to_string());
        // «Hola mundo» sin espacios dibujados, y otra línea.
        let w = words(&[g(0.0, 5.0, 0.0, "H"), g(5.0, 10.0, 0.0, "o"), g(10.0, 14.0, 0.0, "la"), g(18.0, 23.0, 0.0, "m"), g(23.0, 30.0, 0.0, "undo"), g(0.0, 5.0, 14.0, "Y"), g(5.5, 9.0, 14.0, " "), g(9.0, 13.0, 14.0, "a")]);
        let t: Vec<&str> = w.iter().map(|x| x.1.as_str()).collect();
        assert_eq!(t, ["Hola", "mundo", "Y", "a"]);
    }
}
