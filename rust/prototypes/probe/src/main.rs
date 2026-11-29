//! Prototipos de riesgo del port a Tauri (ADR-014). No forma parte de la app.
//!
//! (a) login de Google en WebView2, (b) audio con la ventana minimizada u oculta,
//! (c) `navigator.mediaSession` en los controles multimedia de Windows,
//! (d) BotGuard genera PO tokens en un webview oculto de Tauri.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE};
use base64::engine::DecodePaddingMode;
use base64::Engine as _;
use serde_json::{json, Value};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

// Mismos valores que src/potoken.js y src/auth.js.
const GOOGLE_API_KEY: &str = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const LOGIN_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const AUDIO_PORT: u16 = 47832;

/// Lo mismo que src/login-preload.cjs: presentarse como Firefox de escritorio.
const LOGIN_INIT: &str = r#"
try {
  const nav = Object.getPrototypeOf(navigator);
  const def = (name, value) => { try { Object.defineProperty(nav, name, { get: () => value, configurable: true }); } catch {} };
  def('userAgentData', undefined);
  def('webdriver', false);
  def('vendor', '');
  def('productSub', '20100101');
  def('oscpu', 'Windows NT 10.0; Win64; x64');
  def('buildID', '20181001000000');
  try { delete window.chrome; } catch {}
  try { Object.defineProperty(window, 'chrome', { get: () => undefined, configurable: true }); } catch {}
} catch {}
"#;

/// Base64 indulgente con el relleno, como `Buffer.from(s, 'base64')`.
const B64_LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn b64_youtube(s: &str) -> Result<Vec<u8>, String> {
    let std = s.replace('-', "+").replace('_', "/").replace('.', "=");
    B64_LENIENT.decode(std.trim_end_matches('=')).map_err(|e| format!("base64: {e}"))
}

fn log_path() -> PathBuf {
    std::env::temp_dir().join("bitchord-probe.log")
}

fn log(line: &str) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = writeln!(f, "{secs:.3} {line}");
    }
    println!("{line}");
}

// ---------------------------------------------------------------- llamadas a JS con respuesta

#[derive(Default)]
struct Pending {
    next: AtomicU64,
    map: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
}

#[tauri::command]
fn bg_reply(state: State<'_, Pending>, id: u64, ok: bool, value: Value) {
    let tx = state.map.lock().ok().and_then(|mut m| m.remove(&id));
    if let Some(tx) = tx {
        let _ = tx.send(if ok { Ok(value) } else { Err(value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string())) });
    }
}

/// Evalúa `expr` (puede ser una promesa) en la ventana y espera su valor por `invoke('bg_reply')`:
/// `eval` de Tauri no devuelve nada (research/youtube.md).
async fn call_js(win: &WebviewWindow, pending: &Pending, expr: &str, timeout: Duration) -> Result<Value, String> {
    let id = pending.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    pending.map.lock().map_err(|e| e.to_string())?.insert(id, tx);
    let js = format!(
        "Promise.resolve().then(function () {{ return {expr}; }}).then(\
         function (v) {{ window.__TAURI__.core.invoke('bg_reply', {{ id: {id}, ok: true, value: v === undefined ? null : v }}); }},\
         function (e) {{ window.__TAURI__.core.invoke('bg_reply', {{ id: {id}, ok: false, value: String((e && e.message) || e) }}); }});"
    );
    win.eval(&js).map_err(|e| e.to_string())?;
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("canal cerrado".into()),
        Err(_) => {
            if let Ok(mut m) = pending.map.lock() {
                m.remove(&id);
            }
            Err(format!("tiempo agotado ({} s)", timeout.as_secs()))
        }
    }
}

// ---------------------------------------------------------------- (d) BotGuard

