//! Grupo «Ajustes» (`main.js`, `src/settings.js`).

use serde_json::Value;

use crate::{js, settings, ChannelResult, Ctx};

/// `settings-get`.
pub fn get(ctx: &Ctx) -> ChannelResult {
    Ok(ctx.settings().all())
}

/// `settings-defaults`.
pub fn defaults() -> ChannelResult {
    Ok(Value::Object(settings::defaults().clone()))
}

/// `lyrics-providers`.
pub fn lyrics_providers() -> ChannelResult {
    Ok(settings::lyrics_providers().clone())
}

/// `settings-set`: guarda y avisa a la app de lo que cambió (Discord, idioma de YouTube, bandeja,
/// carpetas locales…: cada grupo lo atiende en `Host::settings_changed`).
pub fn set(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let patch = args.first().cloned().unwrap_or(Value::Null);
    let (before, next) = {
        let mut s = ctx.settings();
        let before = s.all();
        let next = s.set(&patch);
        (before, next)
    };
    // `'discordRpc' in patch` lanza si el parche no es un objeto, después de guardarlo.
    if !matches!(patch, Value::Object(_) | Value::Array(_)) {
        return Err(format!(
            "Cannot use 'in' operator to search for 'discordRpc' in {}",
            js::to_display(&patch)
        ));
    }
    ctx.host.settings_changed(&patch, &before);
    if let Some(on) = patch.get("discordRpc") {
        ctx.discord.set_enabled(js::truthy(on));
    }
    // `applyYtConfig()` al cambiar el idioma o la región de YouTube Music.
    if !ctx.mock && (patch.get("language").is_some() || patch.get("region").is_some()) {
        let c = ctx.clone();
        tokio::spawn(async move { super::youtube::configure(&c).await });
    }
    super::local::settings_changed(ctx, &patch, &before);
    Ok(next)
}
