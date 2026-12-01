//! Port de `src/spotify-sync.js`, de `matchTrack` (`src/spotify-match.js`, con la puntuación del
//! crate `spotify-match-rs`, ADR-032) y de lo que no es ventana en `src/spotify-web.js`.
//!
//! Tres modos, como el original en `rust-port` (ADR-031): mock (`src/spotify-sync.js` con
//! `BITCHORD_MOCK=1`), un Spotify falso (`BITCHORD_SPOTIFY_FAKE=<url>`: sin ventanas, token fijo)
//! y el de verdad, cuyo inicio de sesión y token (ventanas de WebView2, ADR-033) aún responden
//! «no portado».

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::{http, js, Ctx, NOT_PORTED};

const LIKED: &str = "__liked__";
const AUTO_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Persisted queries de open.spotify.com (de la app oficial de BitChord, octubre de 2026).
const OPS: [(&str, &str); 3] = [
    (
        "libraryV3",
        "973e511ca44261fda7eebac8b653155e7caee3675abb4fb110cc1b8c78b091c3",
    ),
    (
        "fetchPlaylist",
        "346811f856fb0b7e4f6c59f8ebea78dd081c6e2fb01b77c954b26259d5fc6763",
    ),
    (
        "fetchLibraryTracks",
        "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240",
    ),
];

type Link = Arc<Mutex<Map<String, Value>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// De dónde salen la sesión y los datos de Spotify.
#[derive(Clone, PartialEq)]
enum Web {
    Mock,
    Fake(String),
    Real,
}

/// `cfg` de `src/spotify-sync.js`: `{ user, auto, links }` (más lo que traiga el archivo). Los
/// enlaces se guardan aparte, cada uno compartido, porque el original cambia el mismo objeto
/// mientras sincroniza y `status()` lo ve a medias.
struct Cfg {
    rest: Map<String, Value>,
    links: Vec<Link>,
}

pub struct Spotify {
    file: PathBuf,
    web: Web,
    cfg: Mutex<Cfg>,
    busy: Mutex<Option<Map<String, Value>>>,
    /// `cache` de `matchTrack`: clave → canción encontrada (o ninguna).
    matches: Mutex<Vec<(String, Value)>>,
}

/// Lo que las pruebas ponen en el proceso principal (`globalThis.__mockSpotifyExtra`).
static MOCK_EXTRA: Mutex<Option<Value>> = Mutex::new(None);

/// `{"global": nombre, "value": …}` de una grabación (`ipc-replay`).
pub fn set_test_global(name: &str, value: &Value) {
    if name == "__mockSpotifyExtra" {
        *lock(&MOCK_EXTRA) = Some(value.clone());
    }
}

impl Spotify {
    /// `init(userData)`.
    pub fn load(user_data: &std::path::Path, mock: bool) -> Self {
        let web = match std::env::var("BITCHORD_SPOTIFY_FAKE") {
            Ok(u) if !u.is_empty() => Web::Fake(u),
            _ if mock => Web::Mock,
            _ => Web::Real,
        };
        let file = user_data.join("spotify.json");
        let mut rest = Map::new();
        rest.insert("user".into(), Value::Null);
        rest.insert("auto".into(), Value::Bool(true));
        rest.insert("links".into(), json!([]));
        if let Some(v) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            for (k, v) in js::spread_entries(&v) {
                rest.insert(k, http::js_numbers(v));
            }
        }
        let links = match rest.get_mut("links").map(Value::take) {
            Some(Value::Array(a)) => a
                .into_iter()
                .map(|l| Arc::new(Mutex::new(l.as_object().cloned().unwrap_or_default())))
                .collect(),
            _ => Vec::new(),
        };
        let s = Self {
            file,
            web,
            cfg: Mutex::new(Cfg { rest, links }),
            busy: Mutex::new(None),
            matches: Mutex::new(Vec::new()),
        };
        // Vinculado con una app de desarrollador antes de la v0.6.50: hay que volver a entrar.
        let legacy = {
            let mut c = lock(&s.cfg);
            let old = c.rest.contains_key("clientId") || c.rest.contains_key("token");
            if old {
                c.rest.shift_remove("clientId");
                c.rest.shift_remove("token");
                c.rest.insert("user".into(), Value::Null);
            }
            old
        };
        if legacy {
            s.save();
        }
        if s.web == Web::Mock && std::env::var("BITCHORD_MOCK_SPOTIFY").as_deref() == Ok("1") {
            lock(&s.cfg)
                .rest
                .insert("user".into(), json!({ "id": "iv", "name": "Iván" }));
        }
        s
    }

    fn cfg_value(&self) -> Value {
        let c = lock(&self.cfg);
        let mut m = c.rest.clone();
        let links = c.links.iter().map(|l| Value::Object(lock(l).clone()));
        m.insert("links".into(), Value::Array(links.collect()));
        Value::Object(m)
    }

    fn save(&self) {
        let tmp = self.file.with_extension("json.tmp");
        let text = self.cfg_value().to_string();
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &self.file);
        }
    }

    fn user(&self) -> Value {
        lock(&self.cfg)
            .rest
            .get("user")
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn set_user(&self, u: Value) {
        lock(&self.cfg).rest.insert("user".into(), u);
    }

    fn find(&self, id: &Value) -> Option<Link> {
        let c = lock(&self.cfg);
        c.links
            .iter()
            .find(|l| lock(l).get("id") == Some(id))
            .cloned()
    }

    /// `status()`.
    pub fn status(&self) -> Value {
        let c = lock(&self.cfg);
        let user = c.rest.get("user").cloned().unwrap_or(Value::Null);
        let links: Vec<Value> = c
            .links
            .iter()
            .map(|l| {
                let mut m = lock(l).clone();
                for k in ["matches", "added", "order"] {
                    m.shift_remove(k);
                }
                Value::Object(m)
            })
            .collect();
        json!({
            "connected": js::truthy(&user),
            "user": user,
            "auto": c.rest.get("auto") != Some(&Value::Bool(false)),
            "busy": lock(&self.busy).clone().map(Value::Object),
            "links": links,
        })
    }
}

fn notify(ctx: &Ctx) {
    ctx.host.emit("spotify-sync", &ctx.spotify.status());
}

fn tr(ctx: &Ctx, s: &str) -> String {
    ctx.tr(s)
}

