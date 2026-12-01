//! Backend de BitChord en Rust (rust/DECISIONS.md: ADR-001, ADR-008, ADR-024).
//!
//! `dispatch` responde cada canal de `window.bc` con el mismo sobre que `wrap()` en `main.js`:
//! `{ok: true, data}` o `{ok: false, error}`. Los canales que aún no están portados responden
//! `{ok: false, error: "no portado: <canal>"}`; `ipc-replay` los cuenta como fallback.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

pub mod auth;
pub mod canvas;
pub mod channels;
pub mod collate;
pub mod discord;
pub mod downloads;
pub mod http;
pub mod i18n;
pub mod images;
pub mod js;
pub mod local;
pub mod lyrics;
pub mod media;
pub mod mock_yt;
pub mod mux;
pub mod nodepath;
pub mod os_crypt;
pub mod playlists;
pub mod proxy;
pub mod scrobble;
pub mod settings;
pub mod sources;
pub mod spotify;
pub mod updater;
pub mod webdav;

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
    /// Tras `settings-set`: lo que `main.js` hace con cada clave de la ventana o el sistema
    /// (bandeja, botones de miniatura…). Lo del backend lo hace cada grupo en `settings-set`.
    fn settings_changed(&self, patch: &Value, before: &Value) {
        let _ = (patch, before);
    }
    /// `win.webContents.send(event, payload)`.
    fn emit(&self, event: &str, payload: &Value) {
        let _ = (event, payload);
    }
    /// `shell.openPath(p)`.
    fn open_path(&self, p: &str) {
        let _ = p;
    }
    /// `shell.openExternal(url)`.
    fn open_external(&self, url: &str) {
        let _ = url;
    }
    /// `shell.showItemInFolder(p)`.
    fn show_item_in_folder(&self, p: &str) {
        let _ = p;
    }
    /// `app.quit()` tras `delay_ms`.
    fn quit(&self, delay_ms: u64) {
        let _ = delay_ms;
    }
    /// `auth.login(win)`: la ventana de inicio de sesión de Google (ADR-023), con sus datos en
    /// `data_dir`. `Ok(None)` si se cierra sin sesión. Sin ventanas, «no portado».
    fn login(&self, title: String, data_dir: PathBuf) -> BoxFuture<Result<Option<String>, String>> {
        let _ = (title, data_dir);
        Box::pin(async { Err(format!("{NOT_PORTED}login")) })
    }
    /// Lo que `auth.logout()` hace con `clearStorageData()`: borrar los datos de la ventana de login.
    fn clear_login(&self, data_dir: PathBuf) -> BoxFuture<()> {
        let _ = data_dir;
        Box::pin(async {})
    }
    /// `src/spotify-web.js` (ADR-033): `what` es `signedIn`, `token` (`{fresh, error}`), `login`
    /// (`{title}`), `logout` o `seenOps`; los datos de las ventanas van en `data_dir`. Sin
    /// ventanas, «no portado».
    fn spotify_web(
        &self,
        what: &str,
        data_dir: PathBuf,
        arg: Value,
    ) -> BoxFuture<Result<Value, String>> {
        let _ = (data_dir, arg);
        let what = what.to_owned();
        Box::pin(async move { Err(format!("{NOT_PORTED}spotify {what}")) })
    }
    /// Una función de `src/yt.js` en la ventana oculta de YouTube (ADR-030). Sin ventana (como en
    /// `ipc-replay`), «no portado».
    fn yt_call(&self, name: &str, args: Vec<Value>) -> BoxFuture<Result<Value, String>> {
        let _ = args;
        let name = name.to_owned();
        Box::pin(async move { Err(format!("{NOT_PORTED}{name}")) })
    }
}

