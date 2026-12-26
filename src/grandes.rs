//! Las mediciones con ficheros grandes: abrir, dibujar, buscar, escribir y
//! guardar, con el tiempo y la memoria máxima de cada paso. Cada caso va en un
//! proceso propio (la memoria de uno no cuenta en el siguiente); los lanza
//! `pruebas/grandes.sh`, y el resultado está en `docs/rendimiento-0.9.8.md`.
//!
//!     CID_GRANDE=codigo:100 cargo test --release grandes::medir -- --ignored --nocapture

#![cfg(test)]

use crate::doc::Doc;
use crate::perfgate::{stats, Rig};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn dir() -> PathBuf {
    let d = std::env::var_os("CID_GRANDES_DIR").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/medidas"));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// El fichero de prueba (se escribe la primera vez y se reutiliza).
fn sample(kind: &str, mb: usize) -> PathBuf {
    let ext = if kind == "codigo" { "rs" } else { "txt" };
    let path = dir().join(format!("{kind}-{mb}.{ext}"));
    let want = mb << 20;
    if std::fs::metadata(&path).is_ok_and(|m| m.len() as usize >= want) {
        return path;
    }
    let mut w = BufWriter::new(std::fs::File::create(&path).unwrap());
    let (mut n, mut i) = (0, 0usize);
    while n < want {
        let s = match kind {
            // Código normal, en líneas cortas.
            "codigo" => format!("/// La función {i}: suma y resta.\npub fn f{i}(a: i32, b: &str) -> Option<i32> {{\n    let x = a.wrapping_mul({i}) + b.len() as i32;\n    if x > 0 {{ Some(x) }} else {{ None }}\n}}\n\n"),
            // Varios alfabetos, y finales de línea de Windows.
            "idiomas" => format!("{i} El pingüino comió piñones; Straße, cœur, žluťoučký kůň.\r\n{i} Быстрая лиса, η αλεπού, 日本語の文章です, 한국어 문장, مرحبا, 👍🚀\r\n"),
            // Un registro en Windows-1252.
            "latin1" => format!("{i} canción, año, corazón; línea de un registro antiguo\n"),
            // Líneas de 1 MB.
            "largas" => {
                let end = if n >> 20 != (n + 60) >> 20 { "\n" } else { "" };
                format!("{{\"id\":{i},\"nombre\":\"elemento\",\"valores\":[1,2,3,4]}},{end}")
            }
            // Todo en una sola línea.
            "una" => format!("{{\"id\":{i},\"nombre\":\"elemento\",\"valores\":[1,2,3,4]}},"),
            _ => panic!("clase de fichero: {kind}"),
        };
        if kind == "latin1" {
            w.write_all(&crate::encoding::encode_latin1(&s).unwrap()).unwrap();
        } else {
            w.write_all(s.as_bytes()).unwrap();
        }
        n += s.len();
        i += 1;
    }
    w.flush().unwrap();
    path
}

/// Un dato de la memoria de este proceso, en MB (solo en Linux).
fn mem(key: &str) -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.trim_start_matches(':').split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0) / 1024
}

/// Hace `f` y dice cuánto ha tardado y a cuánto ha llegado la memoria.
fn step<R>(name: &str, f: impl FnOnce() -> R) -> R {
    let _ = std::fs::write("/proc/self/clear_refs", "5"); // el máximo, desde ahora
    let t = Instant::now();
    let r = f();
    println!("MEDIDA {name}: {:.1} ms · máximo {} MB · queda {} MB", t.elapsed().as_secs_f64() * 1000.0, mem("VmHWM"), mem("VmRSS"));
    r
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (mut a, mut b) = (std::fs::File::open(a).unwrap(), std::fs::File::open(b).unwrap());
    if a.metadata().unwrap().len() != b.metadata().unwrap().len() {
        return false;
    }
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let n = a.read(&mut x).unwrap();
        if n == 0 {
            return true;
        }
        b.read_exact(&mut y[..n]).unwrap();
        if x[..n] != y[..n] {
            return false;
        }
    }
}

