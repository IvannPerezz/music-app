//! Port de `src/lyrics.js`: los proveedores de letras (el proceso principal solo descarga; la
//! interfaz interpreta los formatos). `musixmatch` y `spicy` necesitan la sesión de Spotify y
//! `youtube` el grupo YouTube: hasta entonces no están portados (`None`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

use crate::http::{self, qs};
use crate::js;

const AGENT: &str = "BitChord (https://github.com/bitchord)";
const TIMEOUT: Duration = Duration::from_millis(7000);

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    // INFALLIBLE: expresiones fijas de este archivo, comprobadas por los tests.
    cell.get_or_init(|| {
        Regex::new(src).unwrap_or_else(|_| Regex::new("$^").unwrap_or_else(|_| unreachable!()))
    })
}

/// `get(url, { json })`: `None` si falla, no es 2xx o (con `json`) no es JSON.
async fn get(url: &str, json: bool) -> Option<Value> {
    let r = http::get(
        url,
        &[
            ("User-Agent", AGENT),
            ("Accept", "application/json, text/plain, */*"),
        ],
        TIMEOUT,
    )
    .await?;
    if !r.ok() {
        return None;
    }
    if json {
        r.json()
    } else {
        Some(Value::String(r.text()))
    }
}

/// `\s` de JS (con U+FEFF).
const S: &str = r"[\s\x{FEFF}]";
/// `.` de JS: todo menos terminadores de línea.
const DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

/// `cleanTitle(s)`.
fn clean_title(s: &str) -> String {
    static A: OnceLock<Regex> = OnceLock::new();
    static B: OnceLock<Regex> = OnceLock::new();
    let a = re(
        &A,
        &format!(
            r"{S}*[\(\[](?i-u:official|video|audio|lyric|lyrics|visualizer|remaster(?:ed)?|explicit|letra|mv|m/v)[^\)\]]*[\)\]]"
        ),
    );
    let b = re(&B, &format!(r"{S}+-{S}+(?i-u:topic)\z"));
    let s = a.replace_all(s, "");
    let s = b.replace(&s, "");
    js::trim(&s).to_owned()
}

/// `String(s || '')`.
fn str_or_empty(v: &Value) -> String {
    if js::truthy(v) {
        js::to_display(v)
    } else {
        String::new()
    }
}

/// `info(track)`.
struct Info {
    title: String,
    artist: String,
    album: String,
    duration: f64,
    video_id: Value,
}

fn info(track: &Value) -> Info {
    let first = track["artists"]
        .as_array()
        .and_then(|a| a.first())
        .map(|a| a["name"].clone())
        .unwrap_or(Value::Null);
    let album = &track["album"]["name"];
    Info {
        title: clean_title(&str_or_empty(&track["title"])),
        artist: clean_title(&str_or_empty(&first)),
        album: if js::truthy(album) {
            js::to_display(album)
        } else {
            String::new()
        },
        duration: js::math_round(
            track["duration"]
                .as_f64()
                .filter(|d| *d != 0.0)
                .unwrap_or(0.0),
        ),
        video_id: track["id"].clone(),
    }
}

