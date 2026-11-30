//! `src/auth.js` `login()`/`logout()`: la ventana de Google para iniciar sesión. WebView2 tal cual,
//! sin disfraz de Firefox (ADR-023). Sus datos van aparte (`data_directory`), como la partición
//! `persist:google-login` de Electron, para poder borrarlos al cerrar sesión sin tocar la app.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

const LABEL: &str = "login";
/// Si no se pudo borrar la carpeta (WebView2 aún la tenía abierta), se borra en el siguiente login.
const CLEAR_MARK: &str = "google-login.clear";

type Done = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Option<String>>>>>;

fn finish(done: &Done, v: Option<String>) {
    if let Some(tx) = done.lock().ok().and_then(|mut d| d.take()) {
        let _ = tx.send(v);
    }
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `youtubeCookieHeader(ses)`: las cookies de YouTube como cabecera, si hay sesión.
fn cookie_header(w: &WebviewWindow) -> Option<String> {
    let all = w.cookies().ok()?;
    let yt: Vec<_> = all
        .iter()
        .filter(|c| {
            let d = c.domain().unwrap_or_default();
            let d = d.strip_prefix('.').unwrap_or(d);
            d == "youtube.com" || d.ends_with(".youtube.com")
        })
        .collect();
    if !yt
        .iter()
        .any(|c| c.name() == "SAPISID" || c.name() == "__Secure-3PAPISID")
    {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let parts: Vec<String> = yt
        .iter()
        .filter(|c| seen.insert(c.name().to_owned()))
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect();
    Some(parts.join("; "))
}

fn parent_dir(data_dir: &Path) -> PathBuf {
    data_dir.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Abre la ventana; con la cabecera de cookies, o `None` si se cierra sin sesión.
pub async fn login(
    app: &AppHandle,
    title: &str,
    data_dir: PathBuf,
) -> Result<Option<String>, String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    let mark = parent_dir(&data_dir).join(CLEAR_MARK);
    if mark.exists() {
        let _ = std::fs::remove_dir_all(&data_dir);
        if !data_dir.exists() {
            let _ = std::fs::remove_file(&mark);
        }
    }
    let next = "https://www.youtube.com/signin?action_handle_signin=true&next=https%3A%2F%2Fmusic.youtube.com%2F";
    let url = format!(
        "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue={}",
        url_encode(next)
    );
    let (tx, rx) = tokio::sync::oneshot::channel();
    let done: Done = Arc::new(Mutex::new(Some(tx)));
    let d2 = done.clone();
    let hidden = std::env::var_os("BITCHORD_HIDE_WINDOW").is_some_and(|v| !v.is_empty());
    // Para probar el login con la app oculta: solo esta ventana a la vista.
    let hidden = hidden && std::env::var_os("BITCHORD_LOGIN_VISIBLE").is_none();
    let mut b = WebviewWindowBuilder::new(
        app,
        LABEL,
        WebviewUrl::External(url.parse().map_err(|e| format!("{e}"))?),
    )
    .title(title)
    .inner_size(500.0, 740.0)
    .data_directory(data_dir)
    .visible(!hidden)
    .on_page_load(move |w, p| {
        if p.event() != PageLoadEvent::Finished
            || !p.url().as_str().starts_with("https://music.youtube.com")
        {
            return;
        }
        let done = d2.clone();
        tauri::async_runtime::spawn(async move {
            let w2 = w.clone();
            // `cookies()` se bloquea si se llama desde el hilo de la ventana.
            let cookie = tauri::async_runtime::spawn_blocking(move || cookie_header(&w2))
                .await
                .ok()
                .flatten();
            if let Some(c) = cookie {
                eprintln!("[login] sesión iniciada");
                finish(&done, Some(c));
                let _ = w.destroy();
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
    let d3 = done.clone();
    w.on_window_event(move |e| {
        if let WindowEvent::Destroyed = e {
            finish(&d3, None);
        }
    });
    if let Ok(s) = std::env::var("BITCHORD_LOGIN_CLOSE_AFTER_MS") {
        // Para la prueba oculta: cerrar la ventana como si el usuario la cerrara.
        let ms = s.parse().unwrap_or(5000);
        let w = w.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            eprintln!(
                "[login] url al cerrar: {}",
                w.url()
                    .map(|u| u.host_str().unwrap_or_default().to_owned())
                    .unwrap_or_default()
            );
            let _ = w.destroy();
        });
    }
    Ok(rx.await.unwrap_or(None))
}

/// `session.fromPartition(PARTITION).clearStorageData()`.
pub async fn clear(app: Option<&AppHandle>, data_dir: &Path) {
    if let Some(w) = app.and_then(|a| a.get_webview_window(LABEL)) {
        let _ = w.destroy();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    if !data_dir.exists() {
        return;
    }
    if std::fs::remove_dir_all(data_dir).is_err() || data_dir.exists() {
        let _ = std::fs::write(parent_dir(data_dir).join(CLEAR_MARK), b"");
    }
}
