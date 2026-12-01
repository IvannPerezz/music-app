//! BitChord en Tauri (ADR-001). Ola 0 (ADR-026): ventana, comando `bc`, shim de `window.bc`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use bitchord::{dispatch, Ctx};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

const SHIM: &str = include_str!("shim.js");

/// Canales con sobre `{ok, data, error}` (los de `handle()` en `main.js`).
#[tauri::command]
async fn bc(ctx: State<'_, Ctx>, ch: String, args: Vec<Value>) -> Result<Value, String> {
    let res = dispatch(&ctx, &ch, &args).await;
    if !bitchord::is_ported(&ch) {
        eprintln!("[ipc] no portado: {ch}");
    }
    Ok(res)
}

/// Canales que `main.js` registra con `ipcMain.handle` directamente: el valor tal cual.
#[tauri::command]
async fn bc_raw(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    ch: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    let win = app.get_webview_window("main");
    let arg = args.first().cloned().unwrap_or(Value::Null);
    Ok(match ch.as_str() {
        // `proxyPort` cuando el servidor ya escucha (main.js espera a `started`).
        "proxy-port" => {
            let mut waited = 0;
            while bitchord::proxy::port().get().is_none() && waited < 100 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                waited += 1;
            }
            bitchord::proxy::port()
                .get()
                .map(|p| json!(p))
                .unwrap_or(Value::Null)
        }
        "app-info" => json!({
            "version": ctx.version,
            "electron": Value::Null,
            "chrome": Value::Null,
            "tauri": tauri::VERSION,
            "userData": ctx.user_data.display().to_string(),
            "platform": "win32",
        }),
        "window-control" => {
            if let Some(w) = win {
                match arg.as_str() {
                    Some("close") => {
                        let _ = w.close();
                    }
                    Some("minimize") => {
                        let _ = w.minimize();
                    }
                    Some("maximize") => {
                        if w.is_maximized().unwrap_or(false) {
                            let _ = w.unmaximize();
                        } else {
                            let _ = w.maximize();
                        }
                    }
                    _ => {}
                }
            }
            Value::Null
        }
        "set-fullscreen" => {
            let on = arg.as_bool().unwrap_or(false);
            if let Some(w) = win {
                let _ = w.set_fullscreen(on);
            }
            Value::Bool(on)
        }
        _ => {
            eprintln!("[ipc] no portado (directo): {ch}");
            Value::Null
        }
    })
}

/// `ipcRenderer.send`: `player-state` y `set-progress`. Sin respuesta.
/// (async: el scrobbling lanza peticiones en el runtime de tokio.)
#[tauri::command]
async fn bc_send(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    ch: String,
    arg: Value,
) -> Result<(), String> {
    bitchord::send(&ctx, &ch, &arg);
    if ch == "player-state" {
        // Título de la ventana, como `win.setTitle` en `main.js`.
        let t = &arg["track"];
        let title = if t.is_object() {
            let artists: Vec<String> = t["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| a["name"].as_str().unwrap_or_default().to_owned())
                .collect();
            format!(
                "{} · {} — BitChord",
                t["title"].as_str().unwrap_or_default(),
                artists.join(", ")
            )
        } else {
            "BitChord".to_owned()
        };
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_title(&title);
        }
    }
    // set-progress (barra de progreso de la barra de tareas): grupo «Ventana y sistema».
    Ok(())
}

/// Errores de la página, para `BITCHORD_UI_CHECK` (solo en desarrollo).
const ERRORS_INIT: &str = "window.__bcErrors = []; \
    window.addEventListener('error', function (e) { window.__bcErrors.push(String(e.message) + ' @' + (e.filename || '').split('/').pop() + ':' + e.lineno); }); \
    window.addEventListener('unhandledrejection', function (e) { window.__bcErrors.push('promesa: ' + String((e.reason && e.reason.message) || e.reason)); });";