/// `t.duration || undefined`.
fn dur(t: &Info) -> Value {
    if t.duration != 0.0 && !t.duration.is_nan() {
        js::num(t.duration)
    } else {
        Value::Null
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

/// `x || 0`, `x || -1` con números de JSON.
fn num_or(v: &Value, d: f64) -> f64 {
    v.as_f64().filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(d)
}

fn cmp_f64(a: f64, b: f64) -> std::cmp::Ordering {
    // Un comparador que da NaN cuenta como 0 en `Array.prototype.sort`.
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

fn res(format: &str, data: Value) -> Value {
    json!({ "format": format, "data": data })
}

// ---------------------------------------------------------------- proveedores

/// `BITCHORD_LRCLIB_URL` (servidor falso de las pruebas, ADR-029) o lrclib.net.
fn lrclib_base() -> String {
    std::env::var("BITCHORD_LRCLIB_URL").unwrap_or_else(|_| "https://lrclib.net".into())
}

async fn lrclib(t: &Info) -> Option<Value> {
    let base = lrclib_base();
    let q = qs(&[
        ("track_name", json!(t.title)),
        ("artist_name", json!(t.artist)),
        ("album_name", json!(t.album)),
        ("duration", dur(t)),
    ]);
    let mut hit = get(&format!("{base}/api/get?{q}"), true).await;
    let empty = |h: &Value| {
        !js::truthy(&h["syncedLyrics"])
            && !js::truthy(&h["plainLyrics"])
            && !js::truthy(&h["instrumental"])
    };
    if hit.as_ref().is_none_or(|h| !js::truthy(h) || empty(h)) {
        let q = qs(&[
            ("track_name", json!(t.title)),
            ("artist_name", json!(t.artist)),
        ]);
        if let Some(Value::Array(r)) = get(&format!("{base}/api/search?{q}"), true).await {
            if !r.is_empty() {
                let close = |x: &Value| {
                    t.duration == 0.0
                        || !js::truthy(&x["duration"])
                        || (num(&x["duration"]) - t.duration).abs() <= 4.0
                };
                hit = r
                    .iter()
                    .find(|x| js::truthy(&x["syncedLyrics"]) && close(x))
                    .or_else(|| r.iter().find(|x| js::truthy(&x["plainLyrics"]) && close(x)))
                    .cloned();
            }
        }
    }
    let hit = hit.filter(js::truthy)?;
    if js::truthy(&hit["instrumental"]) {
        return Some(res("plain", json!("♪ Instrumental ♪")));
    }
    if js::truthy(&hit["syncedLyrics"]) {
        return Some(res("lrc", hit["syncedLyrics"].clone()));
    }
    if js::truthy(&hit["plainLyrics"]) {
        return Some(res("plain", hit["plainLyrics"].clone()));
    }
    None
}

async fn kugou(t: &Info) -> Option<Value> {
    static STRIP: OnceLock<Regex> = OnceLock::new();
    static STAMPED: OnceLock<Regex> = OnceLock::new();
    static CREDIT: OnceLock<Regex> = OnceLock::new();
    let strip_re = re(&STRIP, &format!(r"[(（]{DOT}*?[)）]"));
    let strip = |s: &str| {
        let r = strip_re.replace_all(s, "");
        let r = js::trim(&r);
        if r.is_empty() {
            s.to_owned()
        } else {
            r.to_owned()
        }
    };
    let keyword = format!(
        "{} - {}{}",
        strip(&t.title),
        strip(&t.artist),
        if t.album.is_empty() {
            String::new()
        } else {
            format!(" {}", t.album)
        }
    );
    let q = qs(&[
        ("version", json!(9108)),
        ("plat", json!(0)),
        ("pagesize", json!(8)),
        ("showtype", json!(0)),
        ("keyword", json!(keyword)),
    ]);
    let songs = get(
        &format!("https://mobileservice.kugou.com/api/v3/search/song?{q}"),
        true,
    )
    .await;
    let mut items: Vec<Value> = songs
        .as_ref()
        .and_then(|s| s["data"]["info"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|i| t.duration == 0.0 || (num_or(&i["duration"], -1.0) - t.duration).abs() <= 8.0)
        .collect();
    items.sort_by(|a, b| {
        cmp_f64(
            (num(&a["duration"]) - t.duration).abs(),
            (num(&b["duration"]) - t.duration).abs(),
        )
    });
    let mut cand: Option<Value> = None;
    for i in &items {
        let q = qs(&[
            ("ver", json!(1)),
            ("man", json!("yes")),
            ("client", json!("pc")),
            ("hash", i["hash"].clone()),
        ]);
        let r = get(&format!("https://lyrics.kugou.com/search?{q}"), true).await;
        cand = r
            .and_then(|r| r["candidates"].get(0).cloned())
            .filter(js::truthy);
        if cand.is_some() {
            break;
        }
    }
    if cand.is_none() {
        let d = if t.duration != 0.0 {
            js::num(t.duration * 1000.0)
        } else {
            Value::Null
        };
        let q = qs(&[
            ("ver", json!(1)),
            ("man", json!("yes")),
            ("client", json!("pc")),
            ("keyword", json!(keyword)),
            ("duration", d),
        ]);
        let r = get(&format!("https://lyrics.kugou.com/search?{q}"), true).await;
        cand = r
            .and_then(|r| r["candidates"].get(0).cloned())
            .filter(js::truthy);
    }
    let cand = cand?;
    let q = qs(&[
        ("fmt", json!("lrc")),
        ("charset", json!("utf8")),
        ("client", json!("pc")),
        ("ver", json!(1)),
        ("id", cand["id"].clone()),
        ("accesskey", cand["accesskey"].clone()),
    ]);
    let dl = get(&format!("https://lyrics.kugou.com/download?{q}"), true).await?;
    let content = dl["content"].as_str().filter(|s| !s.is_empty())?;
    let bytes = node_base64(content);
    let lrc = String::from_utf8_lossy(&bytes).into_owned();
    let stamped_re = re(&STAMPED, r"^\[\d{2}:\d{2}\.\d{2,3}]");
    let credit = re(&CREDIT, &format!(r"{DOT}+][^\[]+[:：]{DOT}+"));
    let stamped: Vec<&str> = split_lines(&lrc)
        .into_iter()
        .filter(|l| stamped_re.is_match(l))
        .collect();
    let mut head = 0;
    let top = 30.min(stamped.len() as i64 - 1);
    let mut i = top;
    while i >= 0 {
        if credit.is_match(stamped[i as usize]) {
            head = i as usize + 1;
            break;
        }
        i -= 1;
    }
    let mut body: Vec<&str> = stamped[head.min(stamped.len())..].to_vec();
    let mut tail = 0;
    let top = 30.min(body.len() as i64 - 1);
    let mut i = 0i64;
    while i <= top {
        if credit.is_match(body[body.len() - 1 - i as usize]) {
            tail = i as usize + 1;
            break;
        }
        i += 1;
    }
    body.truncate(body.len() - tail);
    let lrc = body.join("\n");
    (!lrc.is_empty()).then(|| res("lrc", json!(lrc)))
}

/// `s.split(/\r?\n/)`.
fn split_lines(s: &str) -> Vec<&str> {
    s.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// `Buffer.from(s, 'base64')`: ignora lo que no es base64 y el relleno.
fn node_base64(s: &str) -> Vec<u8> {
    use base64::Engine as _;
    let clean: String = s
        .chars()
        .filter_map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '+' | '/' => Some(c),
            '-' => Some('+'),
            '_' => Some('/'),
            _ => None,
        })
        .collect();
    let cut = clean.len() - clean.len() % 4;
    let mut out = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(&clean[..cut])
        .unwrap_or_default();
    let rest = &clean[cut..];
    if rest.len() >= 2 {
        if let Ok(b) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(rest) {
            out.extend(b);
        }
    }
    out
}

async fn simpmusic(t: &Info) -> Option<Value> {
    if !js::truthy(&t.video_id) {
        return None;
    }
    let id = http::encode_uri_component(&js::to_display(&t.video_id));
    let r = get(&format!("https://api-lyrics.simpmusic.org/v1/{id}"), true).await?;
    if !js::truthy(&r["success"]) {
        return None;
    }
    let mut list: Vec<Value> = r["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|x| t.duration == 0.0 || (num_or(&x["duration"], 0.0) - t.duration).abs() <= 10.0)
        .collect();
    list.sort_by(|a, b| {
        cmp_f64(
            (num_or(&a["duration"], 0.0) - t.duration).abs(),
            (num_or(&b["duration"], 0.0) - t.duration).abs(),
        )
    });
    let tr = list.into_iter().next()?;
    if js::truthy(&tr["richSyncLyrics"]) {
        let fallback = if js::truthy(&tr["syncedLyrics"]) {
            res("lrc", tr["syncedLyrics"].clone())
        } else {
            Value::Null
        };
        return Some(
            json!({ "format": "elrc", "data": tr["richSyncLyrics"], "fallback": fallback }),
        );
    }
    if js::truthy(&tr["syncedLyrics"]) {
        return Some(res("lrc", tr["syncedLyrics"].clone()));
    }
    if js::truthy(&tr["plainLyrics"]) {
        return Some(res("plain", tr["plainLyrics"].clone()));
    }
    None
}

async fn betterlyrics(endpoint: &str, t: &Info) -> Option<Value> {
    let q = qs(&[
        ("s", json!(t.title)),
        ("a", json!(t.artist)),
        ("d", dur(t)),
        ("al", json!(t.album)),
    ]);
    let raw = get(&format!("{endpoint}?{q}"), false).await?;
    js::truthy(&raw).then(|| res("provider", raw))
}

const LP_MIRRORS: [&str; 6] = [
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.atomix.one",
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.workers.dev",
    "https://lyricsplus-seven.vercel.app",
    "https://lyrics-plus-backend.vercel.app",
];

fn lp_last_good() -> &'static Mutex<Option<String>> {
    static L: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(None))
}

/// Carrera de espejos: gana la primera respuesta con letra.
async fn lyricsplus(t: &Info) -> Option<Value> {
    let last = lp_last_good().lock().ok().and_then(|g| g.clone());
    let mut hosts: Vec<String> = Vec::new();
    if let Some(l) = &last {
        hosts.push(l.clone());
    }
    hosts.extend(
        LP_MIRRORS
            .iter()
            .filter(|m| last.as_deref() != Some(**m))
            .map(|m| m.to_string()),
    );
    let q = qs(&[
        ("title", json!(t.title)),
        ("artist", json!(t.artist)),
        ("duration", dur(t)),
        ("album", json!(t.album)),
    ]);
    let mut set = tokio::task::JoinSet::new();
    for host in hosts {
        let url = format!("{host}/v2/lyrics/get?{q}");
        set.spawn(async move { (host, get(&url, true).await) });
    }
    while let Some(done) = set.join_next().await {
        let Ok((host, r)) = done else { continue };
        if let Some(r) = r {
            if r["lyrics"].as_array().is_some_and(|a| !a.is_empty()) {
                if let Ok(mut g) = lp_last_good().lock() {
                    *g = Some(host);
                }
                set.abort_all();
                return Some(res("lyricsplus", r));
            }
        }
    }
    None
}

async fn unison(t: &Info) -> Option<Value> {
    let q = qs(&[
        ("song", json!(t.title)),
        ("artist", json!(t.artist)),
        ("album", json!(t.album)),
        ("duration", dur(t)),
    ]);
    let r = get(&format!("https://unison.boidu.dev/lyrics?{q}"), true).await?;
    let d = if js::truthy(&r["success"]) {
        r["data"].clone()
    } else {
        Value::Null
    };
    if !js::truthy(&d["lyrics"]) {
        return None;
    }
    let s = |v: &Value| {
        if v.is_null() && !d.as_object().is_some_and(|m| m.contains_key("format")) {
            "undefined".to_owned()
        } else {
            js::to_display(v)
        }
    };
    if s(&d["format"]).to_lowercase() == "ttml" {
        return Some(res("ttml", d["lyrics"].clone()));
    }
    if js::to_display(&d["syncType"]).to_lowercase() == "plain" {
        return Some(res("plain", d["lyrics"].clone()));
    }
    Some(
        json!({ "format": "elrc", "data": d["lyrics"], "fallback": res("lrc", d["lyrics"].clone()) }),
    )
}

/// `norm(s)` de BiniLyrics y NetEase.
fn norm(s: &Value) -> String {
    static A: OnceLock<Regex> = OnceLock::new();
    static B: OnceLock<Regex> = OnceLock::new();
    static C: OnceLock<Regex> = OnceLock::new();
    static D: OnceLock<Regex> = OnceLock::new();
    let s = str_or_empty(s).to_lowercase();
    let s = re(&A, &format!(r"{S}*[\(\[][^\)\]]*[\)\]]"))
        .replace_all(&s, "")
        .into_owned();
    let s = re(&B, &format!(r"{S}+-{S}+{DOT}*\z"))
        .replace(&s, "")
        .into_owned();
    let s = re(&C, &format!(r"(?-u:\b)(feat|ft)\.{DOT}*\z"))
        .replace(&s, "")
        .into_owned();
    let s: String = s
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    let s = re(&D, r"[^\p{L}\p{N}]+").replace_all(&s, " ").into_owned();
    js::trim(&s).to_owned()
}

async fn binilyrics(t: &Info) -> Option<Value> {
    let q = qs(&[("track", json!(t.title)), ("artist", json!(t.artist))]);
    let r = get(&format!("https://lrc.red/api/v1?{q}"), true).await;
    let title = norm(&json!(t.title));
    let artist = norm(&json!(t.artist));
    let rank = |x: &Value| match x["timing_type"].as_str() {
        Some("word") | Some("syllable") => Some(0.0),
        Some("line") => Some(1.0),
        _ => None,
    };
    let mut hits: Vec<Value> = r
        .and_then(|r| r["results"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|x| {
            js::truthy(&x["lyricsUrl"]) && rank(x).is_some() && norm(&x["track_name"]) == title
        })
        .filter(|x| {
            let a = norm(&x["artist_name"]);
            let off = if t.duration != 0.0 && js::truthy(&x["duration"]) {
                (num(&x["duration"]) - t.duration).abs()
            } else {
                0.0
            };
            off <= 8.0
                && (a.contains(&artist) || artist.contains(&a) || (t.duration != 0.0 && off <= 3.0))
        })
        .collect();
    hits.sort_by(|a, b| {
        let r = rank(a).unwrap_or(0.0) - rank(b).unwrap_or(0.0);
        let d = (num_or(&a["duration"], 0.0) - t.duration).abs()
            - (num_or(&b["duration"], 0.0) - t.duration).abs();
        cmp_f64(if r != 0.0 { r } else { d }, 0.0)
    });
    let hit = hits.into_iter().next()?;
    let ttml = get(&js::to_display(&hit["lyricsUrl"]), false).await?;
    ttml.as_str()
        .is_some_and(|s| s.contains("<tt"))
        .then(|| res("ttml", ttml))
}

async fn ne_get(url: &str) -> Option<Value> {
    let r = http::get(
        url,
        &[
            ("User-Agent", "Mozilla/5.0"),
            ("Referer", "https://music.163.com/"),
        ],
        TIMEOUT,
    )
    .await?;
    if r.ok() {
        r.json()
    } else {
        None
    }
}

async fn netease(t: &Info) -> Option<Value> {
    let q = qs(&[
        ("s", json!(format!("{} {}", t.title, t.artist))),
        ("type", json!(1)),
        ("limit", json!(10)),
    ]);
    let r = ne_get(&format!("https://music.163.com/api/search/get?{q}")).await;
    let title = norm(&json!(t.title));
    let artist = norm(&json!(t.artist));
    let songs = r
        .and_then(|r| r["result"]["songs"].as_array().cloned())
        .unwrap_or_default();
    let song = songs.into_iter().find(|x| {
        if norm(&x["name"]) != title {
            return false;
        }
        let off = if t.duration != 0.0 && js::truthy(&x["duration"]) {
            (num(&x["duration"]) / 1000.0 - t.duration).abs()
        } else {
            0.0
        };
        let who: Vec<String> = x["artists"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| norm(&a["name"]))
            .collect();
        off <= 5.0
            && (who
                .iter()
                .any(|a| !a.is_empty() && (a.contains(&artist) || artist.contains(a.as_str())))
                || (t.duration != 0.0 && off <= 2.0))
    })?;
    let q = qs(&[
        ("id", song["id"].clone()),
        ("lv", json!(-1)),
        ("kv", json!(-1)),
        ("tv", json!(-1)),
        ("yv", json!(-1)),
    ]);
    let l = ne_get(&format!("https://music.163.com/api/song/lyric/v1?{q}")).await;
    static YRC: OnceLock<Regex> = OnceLock::new();
    let yrc_re = re(&YRC, r"^\[\d+,\d+\]");
    let yrc_text = l
        .as_ref()
        .map(|l| str_or_empty(&l["yrc"]["lyric"]))
        .unwrap_or_default();
    let yrc: Vec<&str> = yrc_text
        .split('\n')
        .filter(|x| yrc_re.is_match(x))
        .collect();
    if !yrc.is_empty() {
        return Some(res("provider", json!(yrc.join("\n"))));
    }
    let lrc = l.map(|l| l["lrc"]["lyric"].clone()).filter(js::truthy)?;
    Some(res("lrc", lrc))
}

// ---------------------------------------------------------------- canal

/// La caché de `fetchLyrics` (por proceso, como el módulo de JS).
#[derive(Default)]
pub struct Cache(Mutex<HashMap<String, Value>>);

/// `fetchLyrics(track, providerId)`. `None`: proveedor que depende de un grupo aún sin portar.
pub async fn fetch_lyrics(
    cache: &Cache,
    track: &Value,
    provider: &Value,
) -> Option<Result<Value, String>> {
    let cache = || &cache.0;
    let id = js::to_display(provider);
    const KNOWN: [&str; 12] = [
        "lrclib",
        "kugou",
        "simpmusic",
        "unison",
        "youtube",
        "lyricsplus",
        "binilyrics",
        "netease",
        "musixmatch",
        "spicy",
        "betterlyrics",
        "betterlyrics_qq",
    ];
    if !provider.is_string() || !KNOWN.contains(&id.as_str()) {
        let shown = if provider.is_null() {
            "undefined".to_owned()
        } else {
            id
        };
        return Some(Err(format!("Proveedor de letras desconocido: {shown}")));
    }
    if matches!(id.as_str(), "musixmatch" | "spicy" | "youtube") {
        return None;
    }
    let key = format!(
        "{id}|{}",
        if track["id"].is_null() {
            "undefined".to_owned()
        } else {
            js::to_display(&track["id"])
        }
    );
    if let Some(v) = cache().lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Some(Ok(v));
    }
    let t = info(track);
    let out = match id.as_str() {
        "lrclib" => lrclib(&t).await,
        "kugou" => kugou(&t).await,
        "simpmusic" => simpmusic(&t).await,
        "unison" => unison(&t).await,
        "lyricsplus" => lyricsplus(&t).await,
        "binilyrics" => binilyrics(&t).await,
        "netease" => netease(&t).await,
        "betterlyrics" => betterlyrics("https://lyrics-api.boidu.dev/getLyrics", &t).await,
        "betterlyrics_qq" => betterlyrics("https://lyrics-api.boidu.dev/qq/getLyrics", &t).await,
        _ => None,
    }
    .unwrap_or(Value::Null);
    if let Ok(mut c) = cache().lock() {
        if c.len() > 400 {
            c.clear();
        }
        c.insert(key, out.clone());
    }
    Some(Ok(out))
}

/// `testSpicy(key)`.
pub async fn test_spicy(key: &Value) -> Value {
    let key = js::trim(&str_or_empty(key)).to_owned();
    if key.is_empty() {
        return json!({ "ok": false, "why": "empty" });
    }
    let auth = format!("Bearer {key}");
    let Some(r) = http::get(
        "https://api.spicylyrics.org/v1/lyrics/3Gfs29GWViOqUnHSBq911p",
        &[("Authorization", &auth), ("Accept", "application/json")],
        TIMEOUT,
    )
    .await
    else {
        return json!({ "ok": false, "why": "net" });
    };
    if r.ok() || r.status == 404 {
        return json!({ "ok": true });
    }
    let err = r
        .json()
        .map(|j| str_or_empty(&j["Body"]["error"]))
        .unwrap_or_default();
    if r.status == 403 && err.to_lowercase().contains("origin") {
        return json!({ "ok": false, "why": "origin" });
    }
    if r.status == 401 || r.status == 403 {
        return json!({ "ok": false, "why": "key" });
    }
    if r.status == 429 {
        return json!({ "ok": false, "why": "limit" });
    }
    json!({ "ok": false, "why": "net", "status": r.status })
}

// ---------------------------------------------------------------- modo mock (src/mock.js)

const MOCK_LINES: [&str; 9] = [
    "Bajo la luz de neón",
    "la ciudad se queda en calma",
    "y tu voz en la canción",
    "me devuelve el alma",
    "",
    "Cruzamos la avenida",
    "sin mirar atrás",
    "la noche está encendida",
    "y no hay nada más",
];

/// `fetchLyrics` de `src/mock.js`.
pub fn mock_lyrics(track: &Value, provider: &Value) -> Value {
    if str_or_empty(&track["title"]).contains("Paper Planes") {
        return Value::Null;
    }
    let lines = || MOCK_LINES.iter().filter(|l| !l.is_empty());
    match provider.as_str() {
        Some("spicy") if std::env::var_os("BITCHORD_MOCK_SPICY").is_some() => {
            let data: Vec<Value> = lines()
                .enumerate()
                .map(|(i, text)| {
                    let i = i as f64;
                    let words: Vec<Value> = text
                        .split(' ')
                        .enumerate()
                        .map(|(k, w)| {
                            let k = k as f64;
                            json!({ "start": js::num(1.5 + i * 3.0 + k * 0.45), "end": js::num(1.5 + i * 3.0 + k * 0.45 + 0.42), "text": w })
                        })
                        .collect();
                    json!({ "time": js::num(1.5 + i * 3.0), "text": text, "words": words })
                })
                .collect();
            json!({ "format": "lines", "attribution": { "source": "spicy_lyrics", "via": "", "uploader": { "name": "subidor", "url": "https://example.com/u" }, "maker": { "name": "sincronizador", "url": "https://example.com/m" } }, "data": data })
        }
        Some("lyricsplus") => {
            let lyrics: Vec<Value> = lines()
                .enumerate()
                .map(|(i, text)| {
                    let t0 = 1500 + i * 3000;
                    let words: Vec<&str> = text.split(' ').collect();
                    let n = words.len();
                    let syllabus: Vec<Value> = words
                        .iter()
                        .enumerate()
                        .map(|(k, w)| json!({ "time": t0 + k * 450, "duration": if k == n - 1 { 1300 } else { 420 }, "text": format!("{w}{}", if k < n - 1 { " " } else { "" }) }))
                        .collect();
                    json!({ "time": t0, "duration": 2600, "text": text, "syllabus": syllabus })
                })
                .collect();
            json!({ "format": "lyricsplus", "data": { "lyrics": lyrics } })
        }
        Some("lrclib") => {
            let data: Vec<String> = MOCK_LINES
                .iter()
                .enumerate()
                .map(|(i, l)| format!("[00:{:0>2}.50]{l}", 1 + i * 3))
                .collect();
            json!({ "format": "lrc", "data": data.join("\n") })
        }
        _ => Value::Null,
    }
}

/// `testSpicy` de `src/mock.js`.
pub fn mock_test_spicy(key: &Value) -> Value {
    let k = str_or_empty(key);
    if k.starts_with("sl_pk_") {
        json!({ "ok": true })
    } else {
        json!({ "ok": false, "why": if js::truthy(key) { "key" } else { "empty" } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_and_norm_like_js() {
        assert_eq!(clean_title("Despacito (Official Video)"), "Despacito");
        assert_eq!(
            clean_title("Bohemian Rhapsody [Remastered 2011] (Lyric Video)"),
            "Bohemian Rhapsody"
        );
        assert_eq!(clean_title("Alan Walker - Topic"), "Alan Walker");
        assert_eq!(clean_title("Canción (en vivo)"), "Canción (en vivo)");
        assert_eq!(norm(&json!("Héroes (Remix) - Live feat. X")), "heroes");
        assert_eq!(norm(&json!("Mi Gente ft. Beyoncé")), "mi gente");
        assert_eq!(norm(&json!("米津玄師")), "米津玄師");
        assert_eq!(norm(&json!("Ñandú, el ave")), "nandu el ave");
        assert_eq!(norm(&Value::Null), "");
    }

    #[test]
    fn base64_like_node() {
        assert_eq!(node_base64("aG9sYQ=="), b"hola");
        assert_eq!(node_base64("aG9s\nYQ"), b"hola");
    }

    #[test]
    fn mock_lrc() {
        let v = mock_lyrics(&json!({ "title": "x" }), &json!("lrclib"));
        assert!(v["data"]
            .as_str()
            .is_some_and(|s| s.starts_with("[00:01.50]Bajo la luz de neón\n[00:04.50]")));
        assert_eq!(
            mock_lyrics(&json!({ "title": "Paper Planes" }), &json!("lrclib")),
            Value::Null
        );
    }
}