#[test]
#[ignore]
fn medir() {
    let Ok(case) = std::env::var("CID_GRANDE") else { return };
    let (kind, mb) = case.split_once(':').unwrap();
    let path = sample(kind, mb.parse().unwrap());
    let mut rig = Rig::new();
    let mut doc = step("abrir", || Doc::open(1, &path, &rig.syn)).unwrap();
    println!("DATO líneas {} · caracteres {}", doc.buf.len_lines(), doc.buf.len_chars());
    // Guardar sin tocar nada deja los mismos bytes.
    let out = dir().join(format!("salida-{}", std::process::id()));
    let saved = step("guardar", || doc.save_to(&out));
    let same = saved.is_ok() && same_bytes(&path, &out);
    let _ = std::fs::remove_file(&out);
    println!("DATO bytes iguales: {same}");
    step("buscar", || crate::search::find_all(&doc.buf, "no está en el fichero", true).len());
    step("dibujar", || rig.frame(&mut doc, vec![]));
    // Escribir en medio, como mucho unos segundos.
    let mid = doc.buf.len_chars() / 2;
    doc.set_caret(mid, false);
    step("ir al medio", || rig.frame(&mut doc, vec![]));
    let mut times = Vec::new();
    let start = Instant::now();
    step("escribir", || {
        for k in 0..100 {
            if start.elapsed() > Duration::from_secs(8) {
                break;
            }
            let t = Instant::now();
            if k % 10 == 9 {
                doc.newline();
            } else {
                doc.type_text("a");
            }
            rig.frame(&mut doc, vec![]);
            times.push(t.elapsed());
        }
    });
    let n = times.len();
    let (med, p95) = stats(times);
    println!("MEDIDA tecla: mediana {med:.1?} · p95 {p95:.1?} ({n} teclas)");
    assert!(same, "guardar sin editar ha cambiado los bytes");
}

/// Lo que cuesta cada función cara según el tamaño: de aquí salen los límites
/// de `Doc::big`.
#[test]
#[ignore]
fn umbrales() {
    for mb in [1, 2, 4] {
        println!("== {mb} MB");
        let path = sample("codigo", mb);
        let syn = crate::syntax::Syntaxes::new();
        let mut doc = Doc::open(1, &path, &syn).unwrap();
        let last = doc.buf.len_lines() - 1;
        println!("DATO líneas {}", last + 1);
        step("colorear entero", || doc.syn.ensure(&syn, &doc.buf, last, Duration::from_secs(60)));
        step("símbolos", || doc.syn.symbols(&doc.buf, 4).len());
        let base = doc.buf.text();
        doc.insert_text("// nuevo\n");
        step("comparar con git", || crate::gitline::hunks(&base, &doc.buf.text()).len());
        step("recortar espacios", || doc.trim_trailing());
    }
}

