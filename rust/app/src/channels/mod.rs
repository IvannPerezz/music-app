//! Canales de `window.bc` portados, por grupos (ADR-026). Cada grupo es un módulo.

use serde_json::Value;

use crate::{ChannelResult, Ctx};

mod app;
mod fonts;
pub mod local;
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
    "local-tracks",
    "local-details",
    "local-rescan",
    "local-folders",
    "local-folder-get",
    "local-folder-rename",
    "local-folder-cover-data",
    "local-folder-cover-remove",
    "local-folder-open",
    "local-folder-rescan",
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
        "local-tracks" => local::tracks(ctx),
        "local-details" => local::details(ctx, args),
        "local-rescan" => local::rescan_all(ctx).await,
        "local-folders" => local::folders(ctx),
        "local-folder-get" => local::folder_get(ctx, args),
        "local-folder-rename" => local::folder_rename(ctx, args),
        "local-folder-cover-data" => local::folder_cover_data(ctx, args),
        "local-folder-cover-remove" => local::folder_cover_remove(ctx, args),
        "local-folder-open" => local::folder_open(ctx, args),
        "local-folder-rescan" => local::folder_rescan(ctx, args).await,
        _ => return None,
    })
}
