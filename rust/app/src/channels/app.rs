//! Canales de la app en sí (`main.js`).

use serde_json::{json, Value};

use crate::{ChannelResult, Ctx};

/// `gpu-start` (`main.js`: `GPU_START`): lo que `settings.json` decía al arrancar.
/// `hardwareAcceleration` y `dedicatedGpu` son `true` salvo que valgan exactamente `false`;
/// un `settings.json` que falta o no es JSON cuenta como `{}`.
pub fn gpu_start(ctx: &Ctx) -> ChannelResult {
    let s: Value = std::fs::read_to_string(ctx.user_data.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let not_false = |k: &str| s.get(k) != Some(&Value::Bool(false));
    Ok(json!({
        "hardwareAcceleration": not_false("hardwareAcceleration"),
        "dedicatedGpu": not_false("dedicatedGpu"),
    }))
}

/// `app-relaunch`: reinicia la app a los 150 ms y responde `true` antes.
pub fn relaunch(ctx: &Ctx) -> ChannelResult {
    ctx.host.relaunch(150);
    Ok(Value::Bool(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx_with(settings: Option<&str>) -> (Ctx, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "bitchord-test-{}-{}",
            std::process::id(),
            rand_suffix()
        ));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        if let Some(s) = settings {
            std::fs::write(dir.join("settings.json"), s).unwrap_or_default();
        }
        (
            Ctx::new(&dir, true, std::sync::Arc::new(crate::NullHost)),
            dir,
        )
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    }

    #[test]
    fn gpu_start_defaults_and_false_only() {
        let cases = [
            (None, true, true),
            (Some("no es json"), true, true),
            (Some(r#"{"hardwareAcceleration": false}"#), false, true),
            (
                Some(r#"{"dedicatedGpu": false, "hardwareAcceleration": 0}"#),
                true,
                false,
            ),
            (Some(r#"{"dedicatedGpu": "false"}"#), true, true),
        ];
        for (settings, hw, gpu) in cases {
            let (ctx, dir) = ctx_with(settings);
            let v = gpu_start(&ctx).unwrap_or(Value::Null);
            assert_eq!(
                v,
                json!({ "hardwareAcceleration": hw, "dedicatedGpu": gpu }),
                "{settings:?}"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
