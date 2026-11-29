//! Lo que `nativeImage` hace con las portadas: recortar al cuadrado centrado, reducir y JPEG 90.
//! Los bytes no son los de Chromium (otro codificador), solo el resultado visual.

/// `None` si la imagen no se puede leer (JPG, PNG, WebP, BMP, GIF).
pub fn square_jpeg(bytes: &[u8], max_side: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let mut img = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    if side > max_side {
        img = img.resize_exact(max_side, max_side, image::imageops::FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    img.to_rgb8().write_with_encoder(enc).ok()?;
    Some(out)
}
