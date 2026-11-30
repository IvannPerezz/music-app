//! Grupo «YouTube» (`main.js`). En modo mock, con los datos de `src/mock.js` (`mock_yt.rs`); con
//! YouTube de verdad aún no está portado (ADR-013): esos canales devuelven `None`.
//! Las portadas propias de las playlists (`src/playlists.js`) y la cookie (`auth.bin`) son las
//! de verdad en los dos modos, como en `main.js`.

use serde_json::{json, Map, Value};

use crate::{js, mock_yt, ChannelResult, Ctx};

fn arg(args: &[Value], i: usize) -> Option<&Value> {
    args.get(i)
}

/// `downloads.mimeFor(file)`.
fn mime_for(file: &str) -> &'static str {
    match crate::nodepath::extname(file).to_lowercase().as_str() {
        ".opus" | ".ogg" => "audio/ogg",
        ".m4a" | ".mp4" => "audio/mp4",
        ".aac" => "audio/aac",
        ".mp3" => "audio/mpeg",
        ".flac" => "audio/flac",
        ".wav" => "audio/wav",
        ".webm" | ".weba" => "audio/webm",
        _ => "application/octet-stream",
    }
}

/// Canales que no dependen del modo.
pub async fn handle_any(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    Some(match ch {
        "yt-covers" => Ok(ctx.playlists.yt_cover_map()),
        "yt-cover-data" => {
            let id = arg(args, 0)
                .map(js::to_display)
                .unwrap_or_else(|| "undefined".into());
            let bytes = crate::value_bytes(arg(args, 1).unwrap_or(&Value::Null));
            ctx.playlists.set_yt_cover(
                &id,
                &bytes,
                ctx.tr("No se pudo leer la imagen (usa JPG, PNG, WebP o BMP)"),
            )
        }
        "yt-cover-remove" => {
            let id = arg(args, 0)
                .map(js::to_display)
                .unwrap_or_else(|| "undefined".into());
            ctx.playlists.remove_yt_cover(&id);
            Ok(json!(true))
        }
        "stream-info" => {
            let id = arg(args, 0).map(js::to_display).unwrap_or_default();
            if let Some(d) = ctx.downloads.entry(&id) {
                let mut m = Map::new();
                m.insert(
                    "mime".into(),
                    json!(mime_for(d["path"].as_str().unwrap_or_default())),
                );
                for k in ["codec", "bitrate"] {
                    if let Some(v) = d.get(k) {
                        m.insert(k.into(), v.clone());
                    }
                }
                m.insert("client".into(), json!("descargada"));
                if let Some(v) = d.get("size") {
                    m.insert("size".into(), v.clone());
                }
                return Some(Ok(Value::Object(m)));
            }
            if let Some(alt) = ctx
                .sources
                .used_for(&id)
                .filter(|a| a["client"] == json!("JioSaavn"))
            {
                return Some(Ok(alt));
            }
            if !ctx.mock {
                return handle_real_stream(ctx, ch, &json!(id)).await;
            }
            Ok(mock_yt::stream_info())
        }
        "prefetch" => {
            let id = arg(args, 0).map(js::to_display).unwrap_or_default();
            if ctx.downloads.local_path(&id).is_some() {
                return Some(Ok(json!(true)));
            }
            if !ctx.mock {
                return handle_real_stream(ctx, ch, arg(args, 0).unwrap_or(&Value::Null)).await;
            }
            Ok(json!(true))
        }
        "login-cookie" => {
            let cookie = arg(args, 0)
                .filter(|c| js::truthy(c))
                .map(js::to_display)
                .unwrap_or_default();
            if !cookie.contains("SAPISID=") {
                return Some(Err(ctx.tr(
                    "La cookie no parece de una sesión de YouTube (falta SAPISID).",
                )));
            }
            if let Err(e) = ctx.auth.save_cookie(Some(js::trim(&cookie))) {
                return Some(Err(e));
            }
            if !ctx.mock {
                configure(ctx).await;
                return yt(ctx, "accountInfo", vec![]).await;
            }
            Ok(Value::Null)
        }
        "login" => {
            let title = ctx.tr("Iniciar sesión con Google");
            let cookie = match ctx.host.login(title, login_dir(ctx)).await {
                Err(e) if e.starts_with(crate::NOT_PORTED) => return None,
                Err(e) => return Some(Err(e)),
                Ok(None) => return Some(Ok(Value::Null)),
                Ok(Some(c)) => c,
            };
            if let Err(e) = ctx.auth.save_cookie(Some(&cookie)) {
                return Some(Err(e));
            }
            if !ctx.mock {
                configure(ctx).await;
                return yt(ctx, "accountInfo", vec![]).await;
            }
            Ok(Value::Null)
        }
        "logout" => {
            let _ = ctx.auth.save_cookie(None);
            ctx.host.clear_login(login_dir(ctx)).await;
            if !ctx.mock {
                configure(ctx).await;
            }
            Ok(json!(true))
        }
        _ => return None,
    })
}

