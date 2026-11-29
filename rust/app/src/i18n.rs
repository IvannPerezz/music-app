//! `tr()` de `src/i18n.js`: el texto en español es la clave y `renderer/i18n/en.js` da la
//! traducción inglesa. El mismo diccionario que usa la interfaz, leído del propio archivo.

use std::collections::HashMap;
use std::sync::OnceLock;

const EN_JS: &str = include_str!("../../../renderer/i18n/en.js");

/// `en.js` es `export default { "clave": "valor", … };` con comentarios `//` en líneas propias
/// y coma final: se recorta al objeto, se quitan esas líneas y la coma, y se lee como JSON.
fn parse_dict(src: &str) -> HashMap<String, String> {
    let start = src
        .find("export default")
        .and_then(|i| src[i..].find('{').map(|j| i + j));
    let end = src.rfind('}');
    let (Some(start), Some(end)) = (start, end) else {
        return HashMap::new();
    };
    let body: Vec<&str> = src[start..=end]
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect();
    let mut text = body.join("\n");
    if let Some(close) = text.rfind('}') {
        let before = text[..close].trim_end();
        if before.ends_with(',') {
            let comma = before.len() - 1;
            text.replace_range(comma..comma + 1, "");
        }
    }
    serde_json::from_str(&text).unwrap_or_default()
}

fn en() -> &'static HashMap<String, String> {
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    EN.get_or_init(|| parse_dict(EN_JS))
}

/// `tr(s, vars)` con el idioma `lang` (`settings.get('uiLanguage') || 'es'`).
pub fn tr(lang: &str, s: &str, vars: Option<&[(&str, String)]>) -> String {
    let dict = match lang {
        "en" => Some(en()),
        _ => None,
    };
    let mut out = if lang != "es" {
        dict.and_then(|d| d.get(s))
            .filter(|t| !t.is_empty())
            .cloned()
            .unwrap_or_else(|| s.to_owned())
    } else {
        s.to_owned()
    };
    if let Some(vars) = vars {
        out = replace_vars(&out, vars);
    }
    out
}

/// `out.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m))`.
fn replace_vars(s: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if name_len > 0 && after.as_bytes().get(name_len) == Some(&b'}') {
            let name = &after[..name_len];
            match vars.iter().find(|(k, _)| *k == name) {
                Some((_, v)) => out.push_str(v),
                None => out.push_str(&rest[open..open + name_len + 2]),
            }
            rest = &after[name_len + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_loads() {
        assert!(en().len() > 900, "{} entradas", en().len());
        assert_eq!(tr("en", "Apariencia", None), "Appearance");
        assert_eq!(tr("es", "Apariencia", None), "Apariencia");
        assert_eq!(tr("fr", "Apariencia", None), "Apariencia");
        assert_eq!(tr("en", "texto que no está", None), "texto que no está");
    }

    #[test]
    fn vars_like_js() {
        let v = [("t", "Canción".to_string()), ("n", "5".to_string())];
        assert_eq!(
            tr("en", "Mezcla con {t} en {n} s", Some(&v)),
            "Mixing into Canción in 5 s"
        );
        assert_eq!(replace_vars("{x} y {t} {", &v[..1]), "{x} y Canción {");
        assert_eq!(replace_vars("{} {t}", &v[..1]), "{} Canción");
    }
}
