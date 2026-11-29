//! La parte de YouTube de `src/mock.js` (modo mock, ADR-012): los mismos datos de prueba, para que
//! la app y la prueba de humo funcionen sin internet.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::js;

const PALETTE: [(&str, &str); 8] = [
    ("#ff5f6d", "#ffc371"),
    ("#2193b0", "#6dd5ed"),
    ("#8e2de2", "#4a00e0"),
    ("#11998e", "#38ef7d"),
    ("#fc4a1a", "#f7b733"),
    ("#ee0979", "#ff6a00"),
    ("#3a1c71", "#d76d77"),
    ("#1f4037", "#99f2c8"),
];
const NAMES: [&str; 12] = [
    "Luz de Neón",
    "Midnight Drive",
    "Olas",
    "Paper Planes",
    "Ciudad Dormida",
    "Golden Hour",
    "Satélites",
    "Echoes",
    "Verano Eterno",
    "Afterglow",
    "Nubes Rosas",
    "Static Hearts",
];
const ARTISTS: [&str; 5] = [
    "Lúa Vega",
    "The Night Owls",
    "Marea Alta",
    "Kite Club",
    "Solenne",
];

/// `art(i)`: un degradado SVG como `data:`.
pub fn art(i: usize) -> String {
    let (a, b) = PALETTE[i % PALETTE.len()];
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs><rect width="400" height="400" fill="url(#g)"/><circle cx="{}" cy="{}" r="{}" fill="#fff" fill-opacity=".18"/></svg>"##,
        120 + (i * 37) % 160,
        140 + (i * 53) % 120,
        60 + (i * 13) % 50
    );
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg))
}

/// `track(i)`.
pub fn track(i: usize) -> Value {
    let id: String = format!("mockvideo{i:02}").chars().take(11).collect();
    json!({
        "kind": "track", "id": id, "title": NAMES[i % NAMES.len()],
        "artists": [{ "name": ARTISTS[i % ARTISTS.len()], "id": format!("UCmock{}", i % ARTISTS.len()) }],
        "album": { "id": format!("MPREmock{}", i % 4), "name": format!("Álbum {}", i % 4 + 1) }, "duration": 40, "thumb": art(i),
    })
}

/// `card(kind, i)`.
pub fn card(kind: &str, i: usize) -> Value {
    let prefix = match kind {
        "album" => "MPREmock",
        "artist" => "UCmock",
        _ => "PLmock",
    };
    let title = if kind == "artist" {
        ARTISTS[i % 5].to_owned()
    } else {
        NAMES[(i + 3) % NAMES.len()].to_owned()
    };
    let subtitle = match kind {
        "album" => format!("Álbum · {}", ARTISTS[i % 5]),
        "artist" => "1,2 M suscriptores".to_owned(),
        _ => "Playlist · YouTube Music".to_owned(),
    };
    json!({ "kind": kind, "id": format!("{prefix}{i}"), "title": title, "subtitle": subtitle, "thumb": art(i + 2) })
}

fn tracks(n: usize, from: usize) -> Value {
    Value::Array((0..n).map(|i| track(i + from)).collect())
}

fn cards(kind: &str, n: usize) -> Value {
    Value::Array((0..n).map(|i| card(kind, i)).collect())
}

pub fn home() -> Value {
    let quick: Vec<Value> = (0..8)
        .map(|i| {
            let mut t = track(i);
            t["feedback"] =
                json!({ "item": format!("fbitem{i}"), "artist": format!("fbartist{i}") });
            t
        })
        .collect();
    json!([
        { "title": "Selección rápida", "layout": "list", "items": quick },
        { "title": "Álbumes para ti", "layout": "cards", "items": cards("album", 8) },
        { "title": "Mixes", "layout": "cards", "items": cards("playlist", 6) },
        { "title": "Artistas", "layout": "cards", "items": cards("artist", 5) },
    ])
}

pub fn search(q: &Value) -> Value {
    let mut out = Vec::new();
    if q.as_str() == Some("lua vegaa") {
        out.push(json!({ "layout": "correction", "title": "", "items": [], "query": "lua vega", "auto": true }));
    }
    out.push(json!({ "title": "Resultado principal", "layout": "top", "top": { "kind": "artist", "id": "UCmock0", "title": "Lúa Vega", "subtitle": "Artista · 1,2 M de oyentes mensuales", "thumb": art(5) }, "items": tracks(4, 0) }));
    out.push(json!({ "title": "Canciones · Lúa Vega", "layout": "list", "items": tracks(5, 0), "artistId": "UCmock0" }));
    out.push(json!({ "title": "Álbumes · Lúa Vega", "layout": "cards", "items": cards("album", 4), "artistId": "UCmock0" }));
    out.push(json!({ "title": "Canciones", "layout": "list", "items": tracks(6, 2) }));
    out.push(json!({ "title": "Álbumes", "layout": "cards", "items": cards("album", 6) }));
    Value::Array(out)
}

