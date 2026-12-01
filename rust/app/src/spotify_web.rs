//! `src/spotify-web.js` en Tauri (ADR-033): el inicio de sesión en la página de Spotify y el token
//! del reproductor web, leído de sus propias peticiones en una ventana oculta. WebView2 tal cual,
//! sin cambiar la identidad; los datos van en `spotify-login/` (la partición `persist:spotify` de
//! Electron), compartidos por las dos ventanas.
//!
//! Electron lee las cabeceras con `session.webRequest`; aquí, con el evento `WebResourceRequested`
//! de WebView2 en la ventana oculta: el `Authorization` de las llamadas a `*.spotify.com`, su
//! `client-token` y las consultas GraphQL que hace la página (`seenOps`).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

const LOGIN: &str = "spotify-login";
const PLAYER: &str = "spotify";
/// Los tokens del reproductor web duran una hora.
const TOKEN_TTL_MS: f64 = 40.0 * 60e3;
const LOGIN_URL: &str =
    "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";

type TokenTx = tokio::sync::mpsc::UnboundedSender<(String, Option<String>)>;

#[derive(Default)]
pub struct SpotifyWeb {
    /// `(bearer, clientToken, hasta)`.
    tokens: Mutex<Option<(String, Option<String>, f64)>>,
    harvesting: tokio::sync::Mutex<()>,
    seen_ops: Arc<Mutex<Map<String, Value>>>,
    on_token: Arc<Mutex<Option<TokenTx>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> f64 {
    bitchord::js::now_ms()
}

fn hidden_app() -> bool {
    std::env::var("BITCHORD_HIDE_WINDOW").as_deref() == Ok("1")
        && std::env::var_os("BITCHORD_LOGIN_VISIBLE").is_none()
}

/// `signedIn()`: hay cookie `sp_dc` con valor.
async fn has_session(w: &WebviewWindow) -> bool {
    let w = w.clone();
    // `cookies()` se bloquea si se llama desde el hilo de la ventana.
    let all = tauri::async_runtime::spawn_blocking(move || w.cookies().unwrap_or_default()).await;
    all.unwrap_or_default()
        .iter()
        .any(|c| c.name() == "sp_dc" && !c.value().is_empty())
}

impl SpotifyWeb {
    /// La ventana oculta del reproductor web (en blanco mientras no hace falta).
    fn player(&self, app: &AppHandle, dir: &Path) -> Result<WebviewWindow, String> {
        if let Some(w) = app.get_webview_window(PLAYER) {
            return Ok(w);
        }
        let blank = WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?);
        let w = WebviewWindowBuilder::new(app, PLAYER, blank)
            .data_directory(dir.to_path_buf())
            .inner_size(1000.0, 700.0)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
        watch(&w, self.on_token.clone(), self.seen_ops.clone());
        Ok(w)
    }

    pub async fn signed_in(&self, app: &AppHandle, dir: &Path) -> Result<bool, String> {
        Ok(has_session(&self.player(app, dir)?).await)
    }

    pub fn seen_ops(&self) -> Value {
        Value::Object(lock(&self.seen_ops).clone())
    }