/// `BITCHORD_UI_CHECK=<archivo>`: a los 5 s escribe en el archivo el estado de la interfaz y sale.
#[tauri::command]
fn ui_check_report(app: AppHandle, report: Value) {
    if let Some(path) = std::env::var_os("BITCHORD_UI_CHECK") {
        let _ = std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap_or_default());
    }
    app.exit(0);
}

mod login;
mod spotify_web;
mod ytweb;

#[tauri::command]
async fn yt_fetch(req: ytweb::FetchReq) -> Result<Value, String> {
    Ok(ytweb::fetch(req).await)
}

#[tauri::command]
fn yt_reply(yt: State<'_, Arc<ytweb::YtWeb>>, id: u64, ok: bool, value: Value) {
    yt.reply(id, ok, value);
}

#[tauri::command]
fn yt_ready(yt: State<'_, Arc<ytweb::YtWeb>>) {
    yt.set_ready();
}

mod potoken;

#[tauri::command]
fn bg_reply(pt: State<'_, Arc<potoken::PoToken>>, id: u64, ok: bool, value: Value) {
    pt.reply(id, ok, value);
}

/// `potoken.tokensFor(videoId)` para `yt.js`.
#[tauri::command]
async fn yt_potoken(
    app: AppHandle,
    pt: State<'_, Arc<potoken::PoToken>>,
    video_id: String,
) -> Result<Value, String> {
    let pt = pt.inner().clone();
    Ok(pt.tokens_for(&app, &video_id).await)
}

#[tauri::command]
fn yt_log(line: String) {
    eprintln!("[yt-página] {line}");
}

#[tauri::command]
fn yt_event(app: AppHandle, event: String, payload: Value) {
    use tauri::Emitter;
    let _ = app.emit(&event, payload);
}

/// `BITCHORD_YT_CHECK=<archivo>`: sin ventanas visibles, unas llamadas a YouTube de verdad por
/// `dispatch`; escribe las respuestas (JSON por línea) y sale.
/// Con `BITCHORD_YT_CHECK_IN=<grabación .jsonl>`, las llamadas de esa grabación (en orden, sin las
/// de la interfaz), para comparar con Electron en vivo.
async fn yt_check(app: AppHandle, ctx: Ctx, out: std::path::PathBuf) {
    let mut calls: Vec<(String, Vec<Value>)> = vec![
        ("yt-status".into(), vec![]),
        ("home".into(), vec![]),
        ("search".into(), vec![json!("lua vega"), json!("all")]),
        ("suggestions".into(), vec![json!("bad bun")]),
        ("account".into(), vec![]),
        ("prefetch".into(), vec![json!("dQw4w9WgXcQ")]),
        ("stream-info".into(), vec![json!("dQw4w9WgXcQ")]),
    ];
    if let Some(input) = std::env::var_os("BITCHORD_YT_CHECK_IN") {
        let only: Vec<String> = std::env::var("BITCHORD_YT_CHECK_CH")
            .unwrap_or_default()
            .split(',')
            .map(str::to_owned)
            .collect();
        calls = std::fs::read_to_string(input)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| Some((v["ch"].as_str()?.to_owned(), v["args"].as_array()?.clone())))
            .filter(|(ch, _)| only.contains(ch))
            .collect();
    }
    let mut lines = Vec::new();
    for (ch, args) in calls {
        let ch = ch.as_str();
        let t0 = std::time::Instant::now();
        let res = dispatch(&ctx, ch, &args).await;
        lines.push(
            json!({ "ch": ch, "args": args, "res": res, "ms": t0.elapsed().as_millis() as u64 })
                .to_string(),
        );
    }
    let _ = std::fs::write(out, lines.join("\n") + "\n");
    // Margen para que BitChord caliente BotGuard (a los 3 s) y se vea en el registro.
    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
    app.exit(0);
}

/// `Host` de la app real: diálogos y reinicio con Tauri.
struct TauriHost {
    app: std::sync::OnceLock<AppHandle>,
    yt: Arc<ytweb::YtWeb>,
    spotify: Arc<spotify_web::SpotifyWeb>,
}