async fn bg_request(http: &reqwest::Client, url: &str, body: Value) -> Result<Value, String> {
    let r = http
        .post(url)
        .header("User-Agent", UA)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json+protobuf")
        .header("x-goog-api-key", GOOGLE_API_KEY)
        .header("x-user-agent", "grpc-web-javascript/0.1")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    if !status.is_success() {
        return Err(format!("BotGuard {url}: HTTP {}", status.as_u16()));
    }
    r.json::<Value>().await.map_err(|e| e.to_string())
}

/// Port de `parseChallenge` de src/potoken.js.
fn parse_challenge(raw: &Value) -> Result<Value, String> {
    let data: Value = match raw.get(1).and_then(Value::as_str) {
        Some(s) if raw.as_array().map_or(0, Vec::len) > 1 => {
            let bytes: Vec<u8> = b64_youtube(s)?.into_iter().map(|b| b.wrapping_add(97)).collect();
            let text = String::from_utf8_lossy(&bytes).into_owned();
            serde_json::from_str(&text).map_err(|e| format!("reto: {e}"))?
        }
        _ => raw.get(0).cloned().unwrap_or(Value::Null),
    };
    let first_string = |v: &Value| -> Value {
        v.as_array()
            .and_then(|a| a.iter().find(|x| x.is_string()).cloned())
            .unwrap_or(Value::Null)
    };
    Ok(json!({
        "messageId": data.get(0).cloned().unwrap_or(Value::Null),
        "interpreterJavascript": {
            "privateDoNotAccessOrElseSafeScriptWrappedValue": first_string(data.get(1).unwrap_or(&Value::Null)),
            "privateDoNotAccessOrElseTrustedResourceUrlWrappedValue": first_string(data.get(2).unwrap_or(&Value::Null)),
        },
        "interpreterHash": data.get(3).cloned().unwrap_or(Value::Null),
        "program": data.get(4).cloned().unwrap_or(Value::Null),
        "globalName": data.get(5).cloned().unwrap_or(Value::Null),
        "clientExperimentsStateBlob": data.get(7).cloned().unwrap_or(Value::Null),
    }))
}