    /// `token({ fresh })`: el del reproductor web, cargándolo en la ventana oculta si hace falta.
    pub async fn token(
        &self,
        app: &AppHandle,
        dir: &Path,
        fresh: bool,
        no_answer: String,
    ) -> Result<Value, String> {
        let _turn = self.harvesting.lock().await;
        if let Some((b, c, until)) = lock(&self.tokens).clone() {
            if !fresh && until > now_ms() {
                return Ok(json!({ "bearer": b, "clientToken": c }));
            }
        }
        let w = self.player(app, dir)?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&self.on_token) = Some(tx);
        let url = "https://open.spotify.com/"
            .parse()
            .map_err(|e| format!("{e}"))?;
        let _ = w.navigate(url);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut grace: Option<tokio::time::Instant> = None;
        let mut found: Option<(String, Option<String>)> = None;
        loop {
            let until = grace.map_or(deadline, |g| g.min(deadline));
            match tokio::time::timeout_at(until, rx.recv()).await {
                Ok(Some((bearer, client))) => {
                    // La primera petición puede llegar antes que el client token: se espera un poco
                    // a una con los dos.
                    let client = client.or_else(|| found.as_ref().and_then(|f| f.1.clone()));
                    let done = client.is_some();
                    found = Some((bearer, client));
                    if done {
                        break;
                    }
                    grace.get_or_insert(tokio::time::Instant::now() + Duration::from_millis(2500));
                }
                Ok(None) | Err(_) => break,
            }
        }
        *lock(&self.on_token) = None;
        // (Unos segundos más abierta, para que las consultas de la página enseñen sus hashes.)
        let ok = found.is_some();
        let w2 = w.clone();
        tauri::async_runtime::spawn(async move {
            if ok {
                tokio::time::sleep(Duration::from_secs(8)).await;
            }
            if let Ok(u) = "about:blank".parse() {
                let _ = w2.navigate(u);
            }
        });
        let (bearer, client) = found.ok_or(no_answer)?;
        *lock(&self.tokens) = Some((bearer.clone(), client.clone(), now_ms() + TOKEN_TTL_MS));
        Ok(json!({ "bearer": bearer, "clientToken": client }))
    }

    /// `login()`: la página de Spotify; `true` en cuanto se llega al reproductor con sesión.
    pub async fn login(&self, app: &AppHandle, dir: &Path, title: &str) -> Result<bool, String> {
        if let Some(w) = app.get_webview_window(LOGIN) {
            let _ = w.destroy();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        let done = Arc::new(Mutex::new(Some(tx)));
        let finish = |d: &Arc<Mutex<Option<tokio::sync::oneshot::Sender<bool>>>>, v: bool| {
            if let Some(tx) = lock(d).take() {
                let _ = tx.send(v);
            }
        };
        let (d2, d3) = (done.clone(), done.clone());
        let handle = app.clone();
        let blank = WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?);
        let mut b = WebviewWindowBuilder::new(app, LOGIN, blank)
            .title(title)
            .inner_size(480.0, 760.0)
            .data_directory(dir.to_path_buf())
            .visible(!hidden_app())
            // Las ventanas que abre la página (Google, Facebook, Apple) se cargan en esta misma.
            .on_new_window(move |url, _| {
                if let Some(w) = handle.get_webview_window(LOGIN) {
                    let _ = w.navigate(url);
                }
                NewWindowResponse::Deny
            })
            .on_page_load(move |w, p| {
                if p.event() != PageLoadEvent::Finished
                    || !p.url().as_str().starts_with("https://open.spotify.com")
                {
                    return;
                }
                let done = d2.clone();
                let Some(win) = w.app_handle().get_webview_window(LOGIN) else {
                    return;
                };
                tauri::async_runtime::spawn(async move {
                    if has_session(&win).await {
                        eprintln!("[spotify] sesión iniciada");
                        finish(&done, true);
                        let _ = win.destroy();
                    }
                });
            });
        if let Some(main) = app
            .get_webview_window("main")
            .filter(|m| m.is_visible().unwrap_or(false))
        {
            b = b.parent(&main).map_err(|e| e.to_string())?;
        }
        let w = b.build().map_err(|e| e.to_string())?;
        w.on_window_event(move |e| {
            if let WindowEvent::Destroyed = e {
                finish(&d3, false);
            }
        });
        // `s.clearStorageData()` antes de cargar la página: se entra de cero.
        let w2 = w.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || w2.clear_all_browsing_data()).await;
        let url = LOGIN_URL.parse().map_err(|e| format!("{e}"))?;
        w.navigate(url).map_err(|e| e.to_string())?;
        let ok = rx.await.unwrap_or(false);
        if ok {
            *lock(&self.tokens) = None;
        }
        Ok(ok)
    }

    /// `logout()`.
    pub async fn logout(&self, app: &AppHandle, dir: &Path) -> Result<(), String> {
        *lock(&self.tokens) = None;
        let w = self.player(app, dir)?;
        let _ = tauri::async_runtime::spawn_blocking(move || w.clear_all_browsing_data()).await;
        Ok(())
    }
}

/// `true` si `host` es `spotify.com` o un subdominio.
fn is_spotify(host: &str) -> bool {
    host == "spotify.com" || host.ends_with(".spotify.com")
}

