//! Port de `src/updater.js`: buscar versiones nuevas en las releases de GitHub (igual que el JS) y
//! los datos de prueba del modo mock. Descargar e instalar de verdad no se porta: el instalador de
//! las releases es el de Electron, y la app de Tauri se actualizará con `tauri-plugin-updater`
//! (ADR-020) cuando se decida cómo se publica. Hasta entonces esos dos canales son «no portado».

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::{http, i18n, js};

pub const REPO: &str = "IvannPerezz/music-app";
const UA: &str = "BitChord-Desktop (updater)";

/// `compare(a, b)`: 1 si `a` es más nueva, -1 si más vieja, 0 si igual («0.6.55.2», cualquier
/// número de partes).
pub fn compare(a: &str, b: &str) -> i32 {
    let parts = |s: &str| -> Vec<f64> {
        s.split('.')
            .map(|x| js::parse_int(x).filter(|n| *n != 0.0).unwrap_or(0.0))
            .collect()
    };
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let d = pa.get(i).copied().unwrap_or(0.0) - pb.get(i).copied().unwrap_or(0.0);
        if d != 0.0 {
            return if d > 0.0 { 1 } else { -1 };
        }
    }
    0
}

#[derive(Clone)]
struct Latest {
    version: String,
    size: Value,
}

/// `latest` y `ready` del módulo.
#[derive(Default)]
pub struct Updater {
    latest: Mutex<Option<Latest>>,
    ready: Mutex<Option<std::path::PathBuf>>,
}

