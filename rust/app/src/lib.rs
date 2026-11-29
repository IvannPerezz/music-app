//! Backend de BitChord en Rust (rust/DECISIONS.md: ADR-001, ADR-008, ADR-024).
//!
//! `dispatch` responde cada canal de `window.bc` con el mismo sobre que `wrap()` en `main.js`:
//! `{ok: true, data}` o `{ok: false, error}`. Los canales que aún no están portados responden
//! `{ok: false, error: "no portado: <canal>"}`; `ipc-replay` los cuenta como fallback.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

pub mod channels;
pub mod i18n;
pub mod js;
pub mod settings;

/// Prefijo del error de un canal sin portar.
pub const NOT_PORTED: &str = "no portado: ";

/// La versión de BitChord: la de `package.json`, como `VERSION` en `main.js`.
pub fn version() -> String {
    serde_json::from_str::<Value>(include_str!("../../../package.json"))
        .ok()
        .and_then(|v| v["version"].as_str().map(str::to_owned))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// Lo que los canales piden a la app (ventanas, diálogos, reinicio). `ipc-replay` usa `NullHost`.
pub trait Host: Send + Sync {
    /// Diálogo «elegir carpeta». `None` si se cancela.
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;
    /// `app.relaunch(); app.exit(0)` tras `delay_ms`.
    fn relaunch(&self, delay_ms: u64);
    /// `app.getPath('desktop')`.
    fn desktop_dir(&self) -> Option<PathBuf> {
        desktop_dir()
    }
    /// Tras `settings-set`: lo que `main.js` hace con cada clave (Discord, bandeja, carpetas…).
    fn settings_changed(&self, patch: &Value, before: &Value) {
        let _ = (patch, before);
    }
}

/// Sin ventanas: los diálogos se cancelan y el reinicio no hace nada.
pub struct NullHost;

impl Host for NullHost {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
    fn relaunch(&self, _delay_ms: u64) {}
}

/// El Escritorio de Windows (carpeta conocida `FOLDERID_Desktop`, aunque esté en OneDrive).
pub fn desktop_dir() -> Option<PathBuf> {
    dirs::desktop_dir()
}

/// Estado compartido por todos los canales.
#[derive(Clone)]
pub struct Ctx {
    /// Carpeta de datos: `BITCHORD_USERDATA` o `%APPDATA%\BitChord` (ADR-009).
    pub user_data: PathBuf,
    /// Modo mock: `BITCHORD_MOCK=1` (ADR-012).
    pub mock: bool,
    /// `BITCHORD_TEST_EXPORT`: archivo de la copia de configuración sin diálogo (pruebas).
    pub test_export: Option<PathBuf>,
    pub version: String,
    settings: Arc<Mutex<settings::Settings>>,
    pub host: Arc<dyn Host>,
}

impl Ctx {
    pub fn from_env(host: Arc<dyn Host>) -> Self {
        let user_data = std::env::var_os("BITCHORD_USERDATA")
            .map(PathBuf::from)
            .unwrap_or_else(default_user_data);
        let mock = std::env::var("BITCHORD_MOCK").as_deref() == Ok("1");
        let mut ctx = Self::new(&user_data, mock, host);
        ctx.test_export = std::env::var_os("BITCHORD_TEST_EXPORT").map(PathBuf::from);
        ctx
    }

    /// Carga `settings.json` de `user_data`, como `settings.load(userData)` al arrancar.
    pub fn new(user_data: impl AsRef<Path>, mock: bool, host: Arc<dyn Host>) -> Self {
        let user_data = user_data.as_ref().to_path_buf();
        let settings = settings::Settings::load(&user_data);
        Self {
            user_data,
            mock,
            test_export: None,
            version: version(),
            settings: Arc::new(Mutex::new(settings)),
            host,
        }
    }

    pub fn settings(&self) -> MutexGuard<'_, settings::Settings> {
        // Un pánico con el candado tomado no deja datos a medias: `set` reemplaza el mapa entero.
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `tr()` de `src/i18n.js` con el idioma de la interfaz actual.
    pub fn tr(&self, s: &str) -> String {
        let lang = self.settings().get("uiLanguage");
        i18n::tr(js::truthy_str(&lang).unwrap_or("es"), s, None)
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

/// `{"$bytes": "<base64>"}`: cómo viajan los bytes por el puente (ver `shim.js`).
pub fn bytes_value(b: &[u8]) -> Value {
    use base64::Engine as _;
    json!({ "$bytes": base64::engine::general_purpose::STANDARD.encode(b) })
}
