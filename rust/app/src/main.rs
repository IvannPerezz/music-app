//! BitChord en Tauri (ADR-001). Ola 0 (ADR-026): ventana, comando `bc`, shim de `window.bc`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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

/// `Host` de la app real: diálogos y reinicio con Tauri.
struct TauriHost {
    app: std::sync::OnceLock<AppHandle>,
}

impl bitchord::Host for TauriHost {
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
    let host = std::sync::Arc::new(TauriHost {
        app: std::sync::OnceLock::new(),
    });
    let ctx = Ctx::from_env(host.clone());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(ctx.clone())
        .setup(move |app| {
            let _ = host.app.set(app.handle().clone());
            tauri::async_runtime::spawn(async move { bitchord::startup(&ctx, true) });
            let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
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
        .invoke_handler(tauri::generate_handler![bc, bc_raw, bc_send, ui_check_report])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            eprintln!("[bitchord] error: {e}");
            std::process::exit(1);
        });
}
