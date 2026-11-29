//! Port de `src/scrobble.js`: ListenBrainz (token del usuario) y Last.fm (API key/secret propios
//! y autorización web), con la misma lógica de «escuchando ahora» y scrobble.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::{http, js, Ctx};

fn lb_url() -> String {
    std::env::var("BITCHORD_LISTENBRAINZ_URL")
        .unwrap_or_else(|_| "https://api.listenbrainz.org".into())
}

fn lfm_url() -> String {
    match std::env::var("BITCHORD_LASTFM_URL") {
        Ok(u) => format!("{u}/2.0/"),
        Err(_) => "https://ws.audioscrobbler.com/2.0/".into(),
    }
}

/// `artistOf(t)`.
fn artist_of(t: &Value) -> String {
    let a = &t["artists"][0]["name"];
    if js::truthy(a) {
        js::to_display(a)
    } else {
        String::new()
    }
}

/// Una propiedad leída en JS y convertida con `String()`: `undefined` si no está.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(v) => js::to_display(v),
    }
}

#[derive(Clone)]
struct Current {
    track: Value,
    started_at: f64,
    played: f64,
    scrobbled: bool,
    last_pos: f64,
    now_playing_sent: bool,
}

/// Estado del módulo (`current` y `lfmToken`).
#[derive(Default)]
pub struct Scrobbler {
    current: Mutex<Option<Current>>,
    lfm_token: Mutex<Option<String>>,
}

// ---------------------------------------------------------------- ListenBrainz

async fn lb(ctx: Ctx, kind: &'static str, t: Value, listened_at: Option<f64>) {
    let token = ctx.settings().get("listenbrainzToken");
    if !js::truthy(&token) {
        return;
    }
    let mut item = Map::new();
    if let Some(at) = listened_at.filter(|a| *a != 0.0) {
        item.insert("listened_at".into(), js::num(at));
    }
    let mut meta = Map::new();
    meta.insert("artist_name".into(), json!(artist_of(&t)));
    if let Some(title) = t.get("title") {
        meta.insert("track_name".into(), title.clone());
    }
    let album = &t["album"]["name"];
    if js::truthy(album) {
        meta.insert("release_name".into(), album.clone());
    }
    let mut info = Map::new();
    info.insert("media_player".into(), json!("BitChord Desktop"));
    info.insert("submission_client".into(), json!("BitChord Desktop"));
    info.insert("music_service".into(), json!("music.youtube.com"));
    if !js::truthy(&t["local"]) {
        info.insert(
            "origin_url".into(),
            json!(format!(
                "https://music.youtube.com/watch?v={}",
                js_string(t.get("id"))
            )),
        );
    }
    let d = t["duration"].as_f64().filter(|d| *d != 0.0 && !d.is_nan());
    if let Some(d) = d {
        info.insert("duration_ms".into(), js::num(d * 1000.0));
    }
    meta.insert("additional_info".into(), Value::Object(info));
    item.insert("track_metadata".into(), Value::Object(meta));
    let body = json!({ "listen_type": kind, "payload": [Value::Object(item)] });
    let auth = format!("Token {}", js::to_display(&token));
    let r = http::post(
        &format!("{}/1/submit-listens", lb_url()),
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        body.to_string(),
    )
    .await;
    match r {
        Some(r) if !r.ok() => eprintln!("[listenbrainz] {} {}", r.status, r.text()),
        None => eprintln!("[lb] fetch failed"),
        _ => {}
    }
}

/// `validateListenBrainz(token)`.
pub async fn validate_listenbrainz(token: &Value) -> Result<Value, String> {
    let auth = format!(
        "Token {}",
        if token.is_null() {
            "undefined".into()
        } else {
            js::to_display(token)
        }
    );
    let r = http::get(
        &format!("{}/1/validate-token", lb_url()),
        &[("Authorization", &auth)],
        Duration::from_secs(60),
    )
    .await
    .ok_or("fetch failed")?;
    let j = r.json().unwrap_or(json!({}));
    Ok(if js::truthy(&j["valid"]) {
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        if let Some(u) = j.get("user_name") {
            out.insert("user".into(), u.clone());
        }
        Value::Object(out)
    } else {
        json!({ "ok": false })
    })
}