/// Los datos de la ventana de login (la partición `persist:google-login` de Electron).
fn login_dir(ctx: &Ctx) -> std::path::PathBuf {
    ctx.user_data.join("google-login")
}

/// `settings.maxKbps(settings.get('streamQuality'))`.
fn max_kbps(ctx: &Ctx) -> Value {
    match ctx.settings().get("streamQuality").as_str() {
        Some("low") => json!(64),
        Some("normal") => json!(96),
        Some("high") => json!(160),
        _ => json!(9999),
    }
}

/// El resultado de una llamada a `yt.js`; «no portado» (sin ventana de YouTube) es `None`.
async fn yt(ctx: &Ctx, name: &str, args: Vec<Value>) -> Option<ChannelResult> {
    match ctx.host.yt_call(name, args).await {
        Err(e) if e.starts_with(crate::NOT_PORTED) => None,
        r => Some(r),
    }
}

/// `applyYtConfig()`: la cookie, el idioma y la región de YouTube Music.
pub async fn configure(ctx: &Ctx) {
    let cookie = ctx
        .auth
        .load_cookie()
        .map(Value::String)
        .unwrap_or(Value::Null);
    let opts = json!({
        "cachePath": ctx.user_data.join("yt-cache").display().to_string(),
        "cookie": cookie,
        "lang": ctx.settings().get("language"),
        "location": ctx.settings().get("region"),
    });
    if let Err(e) = ctx.host.yt_call("configure", vec![opts]).await {
        eprintln!("[yt] configure: {e}");
    }
}

/// Con YouTube de verdad: las mismas llamadas que `main.js` hace a `yt.js`.
pub async fn handle_real(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    if ctx.mock {
        return None;
    }
    let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
    match ch {
        "yt-status" => yt(ctx, "blockStatus", vec![]).await,
        "home" => yt(ctx, "home", vec![]).await,
        "search" => yt(ctx, "search", vec![a(0), a(1)]).await,
        "suggestions" => yt(ctx, "suggestions", vec![a(0)]).await,
        "album" => yt(ctx, "album", vec![a(0)]).await,
        "playlist" => yt(ctx, "playlist", vec![a(0)]).await,
        "artist" => yt(ctx, "artist", vec![a(0)]).await,
        "up-next" => yt(ctx, "upNext", vec![a(0)]).await,
        "refresh-stream" => {
            let opts = json!({ "fresh": true, "maxKbps": max_kbps(ctx) });
            yt(ctx, "resolveStream", vec![a(0), opts])
                .await
                .map(|r| r.map(|_| json!(true)))
        }
        "account" => yt(ctx, "account", vec![]).await,
        "library" => yt(ctx, "library", vec![]).await,
        "history" => yt(ctx, "history", vec![]).await,
        "rate" => yt(ctx, "rate", vec![a(0), a(1)]).await,
        "account-playlists" => yt(ctx, "accountPlaylists", vec![]).await,
        "yt-playlist-add" => yt(ctx, "addToAccountPlaylist", vec![a(0), a(1)]).await,
        "yt-playlist-delete" => yt(ctx, "deleteAccountPlaylist", vec![a(0)]).await,
        "yt-playlist-rename" => yt(ctx, "renameAccountPlaylist", vec![a(0), a(1)]).await,
        "yt-playlist-create" => yt(ctx, "createAccountPlaylist", vec![a(0), a(1)]).await,
        "yt-feedback" => yt(ctx, "sendFeedback", vec![a(0)]).await,
        _ => None,
    }
}