/// El historial local: 50 guardados de un fichero, con copias enteras (lo que
/// hace Cid) y lo que ocuparían guardando solo lo que cambia.
#[test]
#[ignore]
fn historial() {
    for kb in [100, 1024, 4000] {
        let path = sample("codigo", 4);
        let text: String = std::fs::read_to_string(&path).unwrap().chars().take(kb * 1024).collect();
        let mut buf = crate::buffer::Buffer::new(&text);
        let out = dir().join(format!("historial-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let (mut whole, mut delta, mut times) = (0usize, 0usize, vec![]);
        for k in 0..50 {
            // Dos cambios separados en cada guardado.
            for at in [buf.len_chars() / 3 + k * 40, buf.len_chars() * 2 / 3 + k * 40] {
                buf.insert(at, "un cambio\n");
            }
            let t = Instant::now();
            let now = buf.text();
            crate::fsutil::write_atomic(&out.join(format!("{k}.txt")), now.as_bytes()).unwrap();
            times.push(t.elapsed());
            whole += now.len();
            // Un punto completo cada diez y, entre medias, los trozos cambiados.
            delta += if k % 10 == 0 { now.len() } else { 2 * 10 + 64 };
        }
        let _ = std::fs::remove_dir_all(&out);
        let (med, p95) = stats(times);
        println!(
            "MEDIDA historial {kb} KB: 50 copias {:.1} MB · con diferencias ~{:.1} MB · por copia {med:.1?} (p95 {p95:.1?})",
            whole as f64 / 1e6,
            delta as f64 / 1e6
        );
    }
}

fn click(rig: &mut Rig, doc: &mut Doc, x: f32, y: f32) -> usize {
    let pos = egui::pos2(x, y);
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    rig.frame(doc, vec![egui::Event::PointerMoved(pos)]);
    rig.frame(doc, vec![egui::Event::PointerMoved(pos)]);
    rig.frame(doc, vec![button(true)]);
    rig.frame(doc, vec![button(false)]);
    doc.caret
}

#[test]
fn una_linea_larga_va_partida_en_filas() {
    let mut rig = Rig::new();
    let n = 50_000;
    let long: String = (0..n).map(|i| if i % 97 == 0 { '\t' } else { (b'a' + (i % 26) as u8) as char }).collect();
    let mut doc = Doc::from_text(1, &format!("corta\n{long}\nfin"), None, "x.txt".into(), &rig.syn);
    rig.frame(&mut doc, vec![]);
    let wc = doc.view_cols;
    assert!(wc > 50 && wc < 400, "{wc}");
    // ↓ va fila a fila por dentro de la larga, y sale por debajo.
    doc.set_caret(3, false);
    doc.move_v(1, false);
    assert_eq!(doc.caret, 6 + 3);
    doc.move_v(1, false);
    assert_eq!(doc.caret, 6 + wc + 3);
    doc.move_v(10, false);
    assert_eq!(doc.caret, 6 + 11 * wc + 3);
    doc.move_v(-11, false);
    assert_eq!(doc.caret, 6 + 3);
    doc.move_v(100_000, false);
    assert_eq!(doc.caret, doc.buf.len_chars());
    // El cursor queda a la vista al ir al final de la línea.
    doc.set_caret(6 + n, false);
    rig.frame(&mut doc, vec![]);
    let bottom = doc.top;
    assert!(bottom > 1000.0);
    // Pulsar en dos filas seguidas, a la misma altura de la línea: justo una
    // fila de caracteres entre las dos. Y escribir ahí mismo.
    doc.set_caret(6 + n / 2, false);
    rig.frame(&mut doc, vec![]);
    let (a, b) = (click(&mut rig, &mut doc, 600.0, 200.0), click(&mut rig, &mut doc, 600.0, 200.0 + 100.0));
    assert!(b > a && (b - a) % wc == 0, "{a} {b} {wc}");
    doc.type_text("Ñ");
    rig.frame(&mut doc, vec![]);
    assert_eq!(doc.buf.char_at(b), Some('Ñ'));
    doc.undo();
    assert_eq!(doc.buf.line_text(1), long);
    // Lo encontrado y lo elegido por toda la línea se dibujan sin salirse.
    doc.select_all();
    rig.frame(&mut doc, vec![]);
}

#[test]
fn un_documento_grande_va_sin_lo_caro() {
    let mut rig = Rig::new();
    let text = "fn f() {\r\n    let a = 1;   \r\n}\r\n".repeat(100_001);
    let dir = std::env::temp_dir().join(format!("cid-grande-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.rs"), dir.join("b.rs"));
    std::fs::write(&a, &text).unwrap();
    let mut doc = Doc::open(1, &a, &rig.syn).unwrap();
    assert!(doc.big() && doc.crlf);
    rig.frame(&mut doc, vec![]);
    assert_eq!(doc.syn.parsed(), 0);
    assert_eq!(doc.fold_end(0), None);
    // Ir al final y escribir: las filas siguen en su sitio.
    doc.set_caret(doc.buf.len_chars(), false);
    rig.frame(&mut doc, vec![]);
    doc.type_text("x");
    doc.undo();
    doc.save_to(&b).unwrap();
    assert!(std::fs::read(&b).unwrap() == text.as_bytes());
    // Al dejar de ser grande vuelve a colorearse.
    let half = doc.buf.len_chars() / 2;
    doc.buf.delete(0, half);
    doc.set_caret(0, false);
    rig.frame(&mut doc, vec![]);
    assert!(!doc.big() && doc.syn.parsed() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}
