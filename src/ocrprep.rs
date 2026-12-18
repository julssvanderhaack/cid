//! Limpiar una imagen antes de pasarla por el OCR: ponerla derecha (de
//! 90 en 90 con lo que diga tesseract y luego el poco torcido que tenga),
//! quitarle el ruido y dejarla en blanco y negro.
//!
//! Todo va en coordenadas continuas de píxel (el píxel `i` ocupa de `i` a
//! `i + 1`), y cada giro deja apuntado cómo volver a la imagen de antes,
//! para llevar las cajas de las palabras a la original.

#![allow(dead_code)]

use image::{imageops, GrayImage, Luma};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// Qué limpiar antes de leer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prep {
    pub rotate: bool,
    pub deskew: bool,
    pub denoise: bool,
    pub binarize: bool,
}

/// La imagen limpia y cómo llevar un punto de ella a la original (en píxeles).
pub struct Prepared {
    pub img: GrayImage,
    pub back: [f64; 6],
}

const ID: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn apply(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Primero `a` y luego `b`.
fn mul(a: &[f64; 6], b: &[f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

/// Limpia `img` según `p`. `osd` es una función que, dada una imagen, devuelve el giro
/// (0, 90, 180, 270, en grados en el sentido de las agujas del reloj) que tesseract
/// dice que hay que aplicarle para ponerla derecha, o None si no lo sabe.
pub fn prepare(img: &GrayImage, p: Prep, osd: &dyn Fn(&GrayImage) -> Option<u32>) -> Prepared {
    let mut out = img.clone();
    let mut back = ID;
    if p.rotate {
        let (w, h) = (img.width() as f64, img.height() as f64);
        // Cada giro exacto con lo que lleva de la girada a la de antes.
        let r = match osd(&out) {
            Some(90) => Some((imageops::rotate90(&out), [0.0, -1.0, 1.0, 0.0, 0.0, h])),
            Some(180) => Some((imageops::rotate180(&out), [-1.0, 0.0, 0.0, -1.0, w, h])),
            Some(270) => Some((imageops::rotate270(&out), [0.0, 1.0, -1.0, 0.0, w, 0.0])),
            _ => None,
        };
        if let Some((im, m)) = r {
            out = im;
            back = mul(&m, &back);
        }
    }
    if p.deskew {
        let a = skew_angle(&out, 5.0);
        if a.abs() > 0.1 {
            let (im, m) = rotate(&out, -a);
            out = im;
            back = mul(&m, &back);
        }
    }
    if p.denoise {
        out = median3(&out);
    }
    if p.binarize {
        let t = otsu(&out);
        for px in out.pixels_mut() {
            px.0[0] = if px.0[0] > t { 255 } else { 0 };
        }
    }
    Prepared { img: out, back }
}

/// El ángulo (en grados, entre -max y max) que tiene torcido el texto, por perfiles de proyección.
///
/// Positivo si las líneas bajan hacia la derecha (el texto está girado en el
/// sentido de las agujas del reloj); para enderezarlo, `rotate(img, -ángulo)`.
pub fn skew_angle(img: &GrayImage, max: f64) -> f64 {
    if img.width() < 2 || img.height() < 2 || max <= 0.0 {
        return 0.0;
    }
    // Más pequeña para ir deprisa: el ángulo no cambia al escalar igual en los dos ejes.
    let small;
    let img = if img.width() > 800 {
        let h = ((img.height() as f64 * 800.0 / img.width() as f64).round() as u32).max(1);
        small = imageops::resize(img, 800, h, imageops::FilterType::Triangle);
        &small
    } else {
        img
    };
    let t = otsu(img);
    let (cx, cy) = (img.width() as f64 / 2.0, img.height() as f64 / 2.0);
    let ink: Vec<(f64, f64)> = img
        .enumerate_pixels()
        .filter(|(_, _, p)| p.0[0] <= t && p.0[0] < 128)
        .map(|(x, y, _)| (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy))
        .collect();
    if ink.is_empty() {
        return 0.0;
    }
    let half = (img.width() as f64).hypot(img.height() as f64) / 2.0 + 2.0;
    let mut bins = vec![0u32; (2.0 * half) as usize + 2];
    // Cuánto se amontona la tinta en filas si las líneas van a ese ángulo.
    let mut score = |deg: f64| -> f64 {
        let (s, c) = deg.to_radians().sin_cos();
        bins.iter_mut().for_each(|b| *b = 0);
        for &(x, y) in &ink {
            let r = y * c - x * s + half;
            bins[r as usize] += 1;
        }
        bins.iter().map(|&b| (b as f64) * (b as f64)).sum()
    };
    let best = |score: &mut dyn FnMut(f64) -> f64, from: f64, to: f64, step: f64| {
        let n = ((to - from) / step).round() as i64;
        let (mut ba, mut bs) = (0.0f64, f64::MIN);
        for i in 0..=n {
            let a = from + i as f64 * step;
            let s = score(a);
            // A igual puntuación, el más cerca de cero.
            if s > bs || (s == bs && a.abs() < ba.abs()) {
                (ba, bs) = (a, s);
            }
        }
        ba
    };
    let a = best(&mut score, -max, max, 0.2);
    let a = best(&mut score, (a - 0.2).max(-max), (a + 0.2).min(max), 0.05);
    a.clamp(-max, max)
}

/// Umbral de Otsu.
pub fn otsu(img: &GrayImage) -> u8 {
    let mut hist = [0u64; 256];
    for p in img.pixels() {
        hist[p.0[0] as usize] += 1;
    }
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return 127;
    }
    let sum: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut w0, mut s0) = (0.0, 0.0);
    let (mut best, mut bv) = (0u8, -1.0);
    for (t, &n) in hist.iter().enumerate() {
        w0 += n as f64;
        s0 += t as f64 * n as f64;
        let w1 = total as f64 - w0;
        if w0 == 0.0 || w1 == 0.0 {
            continue;
        }
        let d = s0 / w0 - (sum - s0) / w1;
        let v = w0 * w1 * d * d;
        if v > bv {
            (best, bv) = (t as u8, v);
        }
    }
    best
}

/// Mediana 3x3.
pub fn median3(img: &GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let mut out = GrayImage::new(w, h);
    if w == 0 || h == 0 {
        return out;
    }
    let src = img.as_raw();
    let dst: &mut [u8] = &mut out;
    let (w, h) = (w as usize, h as usize);
    for y in 0..h {
        // En los bordes se repite el píxel de al lado.
        let rows = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        for x in 0..w {
            let cols = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
            let mut v = [0u8; 9];
            let mut k = 0;
            for &r in &rows {
                for &c in &cols {
                    v[k] = src[r * w + c];
                    k += 1;
                }
            }
            v.sort_unstable();
            dst[y * w + x] = v[4];
        }
    }
    out
}

/// Gira `img` `deg` grados alrededor del centro (fondo blanco, bilineal), mismo tamaño de lienzo agrandado para que quepa todo; devuelve también la matriz afín [a,b,c,d,e,f] (x' = a x + c y + e, y' = b x + d y + f) que lleva puntos de la imagen girada a la original.
///
/// Con `deg` positivo gira en el sentido de las agujas del reloj (tal como se
/// ve, con la y hacia abajo).
pub fn rotate(img: &GrayImage, deg: f64) -> (GrayImage, [f64; 6]) {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let (s, c) = deg.to_radians().sin_cos();
    // Quitar el ruido de coma flotante para que 0°, 90°... no crezcan un píxel.
    let snap = |v: f64| if (v - v.round()).abs() < 1e-9 { v.round() } else { v.ceil() };
    let nw = snap(w * c.abs() + h * s.abs()).max(1.0);
    let nh = snap(w * s.abs() + h * c.abs()).max(1.0);
    let (cx, cy, ncx, ncy) = (w / 2.0, h / 2.0, nw / 2.0, nh / 2.0);
    // De la girada a la original: x = c·dx + s·dy + cx, y = -s·dx + c·dy + cy.
    let back = [c, -s, s, c, cx - c * ncx - s * ncy, cy + s * ncx - c * ncy];
    let (nw, nh) = (nw as u32, nh as u32);
    let mut out = GrayImage::from_pixel(nw, nh, Luma([255]));
    if img.width() == 0 || img.height() == 0 {
        return (out, back);
    }
    let src = img.as_raw();
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    let at = |x: i64, y: i64| -> f64 {
        if x < 0 || y < 0 || x >= iw as i64 || y >= ih as i64 {
            255.0
        } else {
            src[y as usize * iw + x as usize] as f64
        }
    };
    let dst: &mut [u8] = &mut out;
    for j in 0..nh as usize {
        for i in 0..nw as usize {
            let (x, y) = apply(&back, i as f64 + 0.5, j as f64 + 0.5);
            // Centros de píxel en enteros para interpolar.
            let (x, y) = (x - 0.5, y - 0.5);
            if x < -1.0 || y < -1.0 || x > iw as f64 || y > ih as f64 {
                continue;
            }
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
            let bot = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
            dst[j * nw as usize + i] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
        }
    }
    (out, back)
}

/// Lleva una caja [x0,y0,x1,y1] de la imagen limpia a la original (la caja que la contiene).
pub fn map_box(back: &[f64; 6], b: [f64; 4]) -> [f64; 4] {
    let pts = [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])];
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in pts {
        let (x, y) = apply(back, x, y);
        r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
    }
    r
}

