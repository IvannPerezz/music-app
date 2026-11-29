//! Canales de `window.bc` portados, por grupos (ADR-026). Cada grupo es un módulo.

use serde_json::Value;

use crate::{ChannelResult, Ctx};

mod app;
mod fonts;
mod settings;

/// Canales con port en Rust. Un canal entra aquí solo cuando sus grabaciones coinciden (o, si no
/// tiene grabaciones, cuando sus tests cubren cada camino del original).
pub const PORTED: &[&str] = &[
    "gpu-start",
    "app-relaunch",
    "settings-get",
    "settings-set",
    "settings-defaults",
    "lyrics-providers",
    "font-status",
    "font-import",
    "font-faces",
];

/// `None`: el canal no está portado.
pub async fn handle(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    Some(match ch {
        "gpu-start" => app::gpu_start(ctx),
        "app-relaunch" => app::relaunch(ctx),
        "settings-get" => settings::get(ctx),
        "settings-set" => settings::set(ctx, args),
        "settings-defaults" => settings::defaults(),
        "lyrics-providers" => settings::lyrics_providers(),
        "font-status" => fonts::status(ctx),
        "font-import" => fonts::import(ctx),
        "font-faces" => fonts::faces(ctx),
        _ => return None,
    })
}
