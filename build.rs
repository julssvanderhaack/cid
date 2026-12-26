//! En Windows, mete el icono de Cid en el `.exe` (el que enseñan el Explorador
//! y la barra de tareas). El icono se escala con src/icon.rs y el fichero de
//! recursos (`.res`) se escribe aquí a mano, sin `rc.exe` ni nada que instalar;
//! el enlazador de MSVC lo toma tal cual.

#[path = "src/icon.rs"]
mod icon;

use std::path::PathBuf;

const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=packaging/cid.png");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else { return };
    let path = out.join("cid.res");
    if std::fs::write(&path, res()).is_ok() {
        println!("cargo:rustc-link-arg-bins={}", path.display());
    }
}

/// Un icono como va dentro de un `.ico`: la cabecera de un BMP con el alto
/// doblado, los píxeles en BGRA de abajo arriba y la máscara (aquí, vacía:
/// manda la transparencia de los píxeles).
fn image(size: u32) -> Vec<u8> {
    let px = icon::rgba(size);
    let mut d = Vec::new();
    d.extend_from_slice(&40u32.to_le_bytes());
    d.extend_from_slice(&(size as i32).to_le_bytes());
    d.extend_from_slice(&(size as i32 * 2).to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&[0u8; 24]);
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            d.extend_from_slice(&[px[i + 2], px[i + 1], px[i], px[i + 3]]);
        }
    }
    let row = size.div_ceil(32) * 4;
    d.resize(d.len() + (row * size) as usize, 0);
    d
}

/// Un recurso de un `.res`: su cabecera (el tipo y el nombre, numéricos) y
/// sus datos, alineados a cuatro bytes.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for n in [0xFFFF, kind, 0xFFFF, id] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // el idioma
    out.extend_from_slice(&[0u8; 8]); // Version y Characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn res() -> Vec<u8> {
    let mut out = Vec::new();
    // Todo `.res` de 32 bits empieza con un recurso vacío.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for n in [0xFFFFu16, 0, 0xFFFF, 0] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&[0u8; 16]);
    // Las imágenes (RT_ICON) y el grupo que las reúne (RT_GROUP_ICON).
    let mut group = Vec::new();
    for n in [0u16, 1, SIZES.len() as u16] {
        group.extend_from_slice(&n.to_le_bytes());
    }
    for (i, &size) in SIZES.iter().enumerate() {
        let data = image(size);
        let id = i as u16 + 1;
        resource(&mut out, 3, id, 0x1010, &data);
        let side = if size >= 256 { 0 } else { size as u8 };
        group.extend_from_slice(&[side, side, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(data.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut out, 14, 1, 0x1030, &group);
    out
}
