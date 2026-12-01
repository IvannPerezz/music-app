//! La ventana oculta de YouTube (ADR-030): sirve `src/yt.js` y youtubei.js por el protocolo
//! `bcyt`, hace su `fetch` con `reqwest` y deja llamar a sus funciones desde Rust.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::{oneshot, watch};

const HOST_JS: &str = include_str!("host.js");
const SHIMS_JS: &str = include_str!("shims.js");

/// La raíz del repositorio (de donde salen `src/`, `renderer/i18n/` y youtubei.js).
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn shim(name: &str) -> String {
    let marker = format!("//@@{name}\n");
    // (Git en Windows puede sacar el archivo con CRLF: el marcador no se encontraría.)
    SHIMS_JS
        .replace("\r\n", "\n")
        .split_once(&marker)
        .map(|(_, rest)| rest.split("//@@").next().unwrap_or_default().to_owned())
        .unwrap_or_default()
}

const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>yt</title>
<script>
  // Errores de la página al registro de la app (si el módulo no carga, esto lo dice).
  (function () {
    var send = function (m) { try { window.__TAURI__.core.invoke('yt_log', { line: String(m) }); } catch (e) {} };
    send('página cargada; __TAURI__ ' + (window.__TAURI__ ? 'sí' : 'no'));
    window.addEventListener('error', function (e) { send('error: ' + e.message + ' @' + (e.filename || '') + ':' + e.lineno); });
    window.addEventListener('unhandledrejection', function (e) { send('promesa: ' + ((e.reason && (e.reason.stack || e.reason.message)) || e.reason)); });
    window.__ytLog = send;
  })();
</script>
<script type="importmap">{"imports":{"youtubei.js":"/node_modules/youtubei.js/bundle/browser.js","node:vm":"/shim/vm.js","/src/i18n.js":"/shim/i18n.js"}}</script>
<script type="module">
  const step = async (name, spec) => { window.__ytLog('importando ' + name); const t = performance.now(); await import(spec); window.__ytLog('ok ' + name + ' (' + Math.round(performance.now() - t) + ' ms)'); };
  (async () => {
    await step('vm', 'node:vm');
    await step('i18n', '/shim/i18n.js');
    await step('youtubei.js', 'youtubei.js');
    await step('yt.js', '/src/yt.js');
    await step('host.js', '/shim/host.js');
  })().catch(function (e) { window.__ytLog('no carga: ' + (e && (e.stack || e.message) || e)); });
  setTimeout(() => window.__ytLog('sigue vivo a los 10 s'), 10000);
</script></head><body></body></html>"#;

/// Lo que sirve `bcyt://localhost/…`: la página, los sustitutos y, del repositorio, solo
/// `src/*.js`, `renderer/i18n/*.js` y el paquete de youtubei.js para navegador.
pub fn serve(path: &str) -> (u16, &'static str, Vec<u8>) {
    let r = serve_inner(path);
    eprintln!("[bcyt] {} {path}", r.0);
    r
}

fn serve_inner(path: &str) -> (u16, &'static str, Vec<u8>) {
    let js = "text/javascript; charset=utf-8";
    match path {
        "/yt.html" => return (200, "text/html; charset=utf-8", PAGE.as_bytes().to_vec()),
        "/shim/host.js" => return (200, js, HOST_JS.as_bytes().to_vec()),
        "/shim/vm.js" => return (200, js, shim("vm").into_bytes()),
        "/shim/i18n.js" => return (200, js, shim("i18n").into_bytes()),
        // La página de BotGuard (src/potoken.js la carga igual, como data:).
        "/potoken.html" => {
            return match std::fs::read(repo_root().join("assets").join("po_token.html")) {
                Ok(b) => (200, "text/html; charset=utf-8", b),
                Err(_) => (404, "text/plain", Vec::new()),
            }
        }
        _ => {}
    }
    let allowed = path == "/node_modules/youtubei.js/bundle/browser.js"
        || ((path.starts_with("/src/") || path.starts_with("/renderer/i18n/"))
            && path.ends_with(".js")
            && !path.contains(".."));
    if !allowed {
        return (404, "text/plain", Vec::new());
    }
    match std::fs::read(repo_root().join(path.trim_start_matches('/'))) {
        Ok(b) => (200, js, b),
        Err(_) => (404, "text/plain", Vec::new()),
    }
}

