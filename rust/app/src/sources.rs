//! Port de `src/sources/index.js` y `src/sources/jiosaavn.js`: si está activado (`sourceJioSaavn`,
//! sí por defecto), una canción de YouTube Music con una coincidencia clara en JioSaavn suena desde
//! allí (AAC hasta 320 kbps). Si no, YouTube.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use regex::Regex;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

use crate::{http, js};

const BASE: &str = "https://www.jiosaavn.com/api.php";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const TTL: Duration = Duration::from_secs(30 * 60);

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    // INFALLIBLE: expresiones fijas de este archivo, comprobadas por los tests.
    cell.get_or_init(|| {
        Regex::new(src).unwrap_or_else(|_| Regex::new("$^").unwrap_or_else(|_| unreachable!()))
    })
}

#[derive(Default)]
pub struct Sources {
    overrides: Mutex<HashMap<String, (Value, Instant)>>,
    used: Mutex<HashMap<String, Value>>,
    match_cache: Mutex<HashMap<String, Value>>,
}

/// `call(params)`: la API de JioSaavn (6 s como mucho).
async fn call(params: &[(&str, Value)]) -> Result<Value, String> {
    let mut all: Vec<(&str, Value)> = vec![
        ("_format", json!("json")),
        ("_marker", json!("0")),
        ("api_version", json!("4")),
        ("ctx", json!("android")),
    ];
    all.extend(params.iter().cloned());
    // URLSearchParams no quita los vacíos (qs sí): aquí no hay vacíos.
    let q = http::qs(&all);
    let r = http::get(
        &format!("{BASE}?{q}"),
        &[
            ("Accept", "application/json"),
            ("User-Agent", UA),
            ("Cookie", "explicit_content=1"),
        ],
        Duration::from_secs(6),
    )
    .await
    .ok_or("fetch failed")?;
    if !r.ok() {
        return Err(format!("JioSaavn HTTP {}", r.status));
    }
    serde_json::from_str(&r.text())
        .map(http::js_numbers)
        .map_err(|e| e.to_string())
}

/// `decrypt(enc)`: DES-ECB con la clave de la app de JioSaavn.
fn decrypt(enc: &str) -> String {
    use des::cipher::{BlockDecryptMut, KeyInit};
    type DesEcb = ecb::Decryptor<des::Des>;
    if enc.is_empty() {
        return String::new();
    }
    let Ok(mut data) = STANDARD.decode(enc) else {
        return String::new();
    };
    let Ok(d) = DesEcb::new_from_slice(b"38346591") else {
        return String::new();
    };
    match d.decrypt_padded_mut::<des::cipher::block_padding::Pkcs7>(&mut data) {
        Ok(pt) => js::trim(&String::from_utf8_lossy(pt)).to_owned(),
        Err(e) => {
            eprintln!("[jiosaavn] decrypt {e}");
            String::new()
        }
    }
}

/// `bestUrl(url, has320)`.
fn best_url(url: &str, has320: bool) -> (String, Option<f64>) {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = re(&R, r"(?i)_(48|96|160|320)\.(mp4|aac|mp3)([?#]|\z)");
    let Some(c) = r.captures(url) else {
        return (url.to_owned(), None);
    };
    let kbps: f64 = c[1].parse().unwrap_or(0.0);
    if !has320 {
        return (url.to_owned(), Some(kbps));
    }
    let whole = c
        .get(0)
        .map(|m| (m.start(), m.end() - c.get(3).map(|x| x.len()).unwrap_or(0)))
        .unwrap_or((0, 0));
    (
        format!("{}_320.{}{}", &url[..whole.0], &c[2], &url[whole.1..]),
        Some(320.0),
    )
}

/// `norm(s)`.
fn norm(s: &str) -> String {
    static A: OnceLock<Regex> = OnceLock::new();
    static B: OnceLock<Regex> = OnceLock::new();
    static C: OnceLock<Regex> = OnceLock::new();
    let s: String = s
        .to_lowercase()
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    let s = re(
        &A,
        r"\([^\n\r\x{2028}\x{2029}]*?\)|\[[^\n\r\x{2028}\x{2029}]*?\]",
    )
    .replace_all(&s, " ")
    .into_owned();
    let s = re(&B, r"(?-u:\b)(feat|ft|with|remaster(ed)?|version|official|audio|video|lyrics?)(?-u:\b)[^\n\r\x{2028}\x{2029}]*\z").replace(&s, " ").into_owned();
    let s = re(&C, r"[^a-z0-9]+").replace_all(&s, " ").into_owned();
    js::trim(&s).to_owned()
}