/// `prefetch` y `stream-info` con YouTube de verdad (lo de las descargas ya se miró antes).
pub async fn handle_real_stream(ctx: &Ctx, ch: &str, id: &Value) -> Option<ChannelResult> {
    match ch {
        "prefetch" => {
            let opts = json!({ "maxKbps": max_kbps(ctx) });
            yt(ctx, "resolveStream", vec![id.clone(), opts])
                .await
                .map(|r| r.map(|_| json!(true)))
        }
        "stream-info" => yt(ctx, "streamInfo", vec![id.clone()]).await,
        _ => None,
    }
}

/// Modo mock: `src/mock.js`.
pub async fn handle_mock(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    if !ctx.mock {
        return None;
    }
    Some(match ch {
        "yt-status" => Ok(json!({ "blocked": false })),
        "home" => Ok(mock_yt::home()),
        "search" => Ok(mock_yt::search(arg(args, 0).unwrap_or(&Value::Null))),
        "suggestions" => Ok(mock_yt::suggestions(arg(args, 0))),
        "album" => Ok(mock_yt::album(arg(args, 0))),
        "playlist" => Ok(mock_yt::playlist(arg(args, 0))),
        "artist" => Ok(mock_yt::artist(arg(args, 0))),
        "up-next" => Ok(mock_yt::up_next()),
        "refresh-stream" => Ok(json!(true)),
        "account" => Ok(
            if std::env::var_os("BITCHORD_MOCK_ACCOUNT").is_some_and(|v| !v.is_empty()) {
                json!({ "name": "Prueba", "email": "prueba@example.com", "photo": null })
            } else {
                Value::Null
            },
        ),
        "library" => Ok(mock_yt::library()),
        "history" => Ok(mock_yt::history()),
        "rate" => Ok(json!(true)),
        "account-playlists" => Ok(mock_yt::account_playlists()),
        "yt-playlist-add" => mock_yt::add_to_account_playlist(arg(args, 1)),
        "yt-playlist-delete" => {
            mock_yt::delete_account_playlist(arg(args, 0).unwrap_or(&Value::Null))
        }
        "yt-playlist-rename" | "yt-feedback" => Ok(json!(true)),
        "yt-playlist-create" => {
            // `createAccountPlaylist(title, ids)` del mock: 50 ms por cada 50 canciones, y un id que
            // sale de la longitud del título.
            let n = match arg(args, 1) {
                Some(Value::Array(a)) => a.len(),
                _ => 0,
            };
            let mut i = 0;
            while i <= n {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                i += 50;
            }
            match arg(args, 0) {
                Some(Value::String(s)) => Ok(json!(format!("PLmock{}", s.encode_utf16().count()))),
                Some(Value::Array(a)) => Ok(json!(format!("PLmock{}", a.len()))),
                None => Err("Cannot read properties of undefined (reading 'length')".into()),
                Some(Value::Null) => {
                    Err("Cannot read properties of null (reading 'length')".into())
                }
                Some(_) => Ok(json!("PLmockundefined")),
            }
        }
        "canvas-for" => Ok(match std::env::var("BITCHORD_MOCK_CANVAS") {
            Ok(u) if !u.is_empty() => json!({ "url": u, "source": "prueba" }),
            _ => Value::Null,
        }),
        _ => return None,
    })
}