impl Updater {
    /// `check(current)`.
    pub async fn check(&self, current: &str, lang: &str, mock: bool) -> Result<Value, String> {
        if mock {
            return Ok(self.mock_check(current));
        }
        let api = std::env::var("BITCHORD_GITHUB_API")
            .unwrap_or_else(|_| "https://api.github.com".into());
        let r = http::get(
            &format!("{api}/repos/{REPO}/releases?per_page=30"),
            &[
                ("Accept", "application/vnd.github+json"),
                ("User-Agent", UA),
            ],
            Duration::from_secs(10),
        )
        .await
        .ok_or("fetch failed")?;
        if r.status == 404 {
            return Ok(json!({ "available": false, "current": current }));
        }
        if !r.ok() {
            return Err(i18n::tr(
                lang,
                "GitHub respondió {s} al buscar actualizaciones.",
                Some(&[("s", r.status.to_string())]),
            ));
        }
        let list = r.json().ok_or("Unexpected token in JSON")?;
        let mut newer: Vec<(Value, String, Option<Value>)> = list
            .as_array()
            .ok_or("(intermediate value).filter is not a function")?
            .iter()
            .filter(|x| !js::truthy(&x["draft"]) && !js::truthy(&x["prerelease"]))
            .map(|x| {
                let tag = if js::truthy(&x["tag_name"]) {
                    js::to_display(&x["tag_name"])
                } else {
                    String::new()
                };
                let version = match tag.as_bytes().first() {
                    Some(b'v' | b'V') => tag[1..].to_owned(),
                    _ => tag,
                };
                let asset = x["assets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|a| {
                        js::to_display(&a["name"])
                            .to_ascii_lowercase()
                            .ends_with(".exe")
                    })
                    .cloned();
                (x.clone(), version, asset)
            })
            .filter(|(_, v, _)| !v.is_empty() && compare(v, current) > 0)
            .collect();
        newer.sort_by(|a, b| compare(&b.1, &a.1).cmp(&0));
        let Some(top) = newer.iter().find(|e| e.2.is_some()) else {
            return Ok(json!({ "available": false, "current": current }));
        };
        let asset = top.2.clone().unwrap_or(Value::Null);
        let changes: Vec<Value> = newer
            .iter()
            .map(|(x, v, _)| json!({ "version": v, "notes": js::trim(&if js::truthy(&x["body"]) { js::to_display(&x["body"]) } else { String::new() }) }))
            .collect();
        let size = if js::truthy(&asset["size"]) {
            asset["size"].clone()
        } else {
            json!(0)
        };
        let page = top.0.get("html_url").cloned();
        if let Ok(mut l) = self.latest.lock() {
            *l = Some(Latest {
                version: top.1.clone(),
                size: size.clone(),
            });
        }
        if let Ok(mut r) = self.ready.lock() {
            if r.as_ref()
                .is_some_and(|p| !p.display().to_string().contains(&format!("-{}.exe", top.1)))
            {
                *r = None;
            }
        }
        let mut out = Map::new();
        out.insert("available".into(), json!(true));
        out.insert("current".into(), json!(current));
        out.insert("version".into(), json!(top.1));
        out.insert("changes".into(), Value::Array(changes));
        out.insert("size".into(), size);
        if let Some(p) = page {
            out.insert("page".into(), p);
        }
        Ok(Value::Object(out))
    }

    /// `mockCheck(current)` (`BITCHORD_MOCK_UPDATE`: 1, una versión; más de 1, tres).
    fn mock_check(&self, current: &str) -> Value {
        let Ok(v) = std::env::var("BITCHORD_MOCK_UPDATE") else {
            return json!({ "available": false, "current": current });
        };
        if v.is_empty() {
            return json!({ "available": false, "current": current });
        }
        let many = js::parse_float(&v) > 1.0;
        let size = 140.0 * 1_048_576.0;
        if let Ok(mut l) = self.latest.lock() {
            *l = Some(Latest {
                version: "9.9.9".into(),
                size: js::num(size),
            });
        }
        let mut changes = vec![
            json!({ "version": "9.9.9", "notes": "- Una novedad de prueba con una explicación que ocupa más de una línea en el\n  archivo de cambios, para ver que se lee entera.\n- Y un arreglo pequeño." }),
        ];
        if many {
            let n6: Vec<String> = (1..=6)
                .map(|i| {
                    format!("- Cambio {i} de la versión anterior, contado con algo de detalle.")
                })
                .collect();
            let n5: Vec<String> = (1..=5).map(|i| format!("- Otro cambio ({i}).")).collect();
            changes.push(json!({ "version": "9.9.8", "notes": n6.join("\n") }));
            changes.push(json!({ "version": "9.9.7", "notes": n5.join("\n") }));
        }
        json!({ "available": true, "current": current, "version": "9.9.9", "changes": changes, "size": js::num(size), "page": "" })
    }

    /// `download(onProgress)`. `None`: la descarga real, sin portar (ADR-020).
    pub async fn download(
        &self,
        lang: &str,
        mock: bool,
        progress: impl Fn(f64, f64),
    ) -> Option<Result<Value, String>> {
        let latest = self.latest.lock().ok().and_then(|l| l.clone());
        let Some(latest) = latest else {
            return Some(Err(i18n::tr(
                lang,
                "Busca antes las actualizaciones.",
                None,
            )));
        };
        if !mock {
            return None;
        }
        // mockDownload: 21 avisos cada 60 ms y un instalador vacío en la carpeta temporal.
        let total = latest.size.as_f64().unwrap_or(0.0);
        let mut got = 0.0;
        while got <= total {
            progress(got.min(total), total);
            tokio::time::sleep(Duration::from_millis(60)).await;
            got += total / 20.0;
        }
        let file = std::env::temp_dir().join("mock-update.exe");
        if let Err(e) = std::fs::write(&file, "") {
            return Some(Err(e.to_string()));
        }
        if let Ok(mut r) = self.ready.lock() {
            *r = Some(file);
        }
        let _ = latest.version;
        Some(Ok(json!(true)))
    }

    /// `install()`. `None`: la instalación real, sin portar (ADR-020).
    pub fn install(&self, lang: &str, mock: bool) -> Option<Result<Value, String>> {
        let ready = self.ready.lock().ok().and_then(|r| r.clone());
        if !ready.as_ref().is_some_and(|p| p.exists()) {
            return Some(Err(i18n::tr(
                lang,
                "Descarga antes la actualización.",
                None,
            )));
        }
        if !mock {
            return None;
        }
        eprintln!(
            "[update] (prueba) se ejecutaría {}",
            ready.map(|p| p.display().to_string()).unwrap_or_default()
        );
        Some(Ok(json!(true)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_like_js() {
        assert_eq!(compare("0.6.70.10", "0.6.70.2"), 1);
        assert_eq!(compare("0.6.70", "0.6.70.0"), 0);
        assert_eq!(compare("0.6.5", "0.6.70.1"), -1);
        assert_eq!(compare("1.x.2", "1.0.1"), 1);
        assert_eq!(compare("", "0"), 0);
    }
}
