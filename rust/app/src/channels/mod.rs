//! Canales de `window.bc` portados, por grupos (ADR-026). Cada grupo es un módulo.

use serde_json::Value;

use crate::{ChannelResult, Ctx};

mod app;
mod downloads;
mod fonts;
pub mod local;
mod settings;
mod webdav;
pub mod youtube;

/// Canales con port en Rust. Un canal entra aquí solo cuando sus grabaciones coinciden (o, si no
/// tiene grabaciones, cuando sus tests cubren cada camino del original).
pub const PORTED: &[&str] = &[
    "gpu-start",
    "app-relaunch",
    "settings-get",
    "settings-set",
    "settings-defaults",
    "lyrics-providers",
    "font-status",
    "font-import",
    "font-faces",
    "local-tracks",
    "local-details",
    "local-rescan",
    "local-folders",
    "local-folder-get",
    "local-folder-rename",
    "local-folder-cover-data",
    "local-folder-cover-remove",
    "local-folder-open",
    "local-folder-rescan",
    "lyrics",
    "spicy-test",
    "listenbrainz-validate",
    "lastfm-begin",
    "lastfm-finish",
    "lastfm-logout",
    "webdav-servers",
    "webdav-add",
    "webdav-test",
    "webdav-remove",
    "webdav-tracks",
    "webdav-rescan",
    "downloads",
    "download",
    "download-cancel",
    "download-remove",
    "download-show",
    "choose-folder",
    "update-check",
    "update-download",
    "update-cancel",
    "update-install",
    // YouTube: en modo mock (src/mock.js); con YouTube de verdad, aún «no portado» (ADR-013).
    "yt-status",
    "home",
    "search",
    "suggestions",
    "album",
    "playlist",
    "artist",
    "up-next",
    "prefetch",
    "refresh-stream",
    "stream-info",
    "account",
    "library",
    "history",
    "rate",
    "account-playlists",
    "yt-playlist-add",
    "yt-playlist-delete",
    "yt-playlist-rename",
    "yt-playlist-create",
    "yt-feedback",
    "canvas-for",
    "yt-covers",
    // Spotify: en mock y con el Spotify falso (ADR-031); con el de verdad, la sesión aún «no portado».
    "spotify-status",
    "spotify-connect",
    "spotify-disconnect",
    "spotify-playlists",
    "spotify-link",
    "spotify-view",
    "spotify-unlink",
    "spotify-sync",
    "spotify-auto",
    "yt-cover-data",
    "yt-cover-remove",
    "login-cookie",
    "logout",
];

fn arg(args: &[Value], i: usize) -> &Value {
    args.get(i).unwrap_or(&Value::Null)
}