/// `similar(a, b)`.
fn similar(a: &str, b: &str) -> f64 {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if a.contains(&b) || b.contains(&a) {
        return 0.85;
    }
    let mut sa: Vec<&str> = Vec::new();
    for w in a.split(' ') {
        if !sa.contains(&w) {
            sa.push(w);
        }
    }
    let mut sb: Vec<&str> = Vec::new();
    for w in b.split(' ') {
        if !sb.contains(&w) {
            sb.push(w);
        }
    }
    let inter = sa.iter().filter(|x| sb.contains(x)).count();
    inter as f64 / sa.len().max(sb.len()) as f64
}

fn text(v: &Value) -> String {
    if js::truthy(v) {
        js::to_display(v)
    } else {
        String::new()
    }
}

/// `search(query)`.
async fn search(query: &str) -> Result<Vec<Value>, String> {
    let r = call(&[
        ("__call", json!("search.getResults")),
        ("q", json!(query)),
        ("p", json!("1")),
        ("n", json!("10")),
    ])
    .await?;
    Ok(r["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let artist: Vec<String> = x["more_info"]["artistMap"]["primary_artists"].as_array().into_iter().flatten().map(|a| js::to_display(&a["name"])).collect();
            static IMG: OnceLock<Regex> = OnceLock::new();
            let image = re(&IMG, "150x150|50x50").replace(&text(&x["image"]), "500x500").into_owned();
            let image = match image.strip_prefix("http:") {
                Some(rest) => format!("https:{rest}"),
                None => image,
            };
            json!({
                "id": x["id"], "title": x["title"], "artist": artist.join(", "),
                "album": if js::truthy(&x["more_info"]["album"]) { x["more_info"]["album"].clone() } else { json!("") },
                "duration": js::parse_int(&text(&x["more_info"]["duration"])).filter(|d| *d != 0.0).map(js::num).unwrap_or(json!(0)),
                "image": image,
            })
        })
        .collect())
}

impl Sources {
    /// `match(track)`: la misma grabación en JioSaavn (duración ±3 s y parecido ≥ 0,75), o `null`.
    async fn find(&self, track: &Value) -> Value {
        let id = js::to_display(&track["id"]);
        if let Some(v) = self
            .match_cache
            .lock()
            .ok()
            .and_then(|m| m.get(&id).cloned())
        {
            return v;
        }
        let title = text(&track["title"]);
        let artist = text(&track["artists"][0]["name"]);
        let dur = track["duration"].as_f64().unwrap_or(0.0);
        let mut found = Value::Null;
        match search(&format!("{title} {artist}")).await {
            Ok(results) => {
                let (mut best, mut best_score) = (Value::Null, 0.0);
                for r in results {
                    let rd = r["duration"].as_f64().unwrap_or(0.0);
                    if dur != 0.0 && rd != 0.0 && (rd - dur).abs() > 3.0 {
                        continue;
                    }
                    let score = similar(&text(&r["title"]), &title) * 0.6
                        + similar(&text(&r["artist"]), &artist) * 0.4;
                    if score > best_score {
                        best_score = score;
                        best = r;
                    }
                }
                if !best.is_null() && best_score >= 0.75 {
                    found = best;
                }
            }
            Err(e) => eprintln!("[jiosaavn] match {e}"),
        }
        if let Ok(mut m) = self.match_cache.lock() {
            m.insert(id, found.clone());
        }
        found
    }