impl bitchord::Host for TauriHost {
    fn spotify_web(
        &self,
        what: &str,
        dir: std::path::PathBuf,
        arg: Value,
    ) -> bitchord::BoxFuture<Result<Value, String>> {
        let app = self.app.get().cloned();
        let sp = self.spotify.clone();
        let what = what.to_owned();
        Box::pin(async move {
            let app = app.ok_or("la app aún no ha arrancado")?;
            match what.as_str() {
                "signedIn" => sp.signed_in(&app, &dir).await.map(Value::Bool),
                "seenOps" => Ok(sp.seen_ops()),
                "token" => {
                    let fresh = arg["fresh"].as_bool().unwrap_or(false);
                    let error = arg["error"].as_str().unwrap_or_default().to_owned();
                    sp.token(&app, &dir, fresh, error).await
                }
                "login" => {
                    let title = arg["title"].as_str().unwrap_or_default().to_owned();
                    sp.login(&app, &dir, &title).await.map(Value::Bool)
                }
                "logout" => sp.logout(&app, &dir).await.map(|_| Value::Null),
                _ => Err(format!("spotify_web: {what}")),
            }
        })
    }

    fn yt_call(&self, name: &str, args: Vec<Value>) -> bitchord::BoxFuture<Result<Value, String>> {
        let app = self.app.get().cloned();
        let yt = self.yt.clone();
        let name = name.to_owned();
        Box::pin(async move {
            let app = app.ok_or("la app aún no ha arrancado")?;
            yt.call(&app, &name, args).await
        })
    }

    fn login(
        &self,
        title: String,
        data_dir: std::path::PathBuf,
    ) -> bitchord::BoxFuture<Result<Option<String>, String>> {
        let app = self.app.get().cloned();
        Box::pin(async move {
            let app = app.ok_or("la app aún no ha arrancado")?;
            login::login(&app, &title, data_dir).await
        })
    }

    fn clear_login(&self, data_dir: std::path::PathBuf) -> bitchord::BoxFuture<()> {
        let app = self.app.get().cloned();
        Box::pin(async move { login::clear(app.as_ref(), &data_dir).await })
    }

    fn pick_folder(&self, title: &str) -> Option<std::path::PathBuf> {
        use tauri_plugin_dialog::DialogExt;
        let app = self.app.get()?;
        let mut d = app.dialog().file().set_title(title);
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        d.blocking_pick_folder().and_then(|p| p.into_path().ok())
    }

    fn relaunch(&self, delay_ms: u64) {
        if let Some(app) = self.app.get().cloned() {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                app.restart();
            });
        }
    }

    fn emit(&self, event: &str, payload: &Value) {
        use tauri::Emitter;
        if let Some(app) = self.app.get() {
            let _ = app.emit(event, payload.clone());
        }
    }

    fn open_external(&self, url: &str) {
        use tauri_plugin_opener::OpenerExt;
        if url.starts_with("http:") || url.starts_with("https:") {
            if let Some(app) = self.app.get() {
                let _ = app.opener().open_url(url, None::<&str>);
            }
        }
    }

    fn quit(&self, delay_ms: u64) {
        if let Some(app) = self.app.get().cloned() {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                app.exit(0);
            });
        }
    }

    fn show_item_in_folder(&self, p: &str) {
        use tauri_plugin_opener::OpenerExt;
        if let Some(app) = self.app.get() {
            let _ = app.opener().reveal_item_in_dir(p);
        }
    }

    fn open_path(&self, p: &str) {
        use tauri_plugin_opener::OpenerExt;
        if let Some(app) = self.app.get() {
            let _ = app.opener().open_path(p, None::<&str>);
        }
    }

    fn settings_changed(&self, patch: &Value, _before: &Value) {
        // Cada grupo atiende aquí sus claves cuando se porte: discordRpc, language/region,
        // uiLanguage (bandeja y botones de miniatura), closeToTray, localFolders/localWatch.
        // `windowButtons` ya no reinicia: el modo nativo desaparece (ADR-019).
        if let Some(keys) = patch
            .as_object()
            .map(|m| m.keys().cloned().collect::<Vec<_>>())
        {
            eprintln!("[settings] cambiado: {}", keys.join(", "));
        }
    }
}

