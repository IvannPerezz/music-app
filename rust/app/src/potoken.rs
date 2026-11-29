//! Port de `src/potoken.js`: PO tokens con BotGuard en una ventana oculta (como el prototipo de
//! ADR-014). Las dos peticiones al servicio (Create, GenerateIT) se hacen desde aquí; la página
//! `assets/po_token.html` (servida por `bcyt`) solo ejecuta BotGuard.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE};
use base64::engine::DecodePaddingMode;
use base64::{alphabet, Engine as _};
use serde_json::{json, Value};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

const GOOGLE_API_KEY: &str = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// `Buffer.from(s, 'base64')` con el alfabeto de YouTube (`-`, `_`, `.` como relleno).
fn b64_youtube(s: &str) -> Result<Vec<u8>, String> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let std = s.replace('-', "+").replace('_', "/").replace('.', "=");
    LENIENT
        .decode(std.trim_end_matches('='))
        .map_err(|e| format!("base64: {e}"))
}

#[derive(Default)]
struct State {
    expires_at: Option<Instant>,
    failures: u32,
    disabled_until: Option<Instant>,
}

pub struct PoToken {
    next: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    state: Mutex<State>,
    init_lock: tokio::sync::Mutex<()>,
}

impl Default for PoToken {
    fn default() -> Self {
        Self {
            next: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            state: Mutex::new(State::default()),
            init_lock: tokio::sync::Mutex::new(()),
        }
    }
}

