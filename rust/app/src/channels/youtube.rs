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
pub fn handle_any(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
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
            if !ctx.mock {
                return None;
            }
            Ok(mock_yt::stream_info())
        }
        "prefetch" => {
            let id = arg(args, 0).map(js::to_display).unwrap_or_default();
            if ctx.downloads.local_path(&id).is_some() {
                return Some(Ok(json!(true)));
            }
            if !ctx.mock {
                return None;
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
                // `applyYtConfig()` y `yt.accountInfo()`: grupo YouTube de verdad.
                return None;
            }
            Ok(Value::Null)
        }
        "logout" => {
            let _ = ctx.auth.save_cookie(None);
            // (La sesión de la ventana de login se borra con el login de verdad.)
            Ok(json!(true))
        }
        _ => return None,
    })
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