fn main() {
    let yt = Arc::new(ytweb::YtWeb::default());
    let host = Arc::new(TauriHost {
        app: std::sync::OnceLock::new(),
        yt: yt.clone(),
        spotify: Arc::default(),
    });
    let ctx = Ctx::from_env(host.clone());
    yt.set_lang(&ctx.lang());
    // Sin ventanas visibles (pruebas): BITCHORD_HIDE_WINDOW=1, como en la grabación de casos.
    let hidden = std::env::var("BITCHORD_HIDE_WINDOW").as_deref() == Ok("1");
    let yt_check_out = std::env::var_os("BITCHORD_YT_CHECK").map(std::path::PathBuf::from);
    let ctx_check = ctx.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("bcyt", |_ctx, req, responder| {
            let path = req.uri().path().to_owned();
            std::thread::spawn(move || {
                let (status, kind, body) = ytweb::serve(&path);
                let resp = tauri::http::Response::builder().status(status).header("Content-Type", kind).body(body);
                if let Ok(r) = resp {
                    responder.respond(r);
                }
            });
        })
        .manage(ctx.clone())
        .manage(yt.clone())
        .manage(Arc::new(potoken::PoToken::default()))
        .setup(move |app| {
            let _ = host.app.set(app.handle().clone());
            let startup_ctx = ctx.clone();
            tauri::async_runtime::spawn(async move { bitchord::startup(&startup_ctx, true) });
            if !ctx.mock {
                if let Err(e) = yt.open(app.handle()) {
                    eprintln!("[yt] no se pudo abrir la ventana de YouTube: {e}");
                }
                // Como main.js: calentar la sesión de YouTube y, a los 3 s, BotGuard.
                let (handle, ytw) = (app.handle().clone(), yt.clone());
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = ytw.call(&handle, "warm", vec![]).await {
                        eprintln!("[yt] init failed {e}");
                    }
                });
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    let pt = handle.state::<Arc<potoken::PoToken>>().inner().clone();
                    pt.warm_up(&handle).await;
                });
            }
            if let Some(out) = yt_check_out.clone() {
                let handle = app.handle().clone();
                let c = ctx_check.clone();
                tauri::async_runtime::spawn(async move { yt_check(handle, c, out).await });
            }
            let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .visible(!hidden)
                .title("BitChord")
                .inner_size(1280.0, 820.0)
                .min_inner_size(900.0, 600.0)
                .decorations(false)
                .background_color(tauri::window::Color(0x0d, 0x0d, 0x0f, 0xff))
                .initialization_script(ERRORS_INIT)
                .initialization_script(SHIM)
                .build()?;
            if std::env::var_os("BITCHORD_UI_CHECK").is_some() {
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    let _ = w.eval(
                        "window.__TAURI__.core.invoke('ui_check_report', { report: { \
                           bc: typeof window.bc, channels: window.bc ? Object.keys(window.bc).length : 0, \
                           errors: window.__bcErrors, title: document.title, \
                           navItems: document.querySelectorAll('#nav-items .nav-item').length, \
                           greet: (document.querySelector('#home-greet') || {}).textContent || null, \
                           bodyText: document.body.innerText.slice(0, 300) } });",
                    );
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bc,
            bc_raw,
            bc_send,
            ui_check_report,
            yt_fetch,
            yt_reply,
            yt_ready,
            yt_event,
            yt_log,
            bg_reply,
            yt_potoken
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            eprintln!("[bitchord] error: {e}");
            std::process::exit(1);
        });
}