/// `q + ' remix'`… (con `undefined`, «undefined remix»).
pub fn suggestions(q: Option<&Value>) -> Value {
    let q = match q {
        None => "undefined".to_owned(),
        Some(v) => js::to_display(v),
    };
    json!([
        format!("{q} remix"),
        format!("{q} en vivo"),
        format!("{q} acústico")
    ])
}

/// `detail(kind, id)`: `id` tal cual (si no viene, la clave no sale en JSON).
fn detail(kind: &str, id: Option<&Value>) -> Value {
    let mut d = serde_json::Map::new();
    d.insert("kind".into(), json!(kind));
    if let Some(id) = id {
        d.insert("id".into(), id.clone());
    }
    d.insert(
        "title".into(),
        json!(if kind == "album" {
            "Álbum 1"
        } else {
            "Mix de la semana"
        }),
    );
    d.insert("subtitle".into(), json!("Lúa Vega · 2025"));
    d.insert("meta".into(), json!("10 canciones · 38 min"));
    d.insert("thumb".into(), json!(art(3)));
    d.insert("tracks".into(), tracks(10, 0));
    d.insert("sections".into(), json!([]));
    Value::Object(d)
}

pub fn album(id: Option<&Value>) -> Value {
    detail("album", id)
}

pub fn playlist(id: Option<&Value>) -> Value {
    detail("playlist", id)
}

pub fn artist(id: Option<&Value>) -> Value {
    let mut d = serde_json::Map::new();
    d.insert("kind".into(), json!("artist"));
    if let Some(id) = id {
        d.insert("id".into(), id.clone());
    }
    d.insert("title".into(), json!("Lúa Vega"));
    d.insert("subtitle".into(), json!("1,2 M suscriptores"));
    d.insert("thumb".into(), json!(art(5)));
    d.insert(
        "sections".into(),
        json!([{ "title": "Canciones", "layout": "list", "items": tracks(5, 0) }, { "title": "Álbumes", "layout": "cards", "items": cards("album", 4) }]),
    );
    Value::Object(d)
}

pub fn up_next() -> Value {
    tracks(10, 5)
}

pub fn stream_info() -> Value {
    json!({ "mime": "audio/wav", "codec": "pcm", "bitrate": 705, "client": "MOCK" })
}

pub fn library() -> Value {
    json!({ "playlists": cards("playlist", 4), "albums": cards("album", 3), "artists": cards("artist", 3) })
}

pub fn history() -> Value {
    tracks(6, 1)
}

pub fn account_playlists() -> Value {
    cards("playlist", 4)
}

/// `deleteAccountPlaylist(id)`: la primera se comporta como una lista que YouTube no deja borrar.
pub fn delete_account_playlist(id: &Value) -> Result<Value, String> {
    if id.as_str() == Some("PLmock0") {
        return Err("Request to https://www.youtube.com/youtubei/v1/playlist/delete failed with status code 400".into());
    }
    Ok(json!(true))
}

/// `ids.length` de `addToAccountPlaylist` (y el error de JS si no hay lista).
pub fn add_to_account_playlist(ids: Option<&Value>) -> Result<Value, String> {
    match ids {
        None | Some(Value::Null) => Err(format!(
            "Cannot read properties of {} (reading 'length')",
            if ids.is_none() { "undefined" } else { "null" }
        )),
        Some(Value::Array(a)) => Ok(json!(a.len())),
        Some(Value::String(s)) => Ok(json!(s.encode_utf16().count())),
        Some(_) => Ok(Value::Null),
    }
}

/// `searchSongs(q)` (lo usa la sincronización con Spotify).
pub async fn search_songs(q: &str) -> Value {
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let lower = q.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| js::is_js_space(c)).collect();
    let base: Vec<Value> = (0..12).map(track).collect();
    if q.contains("zzz") {
        return json!([]);
    }
    let hits: Vec<Value> = base
        .iter()
        .filter(|t| {
            let title = t["title"].as_str().unwrap_or_default().to_lowercase();
            words.iter().any(|w| title.contains(w))
        })
        .cloned()
        .collect();
    let tag = q
        .encode_utf16()
        .fold(7u32, |s, c| (s * 31 + c as u32) % 100);
    let pick = if hits.is_empty() {
        vec![base[q.encode_utf16().count() % 12].clone()]
    } else {
        hits
    };
    Value::Array(
        pick.into_iter()
            .map(|mut t| {
                let id: String = t["id"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(9)
                    .collect::<String>()
                    + &format!("{tag:02}");
                t["id"] = json!(id.chars().take(11).collect::<String>());
                t
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_like_js() {
        assert_eq!(track(0)["id"], json!("mockvideo00"));
        assert_eq!(track(12)["title"], json!("Luz de Neón"));
        assert!(art(1).starts_with("data:image/svg+xml;base64,PHN2Zy"));
        assert_eq!(card("artist", 7)["title"], json!("Marea Alta"));
    }
}