// ---------------------------------------------------------------- Last.fm

/// `sign(params, secret)`: md5 de las claves ordenadas (sin `format` ni `callback`) con sus
/// valores, más el secreto.
fn sign(params: &[(String, String)], secret: &str) -> String {
    let mut keys: Vec<&(String, String)> = params
        .iter()
        .filter(|(k, _)| k != "format" && k != "callback")
        .collect();
    keys.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let s: String = keys
        .iter()
        .map(|(k, v)| format!("{k}{v}"))
        .collect::<String>()
        + secret;
    format!("{:x}", md5::compute(s.as_bytes()))
}

fn form(params: &[(String, String)]) -> String {
    let pairs: Vec<(&str, Value)> = params.iter().map(|(k, v)| (k.as_str(), json!(v))).collect();
    // URLSearchParams no quita los valores vacíos: aquí todos van, también "".
    pairs
        .iter()
        .map(|(k, v)| {
            let q = http::qs(&[(k, json!("x"))]);
            let key = q.strip_suffix("=x").unwrap_or(k).to_owned();
            let val = v.as_str().unwrap_or_default();
            let enc = http::qs(&[("k", json!(val))]);
            format!("{key}={}", enc.strip_prefix("k=").unwrap_or(""))
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// `lfmCall(params, { post })`.
async fn lfm_call(ctx: &Ctx, params: Vec<(String, String)>, post: bool) -> Result<Value, String> {
    let key = ctx.settings().get("lastfmApiKey");
    let secret = ctx.settings().get("lastfmSecret");
    if !js::truthy(&key) || !js::truthy(&secret) {
        return Err(ctx.tr("Falta la API key / secret de Last.fm"));
    }
    let mut p = params;
    p.retain(|(k, _)| k != "api_key");
    p.push(("api_key".into(), js::to_display(&key)));
    let sig = sign(&p, &js::to_display(&secret));
    p.push(("api_sig".into(), sig));
    p.push(("format".into(), "json".into()));
    let body = form(&p);
    let r = if post {
        http::post(
            &lfm_url(),
            &[("Content-Type", "application/x-www-form-urlencoded")],
            body,
        )
        .await
    } else {
        http::get(
            &format!("{}?{body}", lfm_url()),
            &[],
            Duration::from_secs(60),
        )
        .await
    }
    .ok_or("fetch failed")?;
    let j = r
        .json()
        .ok_or_else(|| "Unexpected token in JSON".to_string())?;
    if js::truthy(&j["error"]) {
        return Err(format!("Last.fm: {}", js_string(j.get("message"))));
    }
    Ok(j)
}

/// `lastfmBeginAuth()`.
pub async fn lastfm_begin(ctx: &Ctx) -> Result<Value, String> {
    let j = lfm_call(ctx, vec![("method".into(), "auth.getToken".into())], false).await?;
    let token = js_string(j.get("token"));
    if let Ok(mut t) = ctx.scrobbler.lfm_token.lock() {
        *t = Some(token.clone());
    }
    let key = js_string(Some(&ctx.settings().get("lastfmApiKey")));
    ctx.host.open_external(&format!(
        "https://www.last.fm/api/auth/?api_key={key}&token={token}"
    ));
    Ok(json!(true))
}

/// `lastfmFinishAuth()`.
pub async fn lastfm_finish(ctx: &Ctx) -> Result<Value, String> {
    let token = ctx.scrobbler.lfm_token.lock().ok().and_then(|t| t.clone());
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Err(ctx.tr("Primero pulsa «1. Autorizar en Last.fm»"));
    };
    let j = lfm_call(
        ctx,
        vec![
            ("method".into(), "auth.getSession".into()),
            ("token".into(), token),
        ],
        false,
    )
    .await?;
    let session = j
        .get("session")
        .filter(|s| s.is_object())
        .ok_or("Cannot read properties of undefined (reading 'key')")?;
    ctx.settings().set(&json!({ "lastfmSession": session.get("key").cloned().unwrap_or(Value::Null), "lastfmUser": session.get("name").cloned().unwrap_or(Value::Null) }));
    if let Ok(mut t) = ctx.scrobbler.lfm_token.lock() {
        *t = None;
    }
    let mut out = Map::new();
    if let Some(n) = session.get("name") {
        out.insert("user".into(), n.clone());
    }
    Ok(Value::Object(out))
}

/// `lfm(method, t, ts)`.
async fn lfm(ctx: Ctx, method: &'static str, t: Value, ts: Option<f64>) {
    let sk = ctx.settings().get("lastfmSession");
    if !js::truthy(&sk) {
        return;
    }
    let mut p: Vec<(String, String)> = vec![
        ("method".into(), method.into()),
        ("sk".into(), js::to_display(&sk)),
        ("artist".into(), artist_of(&t)),
        ("track".into(), js_string(t.get("title"))),
    ];
    let album = &t["album"]["name"];
    if js::truthy(album) {
        p.push(("album".into(), js::to_display(album)));
    }
    if js::truthy(&t["duration"]) {
        p.push(("duration".into(), js::to_display(&t["duration"])));
    }
    if let Some(ts) = ts.filter(|t| *t != 0.0) {
        p.push(("timestamp".into(), js::to_display(&js::num(ts))));
    }
    if let Err(e) = lfm_call(&ctx, p, true).await {
        eprintln!("[lfm] {e}");
    }
}

// ---------------------------------------------------------------- sesión

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

/// `tick(st)`: lo llama la interfaz cada pocos segundos con `{track, playing, position, duration}`.
pub fn tick(ctx: &Ctx, st: &Value) {
    let t = &st["track"];
    let mut guard = ctx
        .scrobbler
        .current
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !js::truthy(t) {
        *guard = None;
        return;
    }
    let pos = f(&st["position"]);
    let reset = match &*guard {
        None => true,
        Some(c) => c.track["id"] != t["id"] || (pos < 2.0 && c.played > 30.0),
    };
    if reset {
        *guard = Some(Current {
            track: t.clone(),
            started_at: (js::now_ms() / 1000.0).floor(),
            played: 0.0,
            scrobbled: false,
            last_pos: pos,
            now_playing_sent: false,
        });
    }
    let Some(cur) = guard.as_mut() else { return };
    if js::truthy(&st["playing"]) {
        let d = pos - cur.last_pos;
        if d > 0.0 && d < 10.0 {
            cur.played += d;
        }
        if !cur.now_playing_sent {
            cur.now_playing_sent = true;
            tokio::spawn(lb(ctx.clone(), "playing_now", t.clone(), None));
            tokio::spawn(lfm(ctx.clone(), "track.updateNowPlaying", t.clone(), None));
        }
    }
    cur.last_pos = pos;
    let dur = [&st["duration"], &t["duration"]]
        .into_iter()
        .map(f)
        .find(|d| *d != 0.0 && !d.is_nan())
        .unwrap_or(0.0);
    let pct = f(&ctx.settings().get("scrobblePercent"));
    let x = if dur != 0.0 { dur } else { 60.0 } * (pct / 100.0);
    // `Math.min` con NaN da NaN (y `f64::min` daría 240): sin porcentaje no se scrobblea nunca.
    let need = if x.is_nan() { f64::NAN } else { x.min(240.0) };
    if !cur.scrobbled && dur >= 30.0 && cur.played >= need {
        cur.scrobbled = true;
        let at = Some(cur.started_at);
        tokio::spawn(lb(ctx.clone(), "single", t.clone(), at));
        tokio::spawn(lfm(ctx.clone(), "track.scrobble", t.clone(), at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_like_js() {
        // md5("api_keyKmethodauth.getTokens") con secreto «s».
        let p = vec![
            ("method".to_string(), "auth.getToken".to_string()),
            ("api_key".to_string(), "K".to_string()),
            ("format".to_string(), "json".to_string()),
        ];
        assert_eq!(
            sign(&p, "s"),
            format!("{:x}", md5::compute("api_keyKmethodauth.getTokens"))
        );
        assert_eq!(form(&p), "method=auth.getToken&api_key=K&format=json");
        assert_eq!(
            form(&[("track".into(), "".into()), ("a b".into(), "ñ&".into())]),
            "track=&a+b=%C3%B1%26"
        );
    }
}
