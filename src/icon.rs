//! Imagen compartida por la interfaz, las ventanas y los recursos de Windows.
pub fn rgba(size: u32) -> Vec<u8> {
    let logo = image::load_from_memory(include_bytes!("../packaging/cid.png"))
        .expect("PNG del logo de Cid");
    logo.resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .into_raw()
}