async fn open_potoken_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("potoken") {
        let _ = w.destroy();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let (tx, rx) = oneshot::channel::<()>();
    let tx = Mutex::new(Some(tx));
    let w = WebviewWindowBuilder::new(app, "potoken", WebviewUrl::App("po_token.html".into()))
        .title("potoken")
        .visible(false)
        .inner_size(400.0, 300.0)
        .user_agent(UA)
        .on_page_load(move |_w, payload| {
            if payload.event() == PageLoadEvent::Finished {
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

#[tauri::command]
async fn botguard_test(app: AppHandle, pending: State<'_, Pending>, video_id: String) -> Result<Value, String> {
    let t0 = Instant::now();
    let mut steps = Vec::new();
    let mut step = |name: &str, steps: &mut Vec<Value>| {
        let ms = t0.elapsed().as_millis();
        log(&format!("[botguard] {name} ({ms} ms)"));
        steps.push(json!({ "step": name, "ms": ms }));
    };
    let http = reqwest::Client::new();

    let win = open_potoken_window(&app).await?;
    step("ventana oculta cargada", &mut steps);
    let origin = call_js(&win, &pending, "location.origin", Duration::from_secs(5)).await?;
    step(&format!("origen de la ventana: {origin}"), &mut steps);

    let raw = bg_request(&http, "https://www.youtube.com/api/jnn/v1/Create", json!([REQUEST_KEY])).await?;
    let challenge = parse_challenge(&raw)?;
    if !challenge["interpreterJavascript"]["privateDoNotAccessOrElseSafeScriptWrappedValue"].is_string() {
        return Err("BotGuard sin intérprete".into());
    }
    step("Create: reto recibido", &mut steps);

    let expr = format!(
        "runBotGuard({}).then(function (r) {{ window.webPoSignalOutput = r.webPoSignalOutput; return r.botguardResponse; }})",
        challenge
    );
    let bg_response = call_js(&win, &pending, &expr, Duration::from_secs(20)).await?;
    step("runBotGuard: respuesta generada", &mut steps);

    let it = bg_request(&http, "https://www.youtube.com/api/jnn/v1/GenerateIT", json!([REQUEST_KEY, bg_response])).await?;
    let integrity = b64_youtube(it.get(0).and_then(Value::as_str).ok_or("GenerateIT sin token")?)?;
    let ttl = it.get(1).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(3600.0);
    step(&format!("GenerateIT: token de integridad de {} bytes, caduca en {} min", integrity.len(), (ttl / 60.0).round()), &mut steps);

    let expr = format!("createPoTokenMinter(window.webPoSignalOutput, new Uint8Array({}))", json!(integrity));
    call_js(&win, &pending, &expr, Duration::from_secs(10)).await?;
    step("createPoTokenMinter: listo", &mut steps);

    let id_bytes: Vec<u8> = video_id.as_bytes().to_vec();
    let expr = format!("obtainPoToken(new Uint8Array({})).then(function (u) {{ return Array.from(u); }})", json!(id_bytes));
    let out = call_js(&win, &pending, &expr, Duration::from_secs(8)).await?;
    let bytes: Vec<u8> = serde_json::from_value(out).map_err(|e| e.to_string())?;
    let token = URL_SAFE.encode(&bytes);
    step(&format!("obtainPoToken: {} bytes para {video_id}", bytes.len()), &mut steps);

    let result = json!({ "videoId": video_id, "token": token, "tokenBytes": bytes.len(), "origin": origin, "steps": steps });
    let file = std::env::temp_dir().join("bitchord-probe-token.json");
    std::fs::write(&file, serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    log(&format!("[botguard] token guardado en {}", file.display()));
    Ok(json!({ "result": result, "file": file.display().to_string() }))
}

// ---------------------------------------------------------------- (a) login de Google

/// `edge = true`: sin disfraz (WebView2 tal cual, que es Edge), para comparar con el de Firefox.
#[tauri::command]
async fn open_login(app: AppHandle, edge: bool) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("login") {
        let _ = w.destroy();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let next = "https://www.youtube.com/signin?action_handle_signin=true&next=https%3A%2F%2Fmusic.youtube.com%2F";
    let url = format!(
        "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue={}",
        url_encode(next)
    );
    let mut b = WebviewWindowBuilder::new(&app, "login", WebviewUrl::External(url.parse().map_err(|e| format!("{e}"))?))
        .title(if edge { "Iniciar sesión en Google (prototipo, Edge)" } else { "Iniciar sesión en Google (prototipo, Firefox)" })
        .inner_size(480.0, 720.0);
    if !edge {
        b = b.user_agent(LOGIN_UA).initialization_script(LOGIN_INIT);
    }
    b.build().map_err(|e| e.to_string())?;
    log(&format!("[login] ventana abierta ({})", if edge { "Edge" } else { "Firefox" }));
    Ok(())
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Nombres de las cookies de YouTube (nunca los valores) y si hay sesión, como `youtubeCookieHeader`.
#[tauri::command]
async fn check_login(app: AppHandle) -> Result<Value, String> {
    let w = app.get_webview_window("login").ok_or("la ventana de login no está abierta")?;
    let url = w.url().map(|u| u.to_string()).unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for site in ["https://music.youtube.com/", "https://www.youtube.com/"] {
        let cookies = w.cookies_for_url(site.parse().map_err(|e| format!("{e}"))?).map_err(|e| e.to_string())?;
        for c in cookies {
            let n = c.name().to_string();
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names.sort();
    let signed_in = names.iter().any(|n| n == "SAPISID" || n == "__Secure-3PAPISID");
    log(&format!("[login] url={url} cookies={} sesión={signed_in}", names.len()));
    Ok(json!({ "url": url, "cookieNames": names, "signedIn": signed_in }))
}

// ---------------------------------------------------------------- (b) audio en segundo plano

fn tone_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let rate: u32 = 8000;
        let secs: u32 = 600;
        let n = rate * secs;
        let data_len = n * 2;
        let mut v = Vec::with_capacity(44 + data_len as usize);
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes()); // PCM
        v.extend_from_slice(&1u16.to_le_bytes()); // mono
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * 2).to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..n {
            let t = i as f64 / rate as f64;
            // Tono suave con un pitido corto cada segundo, para oír cualquier corte.
            let beep = if t.fract() < 0.08 { 0.10 } else { 0.0 };
            let s = (2.0 * std::f64::consts::PI * 220.0 * t).sin() * 0.05 + (2.0 * std::f64::consts::PI * 880.0 * t).sin() * beep;
            v.extend_from_slice(&((s * i16::MAX as f64) as i16).to_le_bytes());
        }
        v
    })
}

async fn serve_audio() {
    use axum::http::header;
    let app = axum::Router::new().route(
        "/tone.wav",
        axum::routing::get(|| async {
            ([(header::CONTENT_TYPE, "audio/wav"), (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], tone_wav())
        }),
    );
    match tokio::net::TcpListener::bind(("127.0.0.1", AUDIO_PORT)).await {
        Ok(l) => {
            log(&format!("[audio] servidor en http://127.0.0.1:{AUDIO_PORT}/tone.wav"));
            let _ = axum::serve(l, app).await;
        }
        Err(e) => log(&format!("[audio] no se pudo abrir el puerto {AUDIO_PORT}: {e}")),
    }
}

#[tauri::command]
fn log_line(line: String) {
    log(&line);
}

/// Oculta la ventana principal (como al mandarla a la bandeja) y la vuelve a mostrar tras `secs`.
#[tauri::command]
async fn hide_for(app: AppHandle, secs: u64) -> Result<(), String> {
    let w = app.get_webview_window("main").ok_or("sin ventana principal")?;
    w.hide().map_err(|e| e.to_string())?;
    log(&format!("[audio] ventana oculta durante {secs} s"));
    tokio::time::sleep(Duration::from_secs(secs)).await;
    w.show().map_err(|e| e.to_string())?;
    let _ = w.unminimize();
    let _ = w.set_focus();
    log("[audio] ventana visible de nuevo");
    Ok(())
}

#[tauri::command]
fn log_file() -> String {
    log_path().display().to_string()
}

fn main() {
    tauri::Builder::default()
        .manage(Pending::default())
        .setup(|app| {
            tauri::async_runtime::spawn(serve_audio());
            log("[probe] arrancado");
            // `--auto-botguard <id>`: ejecuta (d) sin interfaz, escribe el resultado y sale.
            let args: Vec<String> = std::env::args().collect();
            // `--ui-check`: diagnóstico de la ventana principal, escrito en el registro.
            if args.iter().any(|a| a == "--ui-check") {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    if let Some(w) = handle.get_webview_window("main") {
                        let pending = handle.state::<Pending>();
                        let r = call_js(
                            &w,
                            &pending,
                            "JSON.stringify({ logfile: (document.getElementById('logfile') || {}).textContent, errs: window.__errs, href: location.href, \
                             bgHandler: typeof document.getElementById('bg').onclick })",
                            Duration::from_secs(5),
                        )
                        .await;
                        log(&format!("[ui-check] {r:?}"));
                    }
                    handle.exit(0);
                });
            }
            if let Some(i) = args.iter().position(|a| a == "--auto-botguard") {
                let vid = args.get(i + 1).cloned().unwrap_or_else(|| "dQw4w9WgXcQ".into());
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let pending = handle.state::<Pending>();
                    let r = botguard_test(handle.clone(), pending, vid).await;
                    match &r {
                        Ok(v) => log(&format!("[auto] OK {}", v["result"]["tokenBytes"])),
                        Err(e) => log(&format!("[auto] ERROR {e}")),
                    }
                    handle.exit(if r.is_ok() { 0 } else { 2 });
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bg_reply,
            botguard_test,
            open_login,
            check_login,
            log_line,
            hide_for,
            log_file
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            log(&format!("[probe] error: {e}"));
            std::process::exit(1);
        });
}