fn tr_n(ctx: &Ctx, s: &str, vars: &[(&str, String)]) -> String {
    crate::i18n::tr(&ctx.lang(), s, Some(vars))
}

async fn sleep_ms(ms: f64) {
    tokio::time::sleep(Duration::from_millis(ms.max(0.0) as u64)).await;
}

/// `Math.random()`.
fn random() -> f64 {
    (RandomState::new().hash_one(js::now_ms().to_bits()) >> 11) as f64 / (1u64 << 53) as f64
}

// ---------------------------------------------------------------- sesión (src/spotify-web.js)

/// Una función de la ventana de Spotify (`Host::spotify_web`, solo con el Spotify de verdad).
async fn host_web(ctx: &Ctx, what: &str, arg: Value) -> Result<Value, String> {
    let dir = ctx.user_data.join("spotify-login");
    ctx.host.spotify_web(what, dir, arg).await
}

/// `web.seenOps`: las consultas que ha hecho el reproductor web (vacío sin él).
async fn seen_ops(ctx: &Ctx) -> Map<String, Value> {
    if ctx.spotify.web != Web::Real {
        return Map::new();
    }
    match host_web(ctx, "seenOps", Value::Null).await {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

async fn fake_post(base: &str, path: &str) -> Result<bool, String> {
    let r = http::post(
        &format!("{base}{path}"),
        &[("Accept", "*/*")],
        String::new(),
    )
    .await
    .ok_or("fetch failed")?;
    Ok(r.ok())
}

/// `web.signedIn()`.
async fn signed_in(ctx: &Ctx) -> Result<bool, String> {
    match &ctx.spotify.web {
        Web::Fake(base) => {
            let r = http::get(
                &format!("{base}/signed-in"),
                &[("Accept", "*/*")],
                Duration::from_secs(60),
            )
            .await
            .ok_or("fetch failed")?;
            let j = r.json().ok_or("Unexpected token in JSON")?;
            Ok(j["signedIn"] == Value::Bool(true))
        }
        Web::Real => Ok(host_web(ctx, "signedIn", Value::Null).await? == Value::Bool(true)),
        Web::Mock => Ok(true),
    }
}

/// `web.token()`: `(bearer, clientToken)`.
async fn token(ctx: &Ctx, fresh: bool) -> Result<(String, Option<String>), String> {
    if ctx.spotify.web != Web::Real {
        return Ok(("token-falso".into(), Some("cliente-falso".into())));
    }
    let error = tr(
        ctx,
        "Spotify no ha respondido. Comprueba la conexión o vuelve a iniciar sesión en Spotify.",
    );
    let t = host_web(ctx, "token", json!({ "fresh": fresh, "error": error })).await?;
    let client = t["clientToken"].as_str().map(str::to_owned);
    Ok((js::to_display(&t["bearer"]), client))
}

/// `web.login()`: `true` si se inició sesión, `false` si se cerró la ventana.
async fn login(ctx: &Ctx) -> Result<bool, String> {
    match &ctx.spotify.web {
        Web::Fake(base) => fake_post(base, "/login").await,
        Web::Real => {
            let title = tr(ctx, "Iniciar sesión en Spotify");
            Ok(host_web(ctx, "login", json!({ "title": title })).await? == Value::Bool(true))
        }
        Web::Mock => Ok(true),
    }
}

/// `web.logout()`.
async fn logout(ctx: &Ctx) -> Result<(), String> {
    match &ctx.spotify.web {
        Web::Fake(base) => fake_post(base, "/logout").await.map(|_| ()),
        Web::Mock => Ok(()),
        Web::Real => host_web(ctx, "logout", Value::Null).await.map(|_| ()),
    }
}

// ---------------------------------------------------------------- canales

/// Un canal `spotify-*`. `None`: aún no portado en este modo (Spotify de verdad, parte c).
pub async fn handle(ctx: &Ctx, ch: &str, args: &[Value]) -> Option<Result<Value, String>> {
    let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
    let r = match ch {
        "spotify-status" => Ok(ctx.spotify.status()),
        "spotify-connect" => connect(ctx).await,
        "spotify-disconnect" => disconnect(ctx).await,
        "spotify-playlists" => playlists(ctx).await,
        "spotify-link" => link(ctx, &a(0), &a(1), &a(2)),
        "spotify-view" => view(ctx, &a(0)),
        "spotify-unlink" => unlink(ctx, &a(0)),
        "spotify-sync" => sync(ctx, &a(0), &a(1)).await,
        "spotify-auto" => {
            let on = js::truthy(&a(0));
            lock(&ctx.spotify.cfg)
                .rest
                .insert("auto".into(), Value::Bool(on));
            ctx.spotify.save();
            Ok(ctx.spotify.status())
        }
        _ => return None,
    };
    match r {
        Err(e) if e.starts_with(NOT_PORTED) => None,
        r => Some(r),
    }
}

async fn connect(ctx: &Ctx) -> Result<Value, String> {
    let sp = &ctx.spotify;
    if sp.web == Web::Mock {
        sp.set_user(json!({ "id": "iv", "name": "Iván" }));
        sp.save();
        notify(ctx);
        return Ok(sp.status());
    }
    if !login(ctx).await? {
        return Err(tr(ctx, "Cancelado"));
    }
    let user = profile(ctx)
        .await
        .unwrap_or_else(|| json!({ "id": null, "name": "" }));
    let name = js::truthy_str(&user["name"])
        .unwrap_or("(sin nombre)")
        .to_owned();
    sp.set_user(user);
    sp.save();
    notify(ctx);
    eprintln!("[spotify] sesión iniciada como {name}");
    Ok(sp.status())
}

async fn disconnect(ctx: &Ctx) -> Result<Value, String> {
    logout(ctx).await?;
    ctx.spotify.set_user(Value::Null);
    ctx.spotify.save();
    notify(ctx);
    Ok(ctx.spotify.status())
}

/// El nombre y el id de quien inició sesión, de la consulta de perfil del reproductor web.
async fn profile(ctx: &Ctx) -> Option<Value> {
    if let Err(e) = token(ctx, true).await {
        eprintln!("[spotify] perfil {e}");
        return None;
    }
    // Las consultas de la página aparecen en sus primeros segundos.
    sleep_ms(6000.0).await;
    let hash = seen_ops(ctx).await.get("profileAttributes").cloned();
    let Some(hash) = hash else {
        eprintln!("[spotify] el reproductor web no pidió el perfil; sin nombre de usuario");
        return None;
    };
    let j = match gql(ctx, "profileAttributes", json!({}), Some(hash)).await {
        Ok(j) => j,
        Err(e) => {
            eprintln!("[spotify] perfil {e}");
            return None;
        }
    };
    let p = &j["data"]["me"]["profile"];
    if !js::truthy(p) {
        return None;
    }
    let from_uri = p["uri"]
        .as_str()
        .and_then(|u| u.split(':').next_back())
        .filter(|s| !s.is_empty());
    let id = js::truthy_str(&p["username"])
        .or(from_uri)
        .map(|s| json!(s))
        .unwrap_or(Value::Null);
    let name = [&p["name"], &p["username"]]
        .into_iter()
        .find(|v| js::truthy(v))
        .cloned();
    Some(json!({ "id": id, "name": name.unwrap_or(json!("")) }))
}

/// Una consulta GraphQL de open.spotify.com (con reintentos: 429, y 401/400 con token nuevo).
async fn gql(ctx: &Ctx, op: &str, variables: Value, hash: Option<Value>) -> Result<Value, String> {
    let mut tries = 0;
    loop {
        if !signed_in(ctx).await? {
            ctx.spotify.set_user(Value::Null);
            ctx.spotify.save();
            notify(ctx);
            return Err(tr(
                ctx,
                "La sesión de Spotify ha caducado. Vuelve a iniciar sesión en Spotify (Importar).",
            ));
        }
        let (bearer, client) = token(ctx, tries > 0).await?;
        let seen = seen_ops(ctx).await;
        let hash = hash
            .clone()
            .or_else(|| seen.get(op).cloned())
            .unwrap_or_else(|| json!(OPS.iter().find(|(k, _)| *k == op).map(|(_, h)| *h)));
        let body = json!({ "variables": variables, "operationName": op, "extensions": { "persistedQuery": { "version": 1, "sha256Hash": hash } } });
        let auth = format!("Bearer {bearer}");
        let mut headers = vec![("Authorization", auth.as_str())];
        if let Some(c) = &client {
            headers.push(("client-token", c.as_str()));
        }
        headers.extend([
            ("Accept", "application/json"),
            ("Content-Type", "application/json;charset=UTF-8"),
            ("app-platform", "WebPlayer"),
            ("Origin", "https://open.spotify.com"),
            ("Referer", "https://open.spotify.com/"),
        ]);
        let base = match &ctx.spotify.web {
            Web::Fake(b) => b.clone(),
            _ => "https://api-partner.spotify.com".into(),
        };
        let url = format!("{base}/pathfinder/v2/query");
        let r = http::post(&url, &headers, body.to_string())
            .await
            .ok_or("fetch failed")?;
        if r.status == 429 && tries < 3 {
            // `+r.headers.get('retry-after') || 5`, hasta 30 s.
            let after = r
                .header("retry-after")
                .and_then(|s| js::trim(&s).parse::<f64>().ok());
            let after = after.filter(|n| *n != 0.0 && !n.is_nan()).unwrap_or(5.0);
            sleep_ms(after.min(30.0) * 1000.0).await;
            tries += 1;
            continue;
        }
        if (r.status == 401 || r.status == 400) && tries < 1 {
            tries += 1;
            continue;
        }
        let j = r.json().unwrap_or_else(|| json!({}));
        if j.is_null() {
            return Err("Cannot read properties of null (reading 'errors')".into());
        }
        let err = j["errors"][0].get("message").filter(|m| js::truthy(m));
        if !r.ok() || err.is_some() {
            let status_text = reqwest::StatusCode::from_u16(r.status)
                .ok()
                .and_then(|s| s.canonical_reason())
                .unwrap_or("");
            let e = err
                .map(js::to_display)
                .unwrap_or_else(|| status_text.to_owned());
            return Err(tr_n(
                ctx,
                "Spotify respondió {s}: {e}",
                &[("s", r.status.to_string()), ("e", e)],
            ));
        }
        return Ok(j);
    }
}

/// `largest(images)`: Spotify da los tamaños sin orden fijo: el más ancho.
fn largest(images: &Value) -> Result<Value, String> {
    let sources = &images["items"][0]["sources"];
    let list: &[Value] = match sources {
        Value::Array(a) => a,
        v if !js::truthy(v) => &[],
        _ => return Err("(images?.items?.[0]?.sources || []).slice is not a function".into()),
    };
    let width = |v: &Value| v["width"].as_f64().filter(|w| *w != 0.0).unwrap_or(0.0);
    let mut sorted: Vec<&Value> = list.iter().collect();
    sorted.sort_by(|a, b| width(b).total_cmp(&width(a)));
    let url = sorted.first().map(|s| &s["url"]).filter(|u| js::truthy(u));
    Ok(url.cloned().unwrap_or(json!("")))
}

/// `artistsOf(d)`.
fn artists_of(d: &Value) -> String {
    let items = d["artists"]["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let names = items
        .iter()
        .map(|a| &a["profile"]["name"])
        .filter(|n| js::truthy(n));
    names.map(js::to_display).collect::<Vec<_>>().join(", ")
}

/// `trackOf(d, uri)`: `{ sid, title, artist, album, uri }` o `None`.
fn track_of(d: &Value, uri: Option<&Value>) -> Option<Value> {
    let uri = uri.filter(|u| js::truthy(u)).unwrap_or(&d["uri"]);
    if !js::truthy(&d["name"]) || !js::truthy(uri) {
        return None;
    }
    let u = js::to_display(uri);
    let album = Some(&d["albumOfTrack"]["name"])
        .filter(|a| js::truthy(a))
        .cloned();
    Some(json!({
        "sid": u.split(':').next_back().unwrap_or_default(), "title": d["name"], "artist": artists_of(d),
        "album": album.unwrap_or(json!("")), "uri": uri,
    }))
}

fn mock_lists(ctx: &Ctx) -> Vec<Value> {
    vec![
        json!({ "id": LIKED, "name": tr(ctx, "Me gusta de Spotify"), "owner": "Iván", "mine": true, "count": 6, "image": "", "liked": true }),
        json!({ "id": "sp1", "name": "Rock en español", "owner": "Iván", "mine": true, "count": 5, "image": "" }),
        json!({ "id": "sp2", "name": "Para correr", "owner": "Iván", "mine": true, "count": 4, "image": "" }),
        json!({ "id": "sp3", "name": "Éxitos de hoy", "owner": "Spotify", "mine": false, "count": 50, "image": "" }),
    ]
}

fn mock_tracks(id: &str) -> Vec<Value> {
    let extra = lock(&MOCK_EXTRA)
        .as_ref()
        .and_then(|m| m[id].as_f64())
        .unwrap_or(0.0);
    let base = if id == LIKED {
        6.0
    } else if id == "sp1" {
        5.0
    } else {
        4.0
    };
    let n = (base + extra).clamp(0.0, 6.0) as usize;
    let names = [
        "Luz de Neón",
        "Midnight Drive",
        "Olas",
        "Paper Planes",
        "Ciudad Dormida",
        "Golden Hour",
    ];
    let artists = [
        "Lúa Vega",
        "The Night Owls",
        "Marea Alta",
        "Kite Club",
        "Solenne",
    ];
    (0..n)
        .map(|i| json!({ "sid": format!("{id}{i}"), "title": names[i], "artist": artists[i % 5], "album": "", "uri": "" }))
        .collect()
}

/// `playlists()`: las del usuario y «Me gusta».
async fn playlists(ctx: &Ctx) -> Result<Value, String> {
    if ctx.spotify.web == Web::Mock {
        return Ok(Value::Array(mock_lists(ctx)));
    }
    let user = ctx.spotify.user();
    let uid = Some(&user["id"]).filter(|v| js::truthy(v));
    let mut out = Vec::new();
    let mut offset = 0usize;
    loop {
        let vars = json!({
            "filters": ["Playlists"], "order": null, "textFilter": "", "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
            "limit": 50, "offset": offset, "flatten": true, "expandedFolders": [], "folderUri": null, "includeFoldersWhenFlattening": false,
        });
        let j = gql(ctx, "libraryV3", vars, None).await?;
        let lib = &j["data"]["me"]["libraryV3"];
        if !js::truthy(lib) {
            return Err(tr(ctx, "Spotify no ha devuelto tu biblioteca."));
        }
        let items = lib["items"].as_array().cloned().unwrap_or_default();
        for it in &items {
            let (w, d) = (&it["item"], &it["item"]["data"]);
            if !js::truthy(&w["_uri"]) || d["__typename"] != "Playlist" || !js::truthy(&d["name"]) {
                continue;
            }
            let owner = &d["ownerV2"]["data"];
            let mine = uid.is_some_and(|id| {
                owner.get("username") == Some(id)
                    || owner["uri"] == json!(format!("spotify:user:{}", js::to_display(id)))
            });
            let count = d["content"]
                .get("totalCount")
                .cloned()
                .unwrap_or(Value::Null);
            out.push(json!({
                "id": js::to_display(&w["_uri"]).split(':').next_back().unwrap_or_default(),
                "name": d["name"], "owner": Some(&owner["name"]).filter(|n| js::truthy(n)).cloned().unwrap_or(json!("")),
                "mine": mine, "count": count, "image": largest(&d["images"])?,
            }));
        }
        offset += items.len();
        let total = lib["totalCount"].as_f64().unwrap_or(0.0);
        if items.is_empty() || offset as f64 >= total {
            break;
        }
    }
    let liked = match gql(
        ctx,
        "fetchLibraryTracks",
        json!({ "offset": 0, "limit": 1 }),
        None,
    )
    .await
    {
        Ok(j) => j["data"]["me"]["library"]["tracks"]
            .get("totalCount")
            .cloned()
            .unwrap_or(Value::Null),
        Err(_) => Value::Null,
    };
    let owner = Some(&user["name"])
        .filter(|n| js::truthy(n))
        .cloned()
        .unwrap_or(json!(""));
    let name = tr(ctx, "Me gusta de Spotify");
    out.insert(0, json!({ "id": LIKED, "name": name, "owner": owner, "mine": true, "count": liked, "image": "", "liked": true }));
    Ok(Value::Array(out))
}

fn gone(ctx: &Ctx) -> String {
    tr(ctx, "Spotify no ha devuelto esa playlist (puede que ya no exista o sea privada de otra persona).")
}

/// `tracksOf(id)`.
async fn tracks_of(ctx: &Ctx, id: &str) -> Result<Vec<Value>, String> {
    if ctx.spotify.web == Web::Mock {
        return Ok(mock_tracks(id));
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    loop {
        let (items, total) = if id == LIKED {
            let j = gql(
                ctx,
                "fetchLibraryTracks",
                json!({ "offset": offset, "limit": 100 }),
                None,
            )
            .await?;
            let t = &j["data"]["me"]["library"]["tracks"];
            let items = t["items"].as_array().cloned().unwrap_or_default();
            out.extend(
                items
                    .iter()
                    .filter_map(|it| track_of(&it["track"]["data"], it["track"].get("_uri"))),
            );
            (items, t["totalCount"].as_f64().unwrap_or(0.0))
        } else {
            let vars = json!({ "uri": format!("spotify:playlist:{id}"), "offset": offset, "limit": 100, "enableWatchFeedEntrypoint": false });
            let j = gql(ctx, "fetchPlaylist", vars, None).await?;
            let c = &j["data"]["playlistV2"]["content"];
            if !js::truthy(c) {
                return Err(gone(ctx));
            }
            let items = c["items"].as_array().cloned().unwrap_or_default();
            let tracks = items
                .iter()
                .map(|it| &it["itemV2"]["data"])
                .filter(|d| d["__typename"] == "Track");
            out.extend(tracks.filter_map(|d| track_of(d, None)));
            (items, c["totalCount"].as_f64().unwrap_or(0.0))
        };
        offset += items.len();
        if items.is_empty() || offset as f64 >= total {
            break;
        }
    }
    Ok(out)
}

/// `snapshotOf(id)`: `(versión, portada, nombre, descripción)`.
async fn snapshot_of(ctx: &Ctx, id: &str) -> Result<(Value, Value, Value, Value), String> {
    if ctx.spotify.web == Web::Mock {
        if id == LIKED {
            return Ok((json!("mock"), json!(""), Value::Null, Value::Null));
        }
        let m = mock_lists(ctx).into_iter().find(|x| x["id"] == id);
        let name = m.map(|m| m["name"].clone()).unwrap_or(Value::Null);
        return Ok((json!("mock"), json!(format!("mock:{id}")), name, json!("")));
    }
    if id == LIKED {
        let j = gql(
            ctx,
            "fetchLibraryTracks",
            json!({ "offset": 0, "limit": 1 }),
            None,
        )
        .await?;
        let t = &j["data"]["me"]["library"]["tracks"];
        let total = t
            .get("totalCount")
            .map_or("undefined".into(), js::to_display);
        let uri = Some(&t["items"][0]["track"]["_uri"])
            .filter(|u| js::truthy(u))
            .map(js::to_display);
        return Ok((
            json!(format!("{total}:{}", uri.unwrap_or_default())),
            json!(""),
            Value::Null,
            Value::Null,
        ));
    }
    let vars = json!({ "uri": format!("spotify:playlist:{id}"), "offset": 0, "limit": 1, "enableWatchFeedEntrypoint": false });
    let j = gql(ctx, "fetchPlaylist", vars, None).await?;
    let p = &j["data"]["playlistV2"];
    if !js::truthy(&p["name"]) {
        return Err(gone(ctx));
    }
    let snap = Some(&p["revisionId"])
        .filter(|r| js::truthy(r))
        .cloned()
        .unwrap_or(json!(""));
    let desc = js::truthy_str(&p["description"]).unwrap_or_default();
    Ok((
        snap,
        largest(&p["images"])?,
        p["name"].clone(),
        json!(plain_text(desc)?),
    ))
}

/// `plainText(s)`: Spotify manda las descripciones en HTML; solo el texto.
fn plain_text(s: &str) -> Result<String, String> {
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static ENT: OnceLock<Regex> = OnceLock::new();
    // INFALLIBLE: expresiones fijas.
    let tags = TAGS.get_or_init(|| Regex::new("<[^>]*>").unwrap_or_else(|e| unreachable!("{e}")));
    let ent = ENT.get_or_init(|| {
        Regex::new(r"(?i-u)&(#x[0-9a-f]+|#[0-9]+|amp|lt|gt|quot|apos|nbsp);")
            .unwrap_or_else(|e| unreachable!("{e}"))
    });
    let s = tags.replace_all(s, "");
    let mut err = None;
    let out = ent.replace_all(&s, |c: &regex::Captures| {
        let e = &c[1];
        let named = match e.to_ascii_lowercase().as_str() {
            "amp" => Some("&"),
            "lt" => Some("<"),
            "gt" => Some(">"),
            "quot" => Some("\""),
            "apos" => Some("'"),
            "nbsp" => Some(" "),
            _ => None,
        };
        if let Some(n) = named {
            return n.to_owned();
        }
        let n = match e.as_bytes().get(1) {
            Some(b'x' | b'X') => u128::from_str_radix(&e[2..], 16)
                .map(|n| n as f64)
                .unwrap_or(f64::INFINITY),
            _ => e[1..].parse::<f64>().unwrap_or(f64::INFINITY),
        };
        if !n.is_finite() {
            return c[0].to_owned();
        }
        if n > 1_114_111.0 {
            err.get_or_insert(format!(
                "Invalid code point {}",
                js::to_display(&js::num(n))
            ));
            return String::new();
        }
        // (Un sustituto suelto no cabe en un `String`: sale U+FFFD.)
        char::from_u32(n as u32).unwrap_or('\u{FFFD}').to_string()
    });
    match err {
        Some(e) => Err(e),
        None => Ok(js::trim(&out).to_owned()),
    }
}

// ---------------------------------------------------------------- YouTube Music

async fn yt_call(ctx: &Ctx, name: &str, args: Vec<Value>) -> Result<Value, String> {
    if !ctx.mock {
        return ctx.host.yt_call(name, args).await;
    }
    let len = |v: &Value| v.as_array().map_or(0, Vec::len);
    match name {
        "searchSongs" => {
            sleep_ms(40.0).await;
            Ok(mock_search_songs(&js::to_display(&args[0])))
        }
        "createAccountPlaylist" => {
            let mut i = 0;
            while i <= len(&args[1]) {
                sleep_ms(50.0).await;
                i += 50;
            }
            Ok(match &args[0] {
                Value::String(s) => json!(format!("PLmock{}", s.encode_utf16().count())),
                Value::Array(a) => json!(format!("PLmock{}", a.len())),
                Value::Null => {
                    return Err("Cannot read properties of null (reading 'length')".into())
                }
                _ => json!("PLmockundefined"),
            })
        }
        "addToAccountPlaylist" | "removeFromAccountPlaylist" => Ok(json!(len(&args[1]))),
        _ => Ok(json!(true)),
    }
}

/// `searchSongs(q)` de `src/mock.js`.
fn mock_search_songs(q: &str) -> Value {
    let lower = q.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
        .collect();
    // (`split(/\s+/)`: los espacios seguidos cuentan como uno.)
    let mut ws: Vec<&str> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if !w.is_empty() || i == 0 || i == words.len() - 1 {
            ws.push(w);
        }
    }
    let base: Vec<Value> = (0..12).map(crate::mock_yt::track).collect();
    let hits: Vec<Value> = base
        .iter()
        .filter(|t| {
            let title = js::to_display(&t["title"]).to_lowercase();
            ws.iter().any(|w| title.contains(w))
        })
        .cloned()
        .collect();
    if q.contains("zzz") {
        return json!([]);
    }
    let tag = q.chars().fold(7u32, |s, c| {
        let mut u = [0u16; 2];
        (s * 31 + u32::from(c.encode_utf16(&mut u)[0])) % 100
    });
    let list = if hits.is_empty() {
        vec![base[q.encode_utf16().count() % 12].clone()]
    } else {
        hits
    };
    let out = list.into_iter().map(|mut t| {
        let id: String = js::to_display(&t["id"]).chars().take(9).collect();
        t["id"] = json!(format!("{id}{tag:02}").chars().take(11).collect::<String>());
        t
    });
    Value::Array(out.collect())
}

/// `matchTrack(src, search)`: la canción de YouTube Music que mejor encaja (`Null` si ninguna).
async fn match_track(ctx: &Ctx, src: &Value) -> Result<Value, String> {
    let key = match js::truthy_str(&src["uri"]) {
        Some(u) => u.to_owned(),
        None => format!(
            "{}|{}",
            js::to_display(&src["title"]),
            js::to_display(&src["artist"])
        ),
    };
    if let Some((_, t)) = lock(&ctx.spotify.matches).iter().find(|(k, _)| *k == key) {
        return Ok(t.clone());
    }
    let artist = js::to_display(&src["artist"]);
    let q = format!(
        "{} {}",
        js::to_display(&src["title"]),
        artist.split(',').next().unwrap_or_default()
    );
    let mut results = Value::Null;
    for attempt in 0..3 {
        match yt_call(ctx, "searchSongs", vec![json!(q)]).await {
            Ok(r) => {
                results = r;
                break;
            }
            Err(e) if attempt == 2 || e.contains("limitado temporalmente") => return Err(e),
            Err(_) => sleep_ms(2500.0 * f64::from(attempt + 1)).await,
        }
    }
    let list = results.as_array().cloned().unwrap_or_default();
    let mut ranked = Vec::new();
    for c in list.into_iter().take(8) {
        let s = spotify_match_rs::port::score_of(src, &c)
            .map_err(|e| e.trim_start_matches("TypeError: ").to_owned())?;
        ranked.push((c, s));
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let track = match ranked.into_iter().next() {
        Some((t, s)) if s >= 0.45 => t,
        _ => Value::Null,
    };
    lock(&ctx.spotify.matches).push((key, track.clone()));
    Ok(track)
}

// ---------------------------------------------------------------- enlaces

fn link(ctx: &Ctx, id: &Value, name: &Value, dest: &Value) -> Result<Value, String> {
    let sp = &ctx.spotify;
    if !js::truthy(&sp.user()) {
        return Err(tr(ctx, "Vincula tu cuenta de Spotify primero."));
    }
    let dest = json!(if dest == "view" { "view" } else { "yt" });
    match sp.find(id) {
        None => {
            let l = json!({ "id": id, "name": name, "dest": dest, "target": null, "snapshot": null, "matches": {}, "added": [], "count": 0, "missing": 0, "lastSync": 0 });
            let l = l.as_object().cloned().unwrap_or_default();
            lock(&sp.cfg).links.push(Arc::new(Mutex::new(l)));
        }
        Some(l) => {
            let mut l = lock(&l);
            if js::truthy(name) {
                l.insert("name".into(), name.clone());
            }
            if l.get("dest") != Some(&dest) {
                for (k, v) in [
                    ("dest", dest),
                    ("target", Value::Null),
                    ("added", json!([])),
                    ("cover", Value::Null),
                    ("lastSync", json!(0)),
                ] {
                    l.insert(k.into(), v);
                }
            }
        }
    }
    sp.save();
    notify(ctx);
    Ok(sp.status())
}

/// Las canciones encontradas de una lista de ids de Spotify, sin repetir.
fn unique_tracks(matches: &Map<String, Value>, sids: &[String]) -> Vec<Value> {
    let mut seen: Vec<Value> = Vec::new();
    let mut out = Vec::new();
    for t in sids.iter().filter_map(|s| matches.get(s)) {
        if js::truthy(t) && !seen.contains(&t["id"]) {
            seen.push(t["id"].clone());
            out.push(t.clone());
        }
    }
    out
}

fn view(ctx: &Ctx, id: &Value) -> Result<Value, String> {
    let Some(l) = ctx.spotify.find(id) else {
        return Err(tr(ctx, "Esa playlist de Spotify ya no está en BitChord."));
    };
    let l = lock(&l).clone();
    let matches = l
        .get("matches")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let sids: Vec<String> = match l.get("order").filter(|o| js::truthy(o)) {
        Some(Value::Array(o)) => o.iter().map(js::to_display).collect(),
        _ => matches.keys().cloned().collect(),
    };
    let tracks = unique_tracks(&matches, &sids);
    let get = |k: &str| l.get(k).cloned().unwrap_or(Value::Null);
    let or_empty = |k: &str| Some(get(k)).filter(js::truthy).unwrap_or(json!(""));
    let meta = if js::truthy(&get("lastSync")) {
        let mut parts = vec![tr_n(
            ctx,
            "{n} canciones",
            &[("n", tracks.len().to_string())],
        )];
        if js::truthy(&get("missing")) {
            parts.push(tr_n(
                ctx,
                "{n} no encontradas en YouTube Music",
                &[("n", js::to_display(&get("missing")))],
            ));
        }
        parts.join(" · ")
    } else {
        tr(ctx, "Pendiente de la primera actualización")
    };
    Ok(json!({
        "kind": "playlist", "id": format!("spotify:{}", js::to_display(id)), "title": get("name"), "subtitle": "Spotify",
        "description": or_empty("description"), "thumb": or_empty("image"), "meta": meta, "tracks": tracks, "sections": [],
        "liked": id == LIKED, "lastSync": get("lastSync"), "error": Some(get("error")).filter(js::truthy).unwrap_or(Value::Null),
    }))
}

fn unlink(ctx: &Ctx, id: &Value) -> Result<Value, String> {
    lock(&ctx.spotify.cfg)
        .links
        .retain(|l| lock(l).get("id") != Some(id));
    ctx.spotify.save();
    notify(ctx);
    Ok(ctx.spotify.status())
}

fn busy_set(ctx: &Ctx, pairs: &[(&str, Value)]) {
    if let Some(b) = lock(&ctx.spotify.busy).as_mut() {
        for (k, v) in pairs {
            b.insert((*k).into(), v.clone());
        }
    }
}

/// `sync(id, { force })`: una playlist vinculada, varias (array) o todas (`null`).
async fn sync(ctx: &Ctx, id: &Value, opts: &Value) -> Result<Value, String> {
    let ids: Option<Vec<Value>> = match id {
        Value::Null => None,
        Value::Array(a) => Some(a.clone()),
        v => Some(vec![v.clone()]),
    };
    let force = js::truthy(&opts["force"]);
    let todo: Vec<Link> = {
        let c = lock(&ctx.spotify.cfg);
        let wanted = |l: &Link| {
            ids.as_ref()
                .is_none_or(|ids| lock(l).get("id").is_some_and(|x| ids.contains(x)))
        };
        c.links.iter().filter(|l| wanted(l)).cloned().collect()
    };
    // (`status()` también mira `busy`: nada de llamarla con el candado puesto.)
    let started = {
        let mut busy = lock(&ctx.spotify.busy);
        if busy.is_some() {
            return Err(tr(ctx, "Ya se está actualizando con Spotify"));
        }
        let first = todo
            .first()
            .map(|l| lock(l).get("name").cloned().unwrap_or(Value::Null));
        if let Some(name) = &first {
            let b = json!({ "index": 0, "total": todo.len(), "name": name, "done": 0, "count": 0 });
            *busy = b.as_object().cloned();
        }
        first.is_some()
    };
    if !started {
        return Ok(ctx.spotify.status());
    }
    notify(ctx);
    let mut blocked = None;
    for (i, l) in todo.iter().enumerate() {
        let name = lock(l).get("name").cloned().unwrap_or(Value::Null);
        busy_set(
            ctx,
            &[
                ("index", json!(i)),
                ("name", name.clone()),
                ("done", json!(0)),
                ("count", json!(0)),
            ],
        );
        notify(ctx);
        match sync_one(ctx, l, force).await {
            Ok(()) => {
                lock(l).insert("error".into(), Value::Null);
            }
            Err(e) => {
                eprintln!("[spotify] sync {} {e}", js::to_display(&name));
                lock(l).insert("error".into(), json!(e));
                if e.contains("limitado temporalmente") {
                    blocked = Some(e);
                    break;
                }
                if e.contains("ha caducado") || e.contains("Vincula tu cuenta") {
                    break;
                }
            }
        }
        ctx.spotify.save();
    }
    *lock(&ctx.spotify.busy) = None;
    ctx.spotify.save();
    notify(ctx);
    match blocked {
        Some(e) => Err(e),
        None => Ok(ctx.spotify.status()),
    }
}

fn set(l: &Link, k: &str, v: Value) {
    lock(l).insert(k.into(), v);
}

fn get(l: &Link, k: &str) -> Value {
    lock(l).get(k).cloned().unwrap_or(Value::Null)
}

async fn sync_one(ctx: &Ctx, l: &Link, force: bool) -> Result<(), String> {
    if force {
        set(l, "cover", Value::Null);
    }
    let id = js::to_display(&get(l, "id"));
    let (snap, image, name, description) = snapshot_of(ctx, &id).await?;
    let desc_log = match description.as_str().filter(|d| !d.is_empty()) {
        Some(d) => format!("{} caracteres", d.encode_utf16().count()),
        None => "vacía".into(),
    };
    let img = if js::truthy(&image) { "sí" } else { "no" };
    eprintln!(
        "[spotify] {} · portada: {img} · descripción: {desc_log}",
        js::to_display(&get(l, "name"))
    );
    let target_ok = js::truthy(&get(l, "target"));
    if !target_ok {
        set(l, "cover", Value::Null); // una copia nueva necesita la portada otra vez
    }
    if target_ok {
        update_details(ctx, l, &name, &description).await;
    }
    // La lista de canciones siempre se vuelve a leer; solo se buscan en YouTube Music las nuevas.
    set(l, "lastAdded", json!(0));
    set(l, "lastRemoved", json!(0));
    let src = tracks_of(ctx, &id).await?;
    busy_set(ctx, &[("count", json!(src.len()))]);
    for (i, t) in src.iter().enumerate() {
        let sid = js::to_display(&t["sid"]);
        let known = lock(l)
            .get("matches")
            .and_then(Value::as_object)
            .is_some_and(|m| m.contains_key(&sid));
        if !known {
            let track = match_track(ctx, t).await?;
            let clean = match track {
                Value::Object(mut m) => {
                    for k in ["_k", "_score", "feedback"] {
                        m.shift_remove(k);
                    }
                    Value::Object(m)
                }
                _ => Value::Null,
            };
            if let Some(Value::Object(m)) = lock(l).get_mut("matches") {
                m.insert(sid, clean);
            }
            sleep_ms(350.0 + random() * 300.0).await; // sin prisas con YouTube
        }
        busy_set(ctx, &[("done", json!(i + 1))]);
        if i % 5 == 0 {
            notify(ctx);
        }
    }
    let sids: Vec<String> = src.iter().map(|t| js::to_display(&t["sid"])).collect();
    let matches = {
        let mut g = lock(l);
        if let Some(Value::Object(m)) = g.get_mut("matches") {
            m.retain(|k, _| sids.contains(k)); // olvidar las que se quitaron
        }
        g.get("matches")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    let tracks = unique_tracks(&matches, &sids);
    let found = sids
        .iter()
        .filter(|s| matches.get(*s).is_some_and(js::truthy))
        .count();
    set(l, "missing", json!(src.len() - found));
    if get(l, "dest") == "view" {
        set(l, "order", json!(sids));
        if js::truthy(&name) {
            set(l, "name", name);
        }
        if !description.is_null() {
            set(l, "description", description);
        }
        let http_image = image
            .as_str()
            .is_some_and(|i| i.starts_with("http://") || i.starts_with("https://"));
        set(l, "image", if http_image { image } else { json!("") });
        set(l, "snapshot", snap);
        set(l, "count", json!(tracks.len()));
        set(l, "lastSync", js::num(js::now_ms()));
        return Ok(());
    }
    if !target_ok {
        if js::truthy(&name) {
            set(l, "name", name);
        }
        if !description.is_null() {
            set(l, "description", description.clone());
        }
    }
    let want: Vec<Value> = tracks.iter().map(|t| t["id"].clone()).collect();
    if !js::truthy(&get(l, "target")) {
        let desc = Some(&description)
            .filter(|d| js::truthy(d))
            .cloned()
            .unwrap_or(json!(""));
        let opts = json!({ "description": desc });
        let target = yt_call(
            ctx,
            "createAccountPlaylist",
            vec![get(l, "name"), json!(want), opts],
        )
        .await?;
        set(l, "target", target);
        set(l, "added", json!(want));
    } else {
        let added = get(l, "added").as_array().cloned().unwrap_or_default();
        let add: Vec<Value> = want
            .iter()
            .filter(|v| !added.contains(v))
            .cloned()
            .collect();
        let remove: Vec<Value> = added
            .iter()
            .filter(|v| !want.contains(v))
            .cloned()
            .collect();
        let target = get(l, "target");
        let mut r = Ok(Value::Null);
        if !add.is_empty() {
            r = yt_call(
                ctx,
                "addToAccountPlaylist",
                vec![target.clone(), json!(add)],
            )
            .await;
        }
        if r.is_ok() && !remove.is_empty() {
            r = yt_call(
                ctx,
                "removeFromAccountPlaylist",
                vec![target, json!(remove)],
            )
            .await;
        }
        if let Err(e) = r {
            static GONE: OnceLock<Regex> = OnceLock::new();
            // INFALLIBLE: expresión fija.
            let gone = GONE.get_or_init(|| {
                Regex::new("(?i-u)not found|no existe|404|cannot be edited")
                    .unwrap_or_else(|e| unreachable!("{e}"))
            });
            if gone.is_match(&e) {
                set(l, "target", Value::Null);
                set(l, "added", json!([]));
                return Err(tr(ctx, "La playlist de YouTube Music ya no existe; se volverá a crear en la próxima actualización."));
            }
            return Err(e);
        }
        set(l, "added", json!(want));
        set(l, "lastAdded", json!(add.len()));
        set(l, "lastRemoved", json!(remove.len()));
        if !add.is_empty() || !remove.is_empty() {
            eprintln!(
                "[spotify] {} +{} -{}",
                js::to_display(&get(l, "name")),
                add.len(),
                remove.len()
            );
        }
    }
    update_cover(ctx, l, &image).await;
    set(l, "snapshot", snap);
    set(l, "count", json!(tracks.len()));
    set(l, "lastSync", js::num(js::now_ms()));
    Ok(())
}

/// El nombre y la descripción cambiados en Spotify pasan también a la copia.
async fn update_details(ctx: &Ctx, l: &Link, name: &Value, description: &Value) {
    let target = get(l, "target");
    if js::truthy(name) && *name != get(l, "name") {
        if let Err(e) = yt_call(
            ctx,
            "renameAccountPlaylist",
            vec![target.clone(), name.clone()],
        )
        .await
        {
            eprintln!(
                "[spotify] nombre de {} {e}",
                js::to_display(&get(l, "name"))
            );
        }
        set(l, "name", name.clone());
    }
    if !description.is_null() && Some(description) != lock(l).get("description") {
        if let Err(e) = yt_call(
            ctx,
            "describeAccountPlaylist",
            vec![target, description.clone()],
        )
        .await
        {
            eprintln!(
                "[spotify] descripción de {} {e}",
                js::to_display(&get(l, "name"))
            );
        }
        set(l, "description", description.clone());
    }
}

/// La portada de Spotify como portada (solo en BitChord) de la copia en YouTube Music.
async fn update_cover(ctx: &Ctx, l: &Link, image: &Value) {
    let target = get(l, "target");
    if !js::truthy(image) || !js::truthy(&target) || get(l, "cover") == *image {
        return;
    }
    let bytes = if ctx.spotify.web == Web::Mock {
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0x9a; 4]));
        let mut out = std::io::Cursor::new(Vec::new());
        let _ = image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png);
        Ok(out.into_inner())
    } else {
        match http::get(
            &js::to_display(image),
            &[("Accept", "*/*")],
            Duration::from_secs(60),
        )
        .await
        {
            Some(r) if r.ok() => Ok(r.body),
            Some(r) => Err(format!("HTTP {}", r.status)),
            None => Err("fetch failed".into()),
        }
    };
    let err_image = tr(ctx, "No se pudo leer la imagen (usa JPG, PNG, WebP o BMP)");
    match bytes.and_then(|b| {
        ctx.playlists
            .set_yt_cover(&js::to_display(&target), &b, err_image)
    }) {
        Ok(_) => set(l, "cover", image.clone()),
        Err(e) => eprintln!(
            "[spotify] portada de {} {e}",
            js::to_display(&get(l, "name"))
        ),
    }
}

/// `autoSync()`: al poco de arrancar y cada pocas horas (no en mock ni con el Spotify falso).
pub fn start_auto(ctx: &Ctx) {
    if ctx.spotify.web != Web::Real {
        return;
    }
    let auto = |c: Ctx| async move {
        let ready = {
            let cfg = lock(&c.spotify.cfg);
            cfg.rest.get("auto") != Some(&Value::Bool(false))
                && js::truthy(cfg.rest.get("user").unwrap_or(&Value::Null))
                && !cfg.links.is_empty()
        };
        if ready && lock(&c.spotify.busy).is_none() {
            if let Err(e) = sync(&c, &Value::Null, &Value::Null).await {
                eprintln!("[spotify] auto {e}");
            }
        }
    };
    let c = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        auto(c).await;
    });
    let c = ctx.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(AUTO_EVERY).await;
            auto(c.clone()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_like_js() {
        let d = "Con <a href=\"spotify:playlist:x\">enlace</a> &amp; cosas &#39;raras&#39; &#x1F600; &nbsp;fin&bogus; ";
        assert_eq!(
            plain_text(d).as_deref(),
            Ok("Con enlace & cosas 'raras' 😀  fin&bogus;")
        );
        assert_eq!(
            plain_text("&LT;b&GT;negrita&lt;/b&gt;").as_deref(),
            Ok("<b>negrita</b>")
        );
        assert!(plain_text("&#99999999;").is_err());
        assert_eq!(plain_text("&#xD800;x").as_deref(), Ok("\u{FFFD}x"));
    }

    #[test]
    fn largest_like_js() {
        let imgs = json!({ "items": [{ "sources": [{ "url": "a", "width": 300 }, { "url": "b", "width": 640 }, { "url": "c" }] }] });
        assert_eq!(largest(&imgs), Ok(json!("b")));
        assert_eq!(largest(&json!(null)), Ok(json!("")));
        assert_eq!(
            largest(&json!({ "items": [{ "sources": [{ "url": "" }] }] })),
            Ok(json!(""))
        );
    }

    #[test]
    fn mock_search_like_js() {
        let r = mock_search_songs("Olas Marea Alta");
        assert!(r.as_array().is_some_and(|a| !a.is_empty()));
        assert_eq!(mock_search_songs("zzz nada"), json!([]));
    }
}