/// Un futuro en una caja, para los métodos asíncronos de `Host`.
pub type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;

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
    pub local: Arc<local::Local>,
    pub lyrics: Arc<lyrics::Cache>,
    pub scrobbler: Arc<scrobble::Scrobbler>,
    pub discord: Arc<discord::Discord>,
    pub webdav: Arc<webdav::WebDav>,
    pub downloads: Arc<downloads::Downloads>,
    pub updater: Arc<updater::Updater>,
    pub playlists: Arc<playlists::Playlists>,
    pub auth: Arc<auth::Auth>,
    pub sources: Arc<sources::Sources>,
    pub spotify: Arc<spotify::Spotify>,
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
        let local = local::Local::load(&user_data);
        let webdav = webdav::WebDav::load(&user_data);
        let downloads = downloads::Downloads::load(&user_data);
        let user_data_for_new = user_data.clone();
        Self {
            user_data,
            mock,
            test_export: None,
            version: version(),
            settings: Arc::new(Mutex::new(settings)),
            local: Arc::new(local),
            lyrics: Arc::new(lyrics::Cache::default()),
            scrobbler: Arc::new(scrobble::Scrobbler::default()),
            discord: Arc::new(discord::Discord::default()),
            webdav: Arc::new(webdav),
            downloads: Arc::new(downloads),
            updater: Arc::new(updater::Updater::default()),
            playlists: Arc::new(playlists::Playlists::new(&user_data_for_new)),
            auth: Arc::new(auth::Auth::new(&user_data_for_new)),
            sources: Arc::new(sources::Sources::default()),
            spotify: Arc::new(spotify::Spotify::load(&user_data_for_new, mock)),
            host,
        }
    }

    pub fn settings(&self) -> MutexGuard<'_, settings::Settings> {
        // Un pánico con el candado tomado no deja datos a medias: `set` reemplaza el mapa entero.
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `tr()` de `src/i18n.js` con el idioma de la interfaz actual.
    pub fn tr(&self, s: &str) -> String {
        i18n::tr(&self.lang(), s, None)
    }

    /// `settings.get('uiLanguage') || 'es'`.
    pub fn lang(&self) -> String {
        let lang = self.settings().get("uiLanguage");
        js::truthy_str(&lang).unwrap_or("es").to_owned()
    }
}

/// `%APPDATA%\BitChord`, como `app.getPath('userData')` de Electron con `app.setName('BitChord')`.
fn default_user_data() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("BitChord")
}

/// Lo que `main.js` hace al arrancar, una vez cargado todo: vigilar las carpetas locales y, si
/// hay, volver a escanearlas a los 4 s (`rescan_later`).
pub fn startup(ctx: &Ctx, rescan_later: bool) {
    let discord_on = js::truthy(&ctx.settings().get("discordRpc"));
    ctx.discord.set_enabled(discord_on);
    if !ctx.mock {
        let c = ctx.clone();
        tokio::spawn(async move { channels::youtube::configure(&c).await });
    }
    if rescan_later {
        // El servidor de audio e imágenes (en ipc-replay no hace falta).
        let c = ctx.clone();
        tokio::spawn(async move {
            if let Err(e) = proxy::start(c).await {
                eprintln!("[proxy] no arranca: {e}");
            }
        });
    }
    spotify::start_auto(ctx);
    channels::local::apply_watch(ctx);
    let has_folders = ctx
        .settings()
        .get("localFolders")
        .as_array()
        .is_some_and(|a| !a.is_empty());
    if rescan_later && has_folders {
        let c = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            channels::local::rescan(&c, None).await;
        });
    }
}

/// `ipcRenderer.send` (`player-state`, `set-progress`): lo que `main.js` hace en `ipcMain.on`
/// que es del backend. Lo de la ventana (título, botones de miniatura…) lo hace `main.rs`.
pub fn send(ctx: &Ctx, ch: &str, arg: &serde_json::Value) {
    if ch == "player-state" {
        ctx.discord.update(arg);
        scrobble::tick(ctx, arg);
    }
}

/// Resultado de un canal antes de envolverlo.
pub type ChannelResult = Result<Value, String>;

/// `undefined` como resultado de un canal: el sobre sale sin `data` (`JSON.stringify` la quita).
pub fn undefined() -> Value {
    json!({ "$undefined": true })
}

fn is_undefined(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|m| m.len() == 1 && m.get("$undefined") == Some(&Value::Bool(true)))
}

/// Responde un canal de `window.bc` con el sobre de `wrap()`.
pub async fn dispatch(ctx: &Ctx, ch: &str, args: &[Value]) -> Value {
    match channels::handle(ctx, ch, args).await {
        Some(Ok(data)) if is_undefined(&data) => json!({ "ok": true }),
        Some(Ok(data)) => json!({ "ok": true, "data": data }),
        Some(Err(error)) => json!({ "ok": false, "error": error }),
        None => json!({ "ok": false, "error": format!("{NOT_PORTED}{ch}") }),
    }
}

/// `true` si el canal ya tiene port en Rust.
pub fn is_ported(ch: &str) -> bool {
    channels::PORTED.contains(&ch)
}

/// Los bytes de un argumento: `{"$bytes": base64}` (lo que manda el shim) o un array de números.
pub fn value_bytes(v: &Value) -> Vec<u8> {
    use base64::Engine as _;
    match v {
        Value::Object(m) => m
            .get("$bytes")
            .and_then(Value::as_str)
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .unwrap_or_default(),
        Value::Array(a) => a.iter().map(|x| x.as_u64().unwrap_or(0) as u8).collect(),
        _ => Vec::new(),
    }
}

/// `{"$bytes": "<base64>"}`: cómo viajan los bytes por el puente (ver `shim.js`).
pub fn bytes_value(b: &[u8]) -> Value {
    use base64::Engine as _;
    json!({ "$bytes": base64::engine::general_purpose::STANDARD.encode(b) })
}