#[derive(Deserialize)]
pub struct FetchReq {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
}

/// `fetch` de la ventana de YouTube, hecho aquí (sin CORS y con todas las cabeceras).
pub async fn fetch(req: FetchReq) -> Value {
    let client = bitchord::http::client();
    let Ok(method) = reqwest::Method::from_bytes(req.method.as_bytes()) else {
        return json!({ "error": "método" });
    };
    let mut r = client
        .request(method, &req.url)
        .timeout(Duration::from_secs(120));
    for (k, v) in &req.headers {
        r = r.header(k.as_str(), v.as_str());
    }
    if let Some(b) = req.body.as_deref().and_then(|b| STANDARD.decode(b).ok()) {
        r = r.body(b);
    }
    let resp = match r.send().await {
        Ok(x) => x,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    let status = resp.status();
    let url = resp.url().to_string();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
        .collect();
    let body = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    json!({
        "status": status.as_u16(),
        "statusText": status.canonical_reason().unwrap_or(""),
        "headers": headers,
        "body": STANDARD.encode(&body),
        "url": url,
        "redirected": url != req.url,
    })
}

/// Las llamadas en curso a la ventana y si ya está lista.
pub struct YtWeb {
    next: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    ready_tx: watch::Sender<bool>,
    ready_rx: watch::Receiver<bool>,
    lang: Mutex<String>,
    opened: Mutex<bool>,
}

impl Default for YtWeb {
    fn default() -> Self {
        let (ready_tx, ready_rx) = watch::channel(false);
        Self {
            next: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            ready_tx,
            ready_rx,
            lang: Mutex::new("es".into()),
            opened: Mutex::new(false),
        }
    }
}

impl YtWeb {
    /// Abre la ventana oculta (una vez: la primera llamada puede llegar antes de que exista).
    pub fn open(&self, app: &AppHandle) -> Result<(), String> {
        {
            let mut opened = self.opened.lock().map_err(|e| e.to_string())?;
            if *opened {
                return Ok(());
            }
            *opened = true;
        }
        let url = "bcyt://localhost/yt.html"
            .parse()
            .map_err(|e| format!("{e}"))?;
        WebviewWindowBuilder::new(app, "yt", WebviewUrl::CustomProtocol(url))
            .title("BitChord · YouTube")
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_ready(&self) {
        eprintln!("[yt] ventana de YouTube lista");
        let _ = self.ready_tx.send(true);
    }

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

    pub fn set_lang(&self, lang: &str) {
        if let Ok(mut l) = self.lang.lock() {
            *l = lang.to_owned();
        }
    }

    /// Llama a `calls[name](...args)` de `host.js` y espera su valor.
    pub async fn call(
        self: &Arc<Self>,
        app: &AppHandle,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Value, String> {
        self.open(app)?;
        let mut rx = self.ready_rx.clone();
        if !*rx.borrow() {
            tokio::time::timeout(Duration::from_secs(60), rx.wait_for(|r| *r))
                .await
                .map_err(|_| "La ventana de YouTube no arrancó".to_string())?
                .map_err(|e| e.to_string())?;
        }
        let w = app
            .get_webview_window("yt")
            .ok_or("sin ventana de YouTube")?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|e| e.to_string())?
            .insert(id, tx);
        let lang = self
            .lang
            .lock()
            .map(|l| l.clone())
            .unwrap_or_else(|_| "es".into());
        w.eval(format!(
            "window.__ytLang = {}; window.__ytCall({id}, {}, {});",
            json!(lang),
            json!(name),
            Value::Array(args)
        ))
        .map_err(|e| e.to_string())?;
        match tokio::time::timeout(Duration::from_secs(120), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("canal cerrado".into()),
            Err(_) => {
                if let Ok(mut m) = self.pending.lock() {
                    m.remove(&id);
                }
                Err(format!("YouTube no respondió a {name}"))
            }
        }
    }
}
