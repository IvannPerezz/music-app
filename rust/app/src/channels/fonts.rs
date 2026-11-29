//! Port de `src/fonts.js`: SF Pro Display desde los archivos del propio usuario (la licencia de
//! Apple no deja incluirla), copiada a `<userData>/fonts/sf-pro-display`.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::{bytes_value, ChannelResult, Ctx};

const WEIGHTS: [(&str, u32); 9] = [
    ("ULTRALIGHT", 100),
    ("THIN", 200),
    ("LIGHT", 300),
    ("REGULAR", 400),
    ("MEDIUM", 500),
    ("SEMIBOLD", 600),
    ("BOLD", 700),
    ("HEAVY", 800),
    ("BLACK", 900),
];

/// `/^SF-?PRO-?DISPLAY-?(PESO)(ITALIC)?\.(OTF|TTF)$/i`: el peso y si es cursiva.
/// Sin la bandera `u`, `/i` solo pliega ASCII, así que se compara en mayúsculas ASCII.
fn parse_name(name: &str) -> Option<(u32, bool)> {
    let up = name.to_ascii_uppercase();
    let rest = up.strip_prefix("SF")?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let rest = rest.strip_prefix("PRO")?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let rest = rest.strip_prefix("DISPLAY")?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let stem = rest
        .strip_suffix(".OTF")
        .or_else(|| rest.strip_suffix(".TTF"))?;
    let (stem, italic) = match stem.strip_suffix("ITALIC") {
        // «ITALIC» solo cuenta como sufijo si antes queda un peso entero.
        Some(w) if WEIGHTS.iter().any(|(n, _)| *n == w) => (w, true),
        _ => (stem, false),
    };
    WEIGHTS
        .iter()
        .find(|(n, _)| *n == stem)
        .map(|(_, w)| (*w, italic))
}

fn dir(ctx: &Ctx) -> PathBuf {
    ctx.user_data.join("fonts").join("sf-pro-display")
}

/// `list(folder)`: los archivos de SF Pro Display de la carpeta, en el orden del sistema.
fn list(folder: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| parse_name(f).is_some())
        .collect()
}

fn installed(ctx: &Ctx) -> bool {
    !list(&dir(ctx)).is_empty()
}

/// `defaultFolder()`: «sf-pro-display» en el Escritorio, si tiene los archivos.
fn default_folder(ctx: &Ctx) -> Option<PathBuf> {
    let p = ctx.host.desktop_dir()?.join("sf-pro-display");
    (!list(&p).is_empty()).then_some(p)
}

fn import_from(ctx: &Ctx, folder: &Path) -> ChannelResult {
    let files = list(folder);
    if files.is_empty() {
        return Err(ctx.tr("En esa carpeta no hay archivos de SF Pro Display (.otf o .ttf)."));
    }
    let to = dir(ctx);
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    for f in &files {
        std::fs::copy(folder.join(f), to.join(f.to_uppercase())).map_err(|e| e.to_string())?;
    }
    Ok(json!(files.len()))
}

/// `syncNew()`: pesos añadidos después a la carpeta del Escritorio.
fn sync_new(ctx: &Ctx) {
    let Some(from) = default_folder(ctx) else {
        return;
    };
    if !installed(ctx) {
        return;
    }
    let to = dir(ctx);
    let have: Vec<String> = list(&to).iter().map(|f| f.to_uppercase()).collect();
    for f in list(&from) {
        if !have.contains(&f.to_uppercase()) {
            let _ = std::fs::copy(from.join(&f), to.join(f.to_uppercase()));
        }
    }
}

/// `font-status`.
pub fn status(ctx: &Ctx) -> ChannelResult {
    Ok(json!({
        "installed": installed(ctx),
        "found": default_folder(ctx).map(|p| p.display().to_string()),
    }))
}

/// `font-import`: la carpeta del Escritorio o, si no está, la que elija el usuario (0 si cancela).
pub fn import(ctx: &Ctx) -> ChannelResult {
    let folder = match default_folder(ctx) {
        Some(f) => f,
        None => match ctx
            .host
            .pick_folder(&ctx.tr("Carpeta con los archivos de SF Pro Display"))
        {
            Some(f) => f,
            None => return Ok(json!(0)),
        },
    };
    import_from(ctx, &folder)
}

/// `font-faces`: cada archivo con su peso, estilo y bytes.
pub fn faces(ctx: &Ctx) -> ChannelResult {
    sync_new(ctx);
    let d = dir(ctx);
    let mut out = Vec::new();
    for f in list(&d) {
        let Some((weight, italic)) = parse_name(&f) else {
            continue;
        };
        let data = std::fs::read(d.join(&f)).map_err(|e| e.to_string())?;
        out.push(json!({ "weight": weight, "style": if italic { "italic" } else { "normal" }, "data": bytes_value(&data) }));
    }
    Ok(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_like_the_regex() {
        assert_eq!(parse_name("SF-Pro-Display-Regular.otf"), Some((400, false)));
        assert_eq!(parse_name("SFProDisplay-BoldItalic.OTF"), Some((700, true)));
        assert_eq!(
            parse_name("sf-pro-display-ultralightitalic.ttf"),
            Some((100, true))
        );
        assert_eq!(parse_name("SF-Pro-Display-Italic.otf"), None);
        assert_eq!(parse_name("SF-Pro-Text-Regular.otf"), None);
        assert_eq!(parse_name("SF--Pro-Display-Regular.otf"), None);
        assert_eq!(parse_name("SF-Pro-Display-Regular.woff"), None);
        assert_eq!(parse_name("SF-Pro-Display-Regular.otf.bak"), None);
        // `/i` sin `u`: la «ſ» (s larga) no se pliega a «S».
        assert_eq!(parse_name("ſF-Pro-Display-Regular.otf"), None);
    }
}
