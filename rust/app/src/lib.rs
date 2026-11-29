//! Backend de BitChord en Rust (rust/DECISIONS.md: ADR-001, ADR-008, ADR-024).
//!
//! `dispatch` responde cada canal de `window.bc` con el mismo sobre que `wrap()` en `main.js`:
//! `{ok: true, data}` o `{ok: false, error}`. Los canales que aún no están portados responden
//! `{ok: false, error: "no portado: <canal>"}`; `ipc-replay` los cuenta como fallback.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub mod channels;

/// Prefijo del error de un canal sin portar.
pub const NOT_PORTED: &str = "no portado: ";

/// Estado compartido por todos los canales.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// Carpeta de datos: `BITCHORD_USERDATA` o `%APPDATA%\BitChord` (ADR-009).
    pub user_data: PathBuf,
    /// Modo mock: `BITCHORD_MOCK=1` (ADR-012).
    pub mock: bool,
}

impl Ctx {
    pub fn from_env() -> Self {
        let user_data = std::env::var_os("BITCHORD_USERDATA")
            .map(PathBuf::from)
            .unwrap_or_else(default_user_data);
        Self {
            user_data,
            mock: std::env::var("BITCHORD_MOCK").as_deref() == Ok("1"),
        }
    }

    pub fn with_user_data(user_data: impl AsRef<Path>, mock: bool) -> Self {
        Self {
            user_data: user_data.as_ref().to_path_buf(),
            mock,
        }
    }
}

/// `%APPDATA%\BitChord`, como `app.getPath('userData')` de Electron con `app.setName('BitChord')`.
fn default_user_data() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("BitChord")
}

/// Resultado de un canal antes de envolverlo.
pub type ChannelResult = Result<Value, String>;

/// Responde un canal de `window.bc` con el sobre de `wrap()`.
pub async fn dispatch(ctx: &Ctx, ch: &str, args: &[Value]) -> Value {
    match channels::handle(ctx, ch, args).await {
        Some(Ok(data)) => json!({ "ok": true, "data": data }),
        Some(Err(error)) => json!({ "ok": false, "error": error }),
        None => json!({ "ok": false, "error": format!("{NOT_PORTED}{ch}") }),
    }
}

/// `true` si el canal ya tiene port en Rust.
pub fn is_ported(ch: &str) -> bool {
    channels::PORTED.contains(&ch)
}
