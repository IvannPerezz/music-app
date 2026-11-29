//! Canales de `window.bc` portados, por grupos (ADR-026). Cada grupo es un módulo.

use serde_json::Value;

use crate::{ChannelResult, Ctx};

mod app;

/// Canales con port en Rust. Un canal entra aquí solo cuando sus grabaciones coinciden.
pub const PORTED: &[&str] = &["gpu-start"];

/// `None`: el canal no está portado.
pub async fn handle(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    let _ = args;
    Some(match ch {
        "gpu-start" => app::gpu_start(ctx),
        _ => return None,
    })
}