    /// `streamFor(saavnId)`.
    async fn stream_for(saavn_id: &Value) -> Result<Value, String> {
        let r = call(&[
            ("__call", json!("song.getDetails")),
            ("pids", saavn_id.clone()),
        ])
        .await?;
        let song = r["songs"].get(0).cloned().filter(js::truthy).or_else(|| {
            r.as_object().and_then(|m| {
                m.values()
                    .find(|v| v.is_object() && js::truthy(&v["more_info"]))
                    .cloned()
            })
        });
        let Some(song) = song else {
            return Ok(Value::Null);
        };
        let url = decrypt(&text(&song["more_info"]["encrypted_media_url"]));
        if url.is_empty() {
            return Ok(Value::Null);
        }
        let has320 = js::to_display(&song["more_info"]["320kbps"]).to_lowercase() == "true";
        let (url, kbps) = best_url(&url, has320);
        if kbps.is_some_and(|k| k <= 96.0) {
            return Ok(Value::Null);
        }
        let head = http::get(
            &url,
            &[("Range", "bytes=0-1"), ("User-Agent", UA)],
            Duration::from_secs(60),
        )
        .await
        .ok_or("fetch failed")?;
        if head.status != 206 && head.status != 200 {
            return Ok(Value::Null);
        }
        let cr = head.header("content-range").unwrap_or_default();
        let Some(size) = js::parse_int(cr.split('/').nth(1).unwrap_or_default())
            .filter(|n| *n != 0.0 && !n.is_nan())
        else {
            return Ok(Value::Null);
        };
        Ok(json!({
            "url": url, "headers": { "User-Agent": UA }, "size": size, "chunk": 1024 * 1024, "mime": "audio/mp4", "codec": "aac",
            "bitrate": kbps.map(js::num).unwrap_or(json!(160)), "client": "JioSaavn", "clientName": "JIOSAAVN", "itag": null, "loudnessDb": null,
        }))
    }

    /// `override(videoId, meta)`: el audio de JioSaavn para esa canción, o `null` (4 s como mucho).
    pub async fn override_stream(&self, enabled: bool, video_id: &str, meta: &Value) -> Value {
        if !enabled || !js::truthy(&meta["title"]) {
            return Value::Null;
        }
        if let Some((s, at)) = self
            .overrides
            .lock()
            .ok()
            .and_then(|m| m.get(video_id).cloned())
        {
            if at.elapsed() < TTL {
                return s;
            }
        }
        let track = json!({ "id": video_id, "title": meta["title"], "artists": [{ "name": meta["artist"] }], "duration": meta["duration"] });
        let work = async {
            let m = self.find(&track).await;
            if m.is_null() {
                return Value::Null;
            }
            Self::stream_for(&m["id"]).await.unwrap_or(Value::Null)
        };
        let stream = tokio::time::timeout(Duration::from_secs(4), work)
            .await
            .unwrap_or(Value::Null);
        if let Ok(mut m) = self.overrides.lock() {
            m.insert(video_id.to_owned(), (stream.clone(), Instant::now()));
        }
        stream
    }

    /// `invalidate(videoId)`.
    pub fn invalidate(&self, video_id: &str) {
        if let Ok(mut m) = self.overrides.lock() {
            m.insert(video_id.to_owned(), (Value::Null, Instant::now()));
        }
    }

    /// `noteUsed(videoId, stream)`.
    pub fn note_used(&self, video_id: &str, stream: &Value) {
        let mut o = serde_json::Map::new();
        for k in ["mime", "codec", "bitrate", "client", "size"] {
            if let Some(v) = stream.get(k) {
                o.insert(k.into(), v.clone());
            }
        }
        if let Ok(mut m) = self.used.lock() {
            m.insert(video_id.to_owned(), Value::Object(o));
        }
    }

    /// `usedFor(videoId)`.
    pub fn used_for(&self, video_id: &str) -> Option<Value> {
        self.used.lock().ok().and_then(|m| m.get(video_id).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_like_js() {
        assert_eq!(norm("Despacito (Remix) feat. Justin"), "despacito");
        assert_eq!(norm("Canción [Live] - Versión"), "cancion");
        assert_eq!(similar("Gasolina", "Gasolina (Remix)"), 1.0);
        assert_eq!(similar("Luz de Neón", "Luz"), 0.85);
        let (u, k) = best_url("https://x/a_160.mp4?x=1", true);
        assert_eq!((u.as_str(), k), ("https://x/a_320.mp4?x=1", Some(320.0)));
        assert_eq!(best_url("https://x/a_96.mp3", false).1, Some(96.0));
        assert_eq!(best_url("https://x/a.mp3", true).1, None);
    }
}