/// Pregunta a tesseract el giro de la página (`tesseract img - --psm 0`, leyendo "Rotate: N"); None si falla (p. ej. si no está instalado `osd`).
pub fn tesseract_osd(img: &GrayImage) -> Option<u32> {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = std::env::temp_dir().join(format!("cid-osd-{}-{}-{}.png", std::process::id(), n, nanos));
    if img.save_with_format(&path, image::ImageFormat::Png).is_err() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    let out = Command::new("tesseract").arg(&path).arg("-").args(["--psm", "0"]).output();
    let _ = std::fs::remove_file(&path);
    let out = out.ok()?;
    if !out.status.success() {
        return None;
    }
    // Según la versión sale por una salida o por la otra.
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    text.lines()
        .find_map(|l| l.trim().strip_prefix("Rotate:"))
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|v| matches!(v, 0 | 90 | 180 | 270))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Líneas negras horizontales giradas `deg` grados (positivo: bajan a la derecha).
    fn lineas(w: u32, h: u32, deg: f64) -> GrayImage {
        let mut img = GrayImage::from_pixel(w, h, Luma([255]));
        let t = deg.to_radians().tan();
        let mut y0 = 60.0;
        while y0 < h as f64 - 60.0 {
            for x in 40..w - 40 {
                let yc = y0 + (x as f64 - w as f64 / 2.0) * t;
                for dy in 0..3 {
                    let y = yc as i64 + dy;
                    if y >= 0 && y < h as i64 {
                        img.put_pixel(x, y as u32, Luma([0]));
                    }
                }
            }
            y0 += 25.0;
        }
        img
    }

    #[test]
    fn otsu_separa_dos_niveles() {
        let mut img = GrayImage::from_pixel(40, 40, Luma([200]));
        for y in 0..20 {
            for x in 0..40 {
                img.put_pixel(x, y, Luma([50]));
            }
        }
        let t = otsu(&img);
        assert!((50..200).contains(&t), "umbral {t}");
    }

    #[test]
    fn mediana_quita_la_sal() {
        let mut img = GrayImage::from_pixel(30, 30, Luma([100]));
        for &(x, y) in &[(3, 3), (10, 20), (0, 0), (29, 15), (15, 15)] {
            img.put_pixel(x, y, Luma([255]));
        }
        let m = median3(&img);
        assert!(m.pixels().all(|p| p.0[0] == 100));
    }

    #[test]
    fn ve_lo_torcido_y_endereza() {
        let img = lineas(600, 500, 3.0);
        let a = skew_angle(&img, 5.0);
        assert!((a - 3.0).abs() < 0.5, "ángulo {a}");
        let img = lineas(600, 500, -2.0);
        let a = skew_angle(&img, 5.0);
        assert!((a + 2.0).abs() < 0.5, "ángulo {a}");
        // Girando al revés queda derecha.
        let (d, _) = rotate(&img, -a);
        assert!(skew_angle(&d, 5.0).abs() < 0.3);
        // Y girando una derecha sale torcida con el mismo signo.
        let (t, _) = rotate(&lineas(600, 500, 0.0), 2.5);
        assert!((skew_angle(&t, 5.0) - 2.5).abs() < 0.5);
    }

    #[test]
    fn ve_lo_torcido_en_grande() {
        let img = lineas(2500, 1200, -3.0);
        let a = skew_angle(&img, 5.0);
        assert!((a + 3.0).abs() < 0.5, "ángulo {a}");
    }

    #[test]
    fn la_caja_vuelve_a_su_sitio() {
        let mut img = GrayImage::from_pixel(200, 120, Luma([255]));
        for y in 30..40 {
            for x in 50..70 {
                img.put_pixel(x, y, Luma([0]));
            }
        }
        let (r, back) = rotate(&img, 17.0);
        // Dónde quedó la mancha negra en la girada.
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (x, y, p) in r.enumerate_pixels() {
            if p.0[0] < 128 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
        let b = map_box(&back, [x0 as f64, y0 as f64, x1 as f64, y1 as f64]);
        // La caja de vuelta contiene la mancha y no es mucho más grande.
        assert!(b[0] <= 51.0 && b[1] <= 31.0 && b[2] >= 69.0 && b[3] >= 39.0, "{b:?}");
        assert!(b[0] >= 40.0 && b[1] >= 20.0 && b[2] <= 80.0 && b[3] <= 50.0, "{b:?}");
        // Y el centro va de una a otra.
        let (cx, cy) = apply(&back, r.width() as f64 / 2.0, r.height() as f64 / 2.0);
        assert!((cx - 100.0).abs() < 1e-9 && (cy - 60.0).abs() < 1e-9);
        // Sin girar, nada cambia.
        let (r0, b0) = rotate(&img, 0.0);
        assert_eq!(r0.dimensions(), img.dimensions());
        assert_eq!(map_box(&b0, [1.0, 2.0, 3.0, 4.0]), [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn el_giro_de_noventa_vuelve_al_pixel() {
        let mut img = GrayImage::from_pixel(50, 30, Luma([255]));
        img.put_pixel(7, 3, Luma([0]));
        for (g, n) in [(90u32, 0u8), (180, 0), (270, 0)] {
            let p = Prep { rotate: true, ..Default::default() };
            let r = prepare(&img, p, &move |_| Some(g));
            let (x, y) = r.img.enumerate_pixels().find(|(_, _, p)| p.0[0] == n).map(|(x, y, _)| (x, y)).unwrap();
            if g != 180 {
                assert_eq!(r.img.dimensions(), (30, 50));
            }
            let b = map_box(&r.back, [x as f64, y as f64, x as f64 + 1.0, y as f64 + 1.0]);
            assert_eq!(b, [7.0, 3.0, 8.0, 4.0], "giro {g}");
        }
        // Con 90 y además enderezado y limpio, el punto sigue cayendo cerca.
        // Una página tumbada (300x400) con las líneas en vertical.
        let img = imageops::rotate270(&lineas(400, 300, 0.0));
        let p = Prep { rotate: true, deskew: true, denoise: false, binarize: true };
        let r = prepare(&img, p, &|_| Some(90));
        assert_eq!(r.img.dimensions(), (400, 300));
        let (x, y) = apply(&r.back, 400.0 - 5.5, 5.5);
        assert!((x - 5.5).abs() < 1e-9 && (y - 5.5).abs() < 1e-9, "{x} {y}");
        assert!(r.img.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255));
    }

    #[test]
    fn sin_osd_no_gira() {
        let img = GrayImage::from_pixel(10, 20, Luma([255]));
        let r = prepare(&img, Prep { rotate: true, ..Default::default() }, &|_| None);
        assert_eq!(r.img.dimensions(), (10, 20));
        assert_eq!(r.back, ID);
    }
}