impl PoToken {
    /// `bg_reply` de la página de BotGuard.
    pub fn reply(&self, id: u64, ok: bool, value: Value) {
        let tx = self.pending.lock().ok().and_then(|mut m| m.remove(&id));
        if let Some(tx) = tx {
            let _ = tx.send(if ok {
                Ok(value)
            } else {
                Err(value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()))
            });
        }
    }

    async fn js(&self, w: &WebviewWindow, expr: &str, timeout: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|e| e.to_string())?
            .insert(id, tx);
        let js = format!(
            "Promise.resolve().then(function () {{ return {expr}; }}).then(\
             function (v) {{ window.__TAURI__.core.invoke('bg_reply', {{ id: {id}, ok: true, value: v === undefined ? null : v }}); }},\
             function (e) {{ window.__TAURI__.core.invoke('bg_reply', {{ id: {id}, ok: false, value: String((e && e.message) || e) }}); }});"
        );
        w.eval(&js).map_err(|e| e.to_string())?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("canal cerrado".into()),
            Err(_) => {
                if let Ok(mut m) = self.pending.lock() {
                    m.remove(&id);
                }
                Err("PO token: tiempo agotado".into())
            }
        }
    }

    async fn bg_request(url: &str, body: Value) -> Result<Value, String> {
        let r = bitchord::http::client()
            .post(url)
            .header("User-Agent", UA)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json+protobuf")
            .header("x-goog-api-key", GOOGLE_API_KEY)
            .header("x-user-agent", "grpc-web-javascript/0.1")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| "fetch failed".to_string())?;
        if !r.status().is_success() {
            let path = url::Url::parse(url)
                .map(|u| u.path().to_owned())
                .unwrap_or_default();
            return Err(format!("BotGuard {path}: HTTP {}", r.status().as_u16()));
        }
        let body = r.bytes().await.map_err(|e| e.to_string())?;
        serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string())
    }

    /// `parseChallenge(raw)`.
    fn parse_challenge(raw: &Value) -> Result<Value, String> {
        let data: Value = match raw.get(1).and_then(Value::as_str) {
            Some(s) if raw.as_array().map_or(0, Vec::len) > 1 => {
                let bytes: Vec<u8> = b64_youtube(s)?
                    .into_iter()
                    .map(|b| b.wrapping_add(97))
                    .collect();
                serde_json::from_str(&String::from_utf8_lossy(&bytes)).map_err(|e| e.to_string())?
            }
            _ => raw.get(0).cloned().unwrap_or(Value::Null),
        };
        let first = |v: &Value| {
            v.as_array()
                .and_then(|a| a.iter().find(|x| x.is_string()).cloned())
                .unwrap_or(Value::Null)
        };
        Ok(json!({
            "messageId": data.get(0).cloned().unwrap_or(Value::Null),
            "interpreterJavascript": {
                "privateDoNotAccessOrElseSafeScriptWrappedValue": first(data.get(1).unwrap_or(&Value::Null)),
                "privateDoNotAccessOrElseTrustedResourceUrlWrappedValue": first(data.get(2).unwrap_or(&Value::Null)),
            },
            "interpreterHash": data.get(3).cloned().unwrap_or(Value::Null),
            "program": data.get(4).cloned().unwrap_or(Value::Null),
            "globalName": data.get(5).cloned().unwrap_or(Value::Null),
            "clientExperimentsStateBlob": data.get(7).cloned().unwrap_or(Value::Null),
        }))
    }

    async fn open_window(app: &AppHandle) -> Result<WebviewWindow, String> {
        if let Some(w) = app.get_webview_window("potoken") {
            let _ = w.destroy();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let (tx, rx) = oneshot::channel::<()>();
        let tx = Mutex::new(Some(tx));
        let url = "bcyt://localhost/potoken.html"
            .parse()
            .map_err(|e| format!("{e}"))?;
        let w = WebviewWindowBuilder::new(app, "potoken", WebviewUrl::CustomProtocol(url))
            .title("potoken")
            .visible(false)
            .inner_size(400.0, 300.0)
            .user_agent(UA)
            .on_page_load(move |_w, p| {
                if p.event() == PageLoadEvent::Finished {
                    if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                        let _ = tx.send(());
                    }
                }
            })
            .build()
            .map_err(|e| e.to_string())?;
        tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| "la ventana de BotGuard no terminó de cargar".to_string())?
            .map_err(|_| "la ventana de BotGuard se cerró".to_string())?;
        Ok(w)
    }

    /// `init()`.
    async fn init(&self, app: &AppHandle) -> Result<(), String> {
        let w = Self::open_window(app).await?;
        let challenge = Self::parse_challenge(
            &Self::bg_request(
                "https://www.youtube.com/api/jnn/v1/Create",
                json!([REQUEST_KEY]),
            )
            .await?,
        )?;
        if !challenge["interpreterJavascript"]["privateDoNotAccessOrElseSafeScriptWrappedValue"]
            .is_string()
        {
            return Err("BotGuard sin intérprete".into());
        }
        let expr = format!("runBotGuard({challenge}).then(function (r) {{ window.webPoSignalOutput = r.webPoSignalOutput; return r.botguardResponse; }})");
        let bg = self.js(&w, &expr, Duration::from_secs(30)).await?;
        let it = Self::bg_request(
            "https://www.youtube.com/api/jnn/v1/GenerateIT",
            json!([REQUEST_KEY, bg]),
        )
        .await?;
        let integrity = b64_youtube(
            it.get(0)
                .and_then(Value::as_str)
                .ok_or("GenerateIT sin token")?,
        )?;
        let ttl = it
            .get(1)
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .filter(|t| *t != 0.0)
            .unwrap_or(3600.0);
        self.js(
            &w,
            &format!(
                "createPoTokenMinter(window.webPoSignalOutput, new Uint8Array({}))",
                json!(integrity)
            ),
            Duration::from_secs(30),
        )
        .await?;
        if let Ok(mut st) = self.state.lock() {
            st.expires_at = Some(Instant::now() + Duration::from_secs_f64((ttl - 600.0).max(0.0)));
        }
        eprintln!(
            "[potoken] BotGuard listo (caduca en {} min)",
            (ttl / 60.0).round()
        );
        Ok(())
    }

    /// `ensure()`.
    async fn ensure(&self, app: &AppHandle) -> Result<(), String> {
        let now = Instant::now();
        {
            let st = self.state.lock().map_err(|e| e.to_string())?;
            if st.disabled_until.is_some_and(|d| now < d) {
                return Err("PO token desactivado temporalmente".into());
            }
            if app.get_webview_window("potoken").is_some() && st.expires_at.is_some_and(|e| now < e)
            {
                return Ok(());
            }
        }
        // Una sola inicialización a la vez (`ready` en el JS).
        let _g = self.init_lock.lock().await;
        if app.get_webview_window("potoken").is_some()
            && self
                .state
                .lock()
                .map(|s| s.expires_at.is_some_and(|e| Instant::now() < e))
                .unwrap_or(false)
        {
            return Ok(());
        }
        match self.init(app).await {
            Ok(()) => {
                if let Ok(mut st) = self.state.lock() {
                    st.failures = 0;
                }
                Ok(())
            }
            Err(e) => {
                if let Ok(mut st) = self.state.lock() {
                    st.failures += 1;
                    if st.failures >= 3 {
                        st.disabled_until = Some(Instant::now() + Duration::from_secs(600));
                    }
                }
                Err(e)
            }
        }
    }

    async fn mint(&self, app: &AppHandle, identifier: &str) -> Result<String, String> {
        self.ensure(app).await?;
        let w = app
            .get_webview_window("potoken")
            .ok_or("sin ventana de BotGuard")?;
        let bytes: Vec<u8> = identifier.as_bytes().to_vec();
        let out = self
            .js(&w, &format!("obtainPoToken(new Uint8Array({})).then(function (u) {{ return Array.from(u); }})", json!(bytes)), Duration::from_secs(8))
            .await?;
        let token: Vec<u8> = serde_json::from_value(out).map_err(|e| e.to_string())?;
        // `Buffer.toString('base64')` con `+`→`-` y `/`→`_` (el relleno se queda).
        Ok(URL_SAFE.encode(&token))
    }

    /// `tokensFor(videoId)`: `{ player, streaming }` (el mismo token, ligado al vídeo) o `null`.
    pub async fn tokens_for(&self, app: &AppHandle, video_id: &str) -> Value {
        match self.mint(app, video_id).await {
            Ok(t) => json!({ "player": t, "streaming": t }),
            Err(e) => {
                eprintln!("[potoken] {e}");
                if let Some(w) = app.get_webview_window("potoken") {
                    let _ = w.destroy();
                }
                if let Ok(mut st) = self.state.lock() {
                    st.expires_at = None;
                }
                Value::Null
            }
        }
    }

    /// `warmUp()`.
    pub async fn warm_up(&self, app: &AppHandle) {
        if let Err(e) = self.ensure(app).await {
            eprintln!("[potoken] warm-up: {e}");
        }
    }
}