/// `noteOp(d)`: `operationName` → `sha256Hash` de una consulta GraphQL (por URL o por cuerpo).
fn note_op(url: &url::Url, body: Option<&[u8]>, ops: &Mutex<Map<String, Value>>) {
    let q = |k: &str| {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    let (name, hash) = match q("operationName") {
        Some(n) => {
            let ext: Value = serde_json::from_str(&q("extensions").unwrap_or("{}".into()))
                .unwrap_or(Value::Null);
            (
                Some(n),
                ext["persistedQuery"]["sha256Hash"]
                    .as_str()
                    .map(str::to_owned),
            )
        }
        None => {
            let j: Value = body
                .and_then(|b| serde_json::from_slice(b).ok())
                .unwrap_or(Value::Null);
            let name = j["operationName"].as_str().map(str::to_owned);
            (
                name,
                j["extensions"]["persistedQuery"]["sha256Hash"]
                    .as_str()
                    .map(str::to_owned),
            )
        }
    };
    if let (Some(n), Some(h)) = (name, hash) {
        lock(ops).insert(n, json!(h));
    }
}

/// Escucha las peticiones de la ventana oculta: los tokens y las consultas del reproductor web.
#[cfg(windows)]
fn watch(
    w: &WebviewWindow,
    on_token: Arc<Mutex<Option<TokenTx>>>,
    ops: Arc<Mutex<Map<String, Value>>>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2WebResourceRequest, ICoreWebView2_8, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    };
    use webview2_com::{take_pwstr, WebResourceRequestedEventHandler};
    use windows_core::{Interface, PWSTR};

    fn header(req: &ICoreWebView2WebResourceRequest, name: &str) -> Option<String> {
        let name = webview2_com::CoTaskMemPWSTR::from(name);
        let mut v = PWSTR::null();
        // SAFETY: `GetHeader` escribe una cadena de CoTaskMem que `take_pwstr` libera.
        unsafe {
            req.Headers()
                .ok()?
                .GetHeader(*name.as_ref().as_pcwstr(), &mut v)
                .ok()?
        };
        Some(take_pwstr(v)).filter(|s| !s.is_empty())
    }

    fn body(req: &ICoreWebView2WebResourceRequest) -> Option<Vec<u8>> {
        // SAFETY: lectura de un IStream de la petición, con un búfer nuestro y su tamaño.
        unsafe {
            let s = req.Content().ok()?;
            let mut out = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let mut n = 0u32;
                let hr = s.Read(
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    Some(&mut n as *mut u32),
                );
                if hr.is_err() || n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
            }
            Some(out)
        }
    }

    let _ = w.with_webview(move |pw| {
        // SAFETY: llamadas COM a la vista de esta ventana, en su propio hilo (`with_webview`).
        unsafe {
            let Ok(core) = pw.controller().CoreWebView2() else {
                return;
            };
            if let Ok(c8) = core.cast::<ICoreWebView2_8>() {
                let _ = c8.SetIsMuted(true);
            }
            let _ = core.AddWebResourceRequestedFilter(
                windows_core::w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            );
            let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(req) = args.and_then(|a| a.Request().ok()) else {
                    return Ok(());
                };
                let mut uri = PWSTR::null();
                if req.Uri(&mut uri).is_err() {
                    return Ok(());
                }
                let Ok(url) = url::Url::parse(&take_pwstr(uri)) else {
                    return Ok(());
                };
                let host = url.host_str().unwrap_or_default().to_owned();
                if host == "api-partner.spotify.com" && url.path().starts_with("/pathfinder/") {
                    note_op(&url, body(&req).as_deref(), &ops);
                }
                // Las llamadas del propio reproductor llevan su token: ese es el que usa BitChord.
                let auth = header(&req, "Authorization");
                if let Some(bearer) = auth.as_deref().and_then(|a| a.strip_prefix("Bearer ")) {
                    if is_spotify(&host) {
                        if let Some(tx) = lock(&on_token).as_ref() {
                            let _ = tx.send((bearer.to_owned(), header(&req, "client-token")));
                        }
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = core.add_WebResourceRequested(&handler, &mut token);
        }
    });
}

#[cfg(not(windows))]
fn watch(_: &WebviewWindow, _: Arc<Mutex<Option<TokenTx>>>, _: Arc<Mutex<Map<String, Value>>>) {}