/// `None`: el canal no está portado.
pub async fn handle(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<ChannelResult> {
    const YT_ANY: [&str; 8] = [
        "login",
        "yt-covers",
        "yt-cover-data",
        "yt-cover-remove",
        "stream-info",
        "prefetch",
        "login-cookie",
        "logout",
    ];
    if ch.starts_with("spotify-") {
        return crate::spotify::handle(ctx, ch, args).await;
    }
    if YT_ANY.contains(&ch) {
        return youtube::handle_any(ctx, ch, args).await;
    }
    if let Some(r) = youtube::handle_mock(ctx, ch, args).await {
        return Some(r);
    }
    const YT_REAL: [&str; 19] = [
        "yt-status",
        "home",
        "search",
        "suggestions",
        "album",
        "playlist",
        "artist",
        "up-next",
        "refresh-stream",
        "account",
        "library",
        "history",
        "rate",
        "account-playlists",
        "yt-playlist-add",
        "yt-playlist-delete",
        "yt-playlist-rename",
        "yt-playlist-create",
        "yt-feedback",
    ];
    if !ctx.mock && YT_REAL.contains(&ch) {
        return youtube::handle_real(ctx, ch, args).await;
    }
    Some(match ch {
        "gpu-start" => app::gpu_start(ctx),
        "app-relaunch" => app::relaunch(ctx),
        "settings-get" => settings::get(ctx),
        "settings-set" => settings::set(ctx, args),
        "settings-defaults" => settings::defaults(),
        "lyrics-providers" => settings::lyrics_providers(),
        "font-status" => fonts::status(ctx),
        "font-import" => fonts::import(ctx),
        "font-faces" => fonts::faces(ctx),
        "local-tracks" => local::tracks(ctx),
        "local-details" => local::details(ctx, args),
        "local-rescan" => local::rescan_all(ctx).await,
        "local-folders" => local::folders(ctx),
        "local-folder-get" => local::folder_get(ctx, args),
        "local-folder-rename" => local::folder_rename(ctx, args),
        "local-folder-cover-data" => local::folder_cover_data(ctx, args),
        "local-folder-cover-remove" => local::folder_cover_remove(ctx, args),
        "local-folder-open" => local::folder_open(ctx, args),
        "local-folder-rescan" => local::folder_rescan(ctx, args).await,
        // En modo mock, `main.js` carga `src/mock.js` en lugar de `src/lyrics.js`.
        "lyrics" if ctx.mock => Ok(crate::lyrics::mock_lyrics(arg(args, 0), arg(args, 1))),
        "lyrics" => {
            return crate::lyrics::fetch_lyrics(&ctx.lyrics, arg(args, 0), arg(args, 1)).await
        }
        // En modo mock lo responde `youtube::handle_mock` (BITCHORD_MOCK_CANVAS).
        "canvas-for" => Ok(crate::canvas::canvas_for(ctx, arg(args, 0)).await),
        "spicy-test" if ctx.mock => Ok(crate::lyrics::mock_test_spicy(arg(args, 0))),
        "spicy-test" => Ok(crate::lyrics::test_spicy(arg(args, 0)).await),
        "listenbrainz-validate" => crate::scrobble::validate_listenbrainz(arg(args, 0)).await,
        "lastfm-begin" => crate::scrobble::lastfm_begin(ctx).await,
        "lastfm-finish" => crate::scrobble::lastfm_finish(ctx).await,
        "lastfm-logout" => {
            ctx.settings()
                .set(&serde_json::json!({ "lastfmSession": "", "lastfmUser": "" }));
            Ok(Value::Bool(true))
        }
        "webdav-servers" => webdav::servers(ctx),
        "webdav-add" => webdav::add(ctx, args).await,
        "webdav-test" => webdav::test(ctx, args).await,
        "webdav-remove" => webdav::remove(ctx, args),
        "webdav-tracks" => webdav::tracks(ctx),
        "webdav-rescan" => webdav::rescan(ctx).await,
        "downloads" => downloads::downloads(ctx),
        "download" => downloads::download(ctx, args),
        "download-cancel" => downloads::cancel(ctx, args),
        "download-remove" => downloads::remove(ctx, args),
        "download-show" => downloads::show(ctx, args),
        "choose-folder" => downloads::choose_folder(ctx, args),
        "update-check" => ctx.updater.check(&ctx.version, &ctx.lang(), ctx.mock).await,
        "update-download" => {
            let host = ctx.host.clone();
            let progress = move |got: f64, total: f64| {
                host.emit("update-progress", &serde_json::json!({ "got": crate::js::num(got), "total": crate::js::num(total) }))
            };
            return ctx.updater.download(&ctx.lang(), ctx.mock, progress).await;
        }
        "update-cancel" => Ok(Value::Bool(true)),
        "update-install" => {
            let r = ctx.updater.install(&ctx.lang(), ctx.mock)?;
            if r.is_ok() {
                // El instalador espera a que BitChord se cierre.
                ctx.host.quit(400);
            }
            r.map(|_| Value::Bool(true))
        }
        _ => return None,
    })
}
