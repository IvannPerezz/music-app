//! Port de `src/canvas.js`: las portadas animadas (el vídeo en bucle que tienen algunos discos en
//! lugar de la portada fija). Tres fuentes públicas, por orden: Apple Music, Tidal y una lista de la
//! comunidad. Cada respuesta se comprueba contra lo que suena, y cualquier fallo es «sin portada
//! animada» (`null`): el canal nunca da error.
//!
//! `BITCHORD_CANVAS_URL` apunta las tres a un servidor falso (`rust/app-cases/fakes/canvas.mjs`,
//! ADR-029), igual que en `src/canvas.js` de esta rama.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::http::{self, encode_uri_component};
use crate::{js, Ctx};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36";
const TIMEOUT: Duration = Duration::from_millis(12000);
const HALF_HOUR: f64 = 30.0 * 60e3;

/// Un fallo que en el original es una excepción: corta esa fuente y se pasa a la siguiente.
type R<T> = Result<T, String>;

struct Urls {
    apple_web: String,
    amp: String,
    tidal: String,
    community: String,
}

fn urls() -> &'static Urls {
    static U: OnceLock<Urls> = OnceLock::new();
    U.get_or_init(|| match std::env::var("BITCHORD_CANVAS_URL") {
        Ok(f) if !f.is_empty() => Urls {
            apple_web: format!("{f}/apple"),
            amp: format!("{f}/amp/v1/catalog"),
            tidal: format!("{f}/tidal"),
            community: format!("{f}/community/canvas.json"),
        },
        _ => Urls {
            apple_web: "https://music.apple.com".into(),
            amp: "https://amp-api.music.apple.com/v1/catalog".into(),
            tidal: "https://api.tidal.com".into(),
            community: "https://vivimusicanvas.mkmdevilmi.workers.dev/canvas.json".into(),
        },
    })
}

/// `configure({ countryCode: app.getLocaleCountryCode() })`: el país de la región de Windows, o
/// `us` si no es un código de dos letras.
fn country() -> &'static str {
    static C: OnceLock<String> = OnceLock::new();
    C.get_or_init(|| {
        let c = locale_country_code();
        if c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic()) {
            c.to_ascii_lowercase()
        } else {
            "us".into()
        }
    })
}

/// `app.getLocaleCountryCode()` de Electron en Windows: `LOCALE_SISO3166CTRYNAME` de la configuración
/// regional del usuario y, si no hay, de la del sistema.
#[cfg(windows)]
fn locale_country_code() -> String {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SISO3166CTRYNAME};
    let read = |name: PCWSTR| -> Option<String> {
        let mut buf = [0u16; 85];
        // SAFETY: `name` es nulo (usuario) o una cadena fija terminada en cero; el búfer es nuestro.
        let n = unsafe { GetLocaleInfoEx(name, LOCALE_SISO3166CTRYNAME, Some(&mut buf)) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]))
    };
    read(PCWSTR::null())
        .or_else(|| read(w!("!x-sys-default-locale")))
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn locale_country_code() -> String {
    String::new()
}

/// `get(url, headers)`: lanza si la petición falla (red o 12 s), no si el estado no es 2xx.
async fn get(url: &str, headers: &[(&str, &str)]) -> R<http::Response> {
    let mut h = vec![("User-Agent", UA)];
    h.extend_from_slice(headers);
    http::get(url, &h, TIMEOUT)
        .await
        .ok_or_else(|| "fetch failed".to_owned())
}

/// `r.json()`: lanza si no es JSON.
fn json_of(r: &http::Response) -> R<Value> {
    r.json()
        .ok_or_else(|| "Unexpected token in JSON".to_owned())
}

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    // INFALLIBLE: expresiones fijas de este archivo, comprobadas por los tests.
    cell.get_or_init(|| {
        Regex::new(src).unwrap_or_else(|_| Regex::new("$^").unwrap_or_else(|_| unreachable!()))
    })
}

/// `\s` de JS.
const S: &str = r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

/// Una palabra con `/i` de JS sin `u` (solo mayúsculas y minúsculas ASCII; `ſ` no es `s`).
fn ci(word: &str) -> String {
    word.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                regex::escape(&c.to_string())
            }
        })
        .collect()
}

/// `\b` de JS sin `u`: solo `[A-Za-z0-9_]` cuentan como letras.
const B: &str = r"(?-u:\b)";

/// `String(s || '')` (`None` es `undefined`).
fn str_or_empty(v: Option<&Value>) -> String {
    match v {
        Some(v) if js::truthy(v) => js::to_display(v),
        _ => String::new(),
    }
}

/// `String(v)`, con `undefined` para la clave que no está.
fn js_string(v: Option<&Value>) -> String {
    v.map_or_else(|| "undefined".to_owned(), js::to_display)
}

// ---------------------------------------------------------------- matching

/// `norm(s)`: sin mayúsculas, acentos ni puntuación.
fn norm(s: &str) -> String {
    static MARKS: OnceLock<Regex> = OnceLock::new();
    let nfd: String = s.nfd().collect();
    let lower = re(&MARKS, r"\p{M}+").replace_all(&nfd, "").to_lowercase();
    // `[^a-z0-9\s]` → espacio, y luego `\s+` → un espacio: todo lo demás acaba siendo un espacio.
    let mut out = String::with_capacity(lower.len());
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn norm_v(v: Option<&Value>) -> String {
    norm(&str_or_empty(v))
}

/// `splitArtists(s)`: un crédito en sus artistas.
fn split_artists(s: &str) -> Vec<String> {
    static SEP: OnceLock<Regex> = OnceLock::new();
    let sep = re(
        &SEP,
        &format!(
            r"{S}*,{S}*|{S}*&{S}*|{S}+×{S}+|{S}+{x}{S}+|{B}{feat}\.?{B}|{B}{ft}\.?{B}|{B}{featuring}{B}|{B}{with}{B}",
            x = ci("x"),
            feat = ci("feat"),
            ft = ci("ft"),
            featuring = ci("featuring"),
            with = ci("with"),
        ),
    );
    sep.split(s).map(norm).filter(|p| !p.is_empty()).collect()
}

/// `clean(s)`: sin el envoltorio de los títulos de YouTube.
fn clean(v: Option<&Value>) -> String {
    static PACK: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    let pack = re(
        &PACK,
        &format!(
            r"\((?:{from}|{official}|{lyrical}|{video}|{audio})[^)]*\)|\[[^\]]*\]|{B}(?:{official} (?:{video}|{audio}|{music} {video})|{lyrical}|{full} {song}|4{k} {video}){B}",
            from = ci("from"),
            official = ci("official"),
            lyrical = ci("lyrical"),
            video = ci("video"),
            audio = ci("audio"),
            music = ci("music"),
            full = ci("full"),
            song = ci("song"),
            k = ci("k"),
        ),
    );
    let s = str_or_empty(v);
    let replaced = pack.replace_all(&s, " ");
    let first = replaced.split(" | ").next().unwrap_or_default();
    let spaced = re(&SPACES, &format!("{S}+")).replace_all(first, " ");
    let out = js::trim(&spaced);
    if out.is_empty() {
        s
    } else {
        out.to_owned()
    }
}

/// `mainCredited(want, got)`: el artista principal tiene que estar en los créditos.
fn main_credited(want: &str, got: &str) -> bool {
    let w = split_artists(want);
    let g = split_artists(got);
    !w.is_empty() && !g.is_empty() && g.contains(&w[0])
}

const COMPILATION: [&str; 8] = [
    "playlist",
    "set list",
    "essentials",
    "dj mix",
    "mixed",
    "apple music",
    "today's hits",
    "session",
];

fn is_compilation(name: Option<&Value>) -> bool {
    let n = str_or_empty(name).to_lowercase();
    COMPILATION.iter().any(|m| n.contains(m))
}

/// Inserta la clave solo si no es `undefined` (`JSON.stringify` la quita).
fn put(m: &mut Map<String, Value>, k: &str, v: Option<&Value>) {
    if let Some(v) = v {
        m.insert(k.to_owned(), v.clone());
    }
}

/// `{ url, source, title, artist, album }`, sin las claves que son `undefined`.
fn found(
    url: Value,
    source: &str,
    title: Option<&Value>,
    artist: Option<&Value>,
    album: Option<&Value>,
) -> Value {
    let mut m = Map::new();
    m.insert("url".into(), url);
    m.insert("source".into(), json!(source));
    put(&mut m, "title", title);
    put(&mut m, "artist", artist);
    put(&mut m, "album", album);
    Value::Object(m)
}

// ---------------------------------------------------------------- Apple Music

#[derive(Default)]
struct Apple {
    token: Option<String>,
    until: f64,
    retry_at: f64,
    rejected: HashSet<String>,
}

fn apple() -> MutexGuard<'static, Apple> {
    static A: OnceLock<Mutex<Apple>> = OnceLock::new();
    A.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// `Buffer.from(x, 'base64url').toString()`: sin relleno, para en `=`, y los bits que no llegan a
/// un byte se ignoran.
fn base64url_lossy(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// El token de solo lectura que el reproductor web crea para los visitantes anónimos: se lee de
/// su JS, como lo hace el navegador, y se guarda hasta poco antes de que caduque.
async fn apple_token() -> Option<String> {
    let now = js::now_ms();
    {
        let st = apple();
        if let Some(t) = &st.token {
            if now < st.until - 60e3 {
                return Some(t.clone());
            }
        }
        if now < st.retry_at {
            return None;
        }
    }
    match token_from_page(now).await {
        Ok(Some((j, exp))) => {
            let mut st = apple();
            st.token = Some(j.clone());
            st.until = exp;
            return Some(j);
        }
        Ok(None) => {}
        Err(e) => eprintln!("[canvas] token de Apple: {e}"),
    }
    // Apple cambió la página: no se le pregunta en cada canción.
    apple().retry_at = now + HALF_HOUR;
    None
}

async fn token_from_page(now: f64) -> R<Option<(String, f64)>> {
    static SCRIPTS: OnceLock<Regex> = OnceLock::new();
    static JWT: OnceLock<Regex> = OnceLock::new();
    static EXP: OnceLock<Regex> = OnceLock::new();
    let u = urls();
    let html = get(&format!("{}/us/browse", u.apple_web), &[])
        .await?
        .text();
    let mut scripts: Vec<&str> = Vec::new();
    for m in re(&SCRIPTS, r"/assets/index(?:-legacy)?[~-][A-Za-z0-9_-]+\.js").find_iter(&html) {
        if !scripts.contains(&m.as_str()) {
            scripts.push(m.as_str());
        }
    }
    for p in scripts {
        let js_src = get(&format!("{}{p}", u.apple_web), &[]).await?.text();
        let mut jwts: Vec<&str> = Vec::new();
        for m in re(&JWT, r"ey[A-Za-z0-9_-]+\.ey[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+").find_iter(&js_src)
        {
            if !jwts.contains(&m.as_str()) {
                jwts.push(m.as_str());
            }
        }
        let rejected = apple().rejected.clone();
        let exp_re = re(&EXP, &format!(r#""exp"{S}*:{S}*([0-9]+)"#));
        let cands: Vec<(&str, String, String, f64)> = jwts
            .into_iter()
            .filter(|j| !rejected.contains(*j))
            .filter_map(|j| {
                let mut parts = j.split('.');
                let h = base64url_lossy(parts.next().unwrap_or_default());
                let b = base64url_lossy(parts.next().unwrap_or_default());
                let exp = exp_re
                    .captures(&b)
                    .and_then(|c| c[1].parse::<f64>().ok())
                    .unwrap_or(0.0)
                    * 1000.0;
                (exp > now).then_some((j, h, b, exp))
            })
            .collect();
        let pick = cands
            .iter()
            .find(|(_, h, b, _)| h.contains("WebPlayKid") || b.contains("AMPWebPlay"))
            .or(cands.first());
        if let Some((j, _, _, exp)) = pick {
            return Ok(Some(((*j).to_owned(), *exp)));
        }
    }
    Ok(None)
}

/// `appleGet(url, token)`: `None` si el token no vale (y se descarta) o la respuesta no es 2xx.
async fn apple_get(url: &str, token: &str) -> R<Option<Value>> {
    let auth = format!("Bearer {token}");
    let r = get(
        url,
        &[
            ("Authorization", auth.as_str()),
            ("Origin", "https://music.apple.com"),
            ("Referer", "https://music.apple.com/"),
        ],
    )
    .await?;
    if r.status == 401 {
        let mut st = apple();
        st.rejected.insert(token.to_owned());
        if st.token.as_deref() == Some(token) {
            st.token = None;
        }
        return Ok(None);
    }
    if r.ok() {
        json_of(&r).map(Some)
    } else {
        Ok(None)
    }
}

/// `appleScore(a, title, artist, album)`: lo bien que encaja con lo que suena (`None`: otro
/// artista o un recopilatorio).
fn apple_score(a: &Value, title: &str, artist: &str, album: Option<&str>) -> Option<i64> {
    if is_compilation(a.get("name")) || is_compilation(a.get("albumName")) {
        return None;
    }
    if !main_credited(artist, &str_or_empty(a.get("artistName"))) {
        return None;
    }
    let mut s = 10;
    let (wt, ht) = (norm(title), norm_v(a.get("name")));
    s += if ht == wt {
        15
    } else if ht.contains(&wt) || wt.contains(&ht) {
        7
    } else {
        -10
    };
    if let Some(album) = album {
        if a.get("albumName").is_some_and(js::truthy) {
            let (wa, ga) = (norm(album), norm_v(a.get("albumName")));
            s += if ga == wa {
                20
            } else if ga.contains(&wa) || wa.contains(&ga) {
                10
            } else {
                0
            };
        }
    }
    let (title_l, name_l) = (
        title.to_lowercase(),
        js_string(a.get("name")).to_lowercase(),
    );
    for w in [
        "deluxe",
        "expanded",
        "remastered",
        "remix",
        "version",
        "edit",
        "mix",
        "bonus",
    ] {
        let (in_w, in_h) = (title_l.contains(w), name_l.contains(w));
        if in_w && in_h {
            s += 5;
        } else if in_h {
            s -= 3;
        }
    }
    Some(s)
}

/// `new URL(rel, base).href`.
fn resolve(rel: &str, base: &str) -> R<String> {
    url::Url::parse(base)
        .and_then(|b| b.join(rel))
        .map(String::from)
        .map_err(|_| "Invalid URL".to_owned())
}

/// Las líneas de JS (`^…$` con `m`): separadas por `\n`, `\r`, U+2028 o U+2029.
fn js_lines(s: &str) -> impl Iterator<Item = &str> {
    s.split(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// `appleClip(video)`: el clip es HLS, pero cada versión es un MP4 fragmentado cortado por rangos
/// de bytes, y Chromium lo reproduce directamente. Una versión H.264 de hasta 768 px.
async fn apple_clip(video: &Value) -> R<Option<String>> {
    static CODECS: OnceLock<Regex> = OnceLock::new();
    static RES: OnceLock<Regex> = OnceLock::new();
    static MAP: OnceLock<Regex> = OnceLock::new();
    let asset = |k: &str| -> Option<&Value> {
        let v = &video[k];
        [&v["video"], &v["url"]].into_iter().find(|x| js::truthy(x))
    };
    let Some(master) = asset("motionDetailSquare")
        .or_else(|| asset("motionSquareVideo1x1"))
        .or_else(|| asset("motionDetailRaw"))
    else {
        return Ok(None);
    };
    let master = js::to_display(master);
    let text = get(&master, &[]).await?.text();
    // `text.split(/\r?\n/)`.
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    struct Variant {
        size: f64,
        url: String,
    }
    let mut variants: Vec<Variant> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !line.starts_with("#EXT-X-STREAM-INF") {
            continue;
        }
        let codecs = re(&CODECS, r#"CODECS="([^"]+)""#)
            .captures(line)
            .map_or("", |c| c.get(1).map_or("", |m| m.as_str()));
        let size = re(&RES, r"RESOLUTION=([0-9]+)x")
            .captures(line)
            .and_then(|c| c[1].parse::<f64>().ok())
            .unwrap_or(0.0);
        let uri = lines[i + 1..]
            .iter()
            .find(|l| !l.is_empty() && !l.starts_with('#'));
        if let Some(uri) = uri {
            if codecs.contains("avc1") {
                variants.push(Variant {
                    size,
                    url: resolve(uri, &master)?,
                });
            }
        }
    }
    let mut small: Vec<&Variant> = variants.iter().filter(|v| v.size <= 768.0).collect();
    small.sort_by(|a, b| b.size.total_cmp(&a.size));
    let best = match small.first() {
        Some(v) => *v,
        None => {
            let mut all: Vec<&Variant> = variants.iter().collect();
            all.sort_by(|a, b| a.size.total_cmp(&b.size));
            match all.first() {
                Some(v) => *v,
                None => return Ok(None),
            }
        }
    };
    let playlist = get(&best.url, &[]).await?.text();
    // `/^(?!#)(\S+)$/gm`: las líneas enteras sin espacios que no empiezan por «#».
    let mut files: Vec<&str> = Vec::new();
    for l in js_lines(&playlist) {
        if !l.is_empty()
            && !l.starts_with('#')
            && !l.chars().any(js::is_js_space)
            && !files.contains(&l)
        {
            files.push(l);
        }
    }
    let map = re(&MAP, r#"#EXT-X-MAP:URI="([^"]+)""#)
        .captures(&playlist)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str());
    if files.len() != 1 || map.is_some_and(|m| m != files[0]) {
        return Ok(None); // no es el formato de un solo archivo
    }
    resolve(files[0], &best.url).map(Some)
}

async fn apple_search(title: &str, artist: &str, album: Option<&str>) -> R<Option<Value>> {
    static DIGITS: OnceLock<Regex> = OnceLock::new();
    let Some(token) = apple_token().await else {
        return Ok(None);
    };
    let (amp, cc) = (&urls().amp, country());
    let title_l = title.to_lowercase();
    let mut term = if title_l.contains(&artist.to_lowercase()) {
        String::new()
    } else {
        format!("{artist} ")
    } + title;
    if let Some(album) = album {
        if !title_l.contains(&album.to_lowercase()) {
            term = format!("{term} {album}");
        }
    }
    let j = apple_get(
        &format!(
            "{amp}/{cc}/search?term={}&types=songs&limit=10&extend=editorialVideo&include=albums",
            encode_uri_component(&term)
        ),
        &token,
    )
    .await?
    .unwrap_or(Value::Null);
    let data = &j["results"]["songs"]["data"];
    let songs: &[Value] = match data {
        Value::Array(a) => a,
        v if !js::truthy(v) => &[],
        _ => return Err("(intermediate value).map is not a function".into()),
    };
    let mut hits: Vec<(&Value, i64)> = Vec::new();
    for s in songs {
        if s.is_null() {
            return Err("Cannot read properties of null (reading 'attributes')".into());
        }
        let a = &s["attributes"];
        let a_or_empty = if js::truthy(a) { a } else { &Value::Null };
        if let Some(score) = apple_score(a_or_empty, title, artist, album) {
            if score >= 12 {
                hits.push((s, score));
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.1)); // estable, como `sort` de JS
    for (s, _) in hits {
        let a = &s["attributes"];
        let mut video = a["editorialVideo"].clone();
        if !js::truthy(&video) {
            let rel_id = &s["relationships"]["albums"]["data"][0]["id"];
            let id = if js::truthy(rel_id) {
                Some(js::to_display(rel_id))
            } else {
                let url = match &a["url"] {
                    Value::String(u) => u.clone(),
                    v if !js::truthy(v) => String::new(),
                    _ => return Err("(a.url || \"\").split is not a function".into()),
                };
                url.split("/album/")
                    .nth(1)
                    .map(|r| r.split('?').next().unwrap_or_default())
                    .and_then(|r| r.split('/').next_back())
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
            };
            let Some(id) = id.filter(|id| re(&DIGITS, "^[0-9]+$").is_match(id)) else {
                continue;
            };
            let al = apple_get(
                &format!("{amp}/{cc}/albums/{id}?extend=editorialVideo"),
                &token,
            )
            .await?
            .unwrap_or(Value::Null);
            let al = &al["data"][0]["attributes"];
            if !js::truthy(al) || is_compilation(al.get("name")) {
                continue;
            }
            video = al["editorialVideo"].clone();
        }
        if !js::truthy(&video) {
            continue;
        }
        if let Ok(Some(url)) = apple_clip(&video).await {
            return Ok(Some(found(
                json!(url),
                "Apple Music",
                a.get("name"),
                a.get("artistName"),
                a.get("albumName"),
            )));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- Tidal

/// Portadas de vídeo cuadradas de mucho de lo que no tiene Apple, con el token público de Tidal.
async fn tidal_search(title: &str, artist: &str, album: Option<&str>) -> R<Option<Value>> {
    let q = match album {
        Some(al) => format!("{al} {artist} {title}"),
        None => format!("{artist} {title}"),
    };
    let r = get(
        &format!(
            "{}/v1/search?query={}&limit=10&types=TRACKS&countryCode={}",
            urls().tidal,
            encode_uri_component(&q),
            country().to_uppercase()
        ),
        &[("X-Tidal-Token", "vNVdglQOjFJJGG2U")],
    )
    .await?;
    if !r.ok() {
        return Ok(None);
    }
    let j = json_of(&r)?;
    let items = &j["tracks"]["items"];
    let items: &[Value] = match items {
        Value::Array(a) => a,
        // Recorrer una cadena da caracteres sueltos: ninguno tiene `title` ni `artists`.
        Value::String(_) => return Ok(None),
        v if !js::truthy(v) => &[],
        _ => return Err("items is not iterable".into()),
    };
    let want = norm(title);
    for t in items {
        if t.is_null() {
            return Err("Cannot read properties of null (reading 'title')".into());
        }
        if norm_v(t.get("title")) != want {
            continue;
        }
        let artists: &[Value] = match &t["artists"] {
            Value::Array(a) => a,
            v if !js::truthy(v) => &[],
            _ => return Err("(t.artists || []).map is not a function".into()),
        };
        let mut names = Vec::with_capacity(artists.len());
        for a in artists {
            if a.is_null() {
                return Err("Cannot read properties of null (reading 'name')".into());
            }
            // `names.join(', ')`: `undefined` y `null` quedan vacíos.
            names.push(match a.get("name") {
                None | Some(Value::Null) => String::new(),
                Some(n) => js::to_display(n),
            });
        }
        let joined = names.join(", ");
        if !main_credited(artist, &joined) {
            continue;
        }
        let album_v = t.get("album");
        let cover = str_or_empty(album_v.and_then(|a| a.get("videoCover")));
        let parts: Vec<&str> = cover.split('-').collect();
        if parts.len() != 5 {
            continue;
        }
        return Ok(Some(found(
            json!(format!(
                "https://resources.tidal.com/videos/{}/640x640.mp4",
                parts.join("/")
            )),
            "Tidal",
            t.get("title"),
            Some(&json!(joined)),
            album_v.and_then(|a| a.get("title")),
        )));
    }
    Ok(None)
}

// ---------------------------------------------------------------- community index

struct Community {
    items: Value,
    at: f64,
}

fn community() -> MutexGuard<'static, Community> {
    static C: OnceLock<Mutex<Community>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(Community {
            items: json!([]),
            at: 0.0,
        })
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

/// `x.length` como valor de verdad.
fn has_length(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.is_empty(),
        Value::String(s) => !s.is_empty(),
        Value::Object(m) => m.get("length").is_some_and(js::truthy),
        _ => false,
    }
}

/// Una lista hecha a mano (la única que llega al catálogo antiguo), renovada cada media hora.
async fn community_search(
    ctx: &Ctx,
    title: &str,
    artist: &str,
    album: Option<&str>,
) -> R<Option<Value>> {
    let stale = {
        let c = community();
        !has_length(&c.items) || js::now_ms() - c.at > HALF_HOUR
    };
    if stale {
        community().at = js::now_ms();
        if let Ok(r) = get(&urls().community, &[]).await {
            if let Ok(j) = json_of(&r) {
                if has_length(&j["items"]) {
                    community().items = j["items"].clone();
                }
            }
        }
    }
    let items = community().items.clone();
    let Value::Array(items) = items else {
        return Err("community.items.find is not a function".into());
    };
    let (wt, wa, wal) = (norm(title), norm(artist), norm(album.unwrap_or_default()));
    let mut hit = None;
    for e in &items {
        if e.is_null() {
            return Err("Cannot read properties of null (reading 'song')".into());
        }
        let (s, a, al) = (
            norm_v(e.get("song")),
            norm_v(e.get("artist")),
            norm_v(e.get("album")),
        );
        if !s.is_empty()
            && !a.is_empty()
            && (wt.contains(&s) || s.contains(&wt))
            && (wa.contains(&a) || a.contains(&wa))
            && (al.is_empty() || wal.is_empty() || al == wal)
        {
            hit = Some(e);
            break;
        }
    }
    Ok(hit.and_then(|h| {
        let url = h.get("url").filter(|u| js::truthy(u))?;
        Some(found(
            url.clone(),
            &ctx.tr("comunidad"),
            h.get("song"),
            h.get("artist"),
            h.get("album"),
        ))
    }))
}

// ---------------------------------------------------------------- lookup

/// La clave de la caché: un `Map` de JS (`5` y `"5"` son distintas; un objeto nunca se repite).
#[derive(PartialEq)]
enum Key {
    Str(String),
    Num(u64),
    Bool(bool),
    Unique,
}

fn key_of(t: &Value) -> Key {
    match t.get("id") {
        Some(id) if js::truthy(id) => match id {
            Value::String(s) => Key::Str(s.clone()),
            // SameValueZero: 5 y 5.0 son la misma clave (y -0 es 0, aunque no es verdadero).
            Value::Number(n) => Key::Num(n.as_f64().unwrap_or(f64::NAN).to_bits()),
            Value::Bool(b) => Key::Bool(*b),
            _ => Key::Unique,
        },
        _ => Key::Str(format!(
            "{}|{}",
            js_string(t.get("title")),
            js_string(t.get("artist"))
        )),
    }
}

/// Las últimas 100 canciones (`null`: se sabe que no tiene).
fn cache() -> MutexGuard<'static, Vec<(Key, Value)>> {
    static C: OnceLock<Mutex<Vec<(Key, Value)>>> = OnceLock::new();
    C.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn cached(key: &Key) -> Option<Value> {
    if *key == Key::Unique {
        return None;
    }
    cache()
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

/// `canvasFor(t)`: la portada animada de una canción (`{ url, source, … }`) o `null`. Nunca falla.
/// Las búsquedas van de una en una (saltar canciones en la cola lanza una por canción) y se
/// recuerdan, también las que no encuentran nada.
pub async fn canvas_for(ctx: &Ctx, t: &Value) -> Value {
    static QUEUE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let key = key_of(t);
    if let Some(v) = cached(&key) {
        return v;
    }
    let _turn = QUEUE.get_or_init(Default::default).lock().await;
    if let Some(v) = cached(&key) {
        return v;
    }
    let title = clean(t.get("title"));
    let artist = clean(t.get("artist"));
    let album = t
        .get("album")
        .filter(|a| js::truthy(a))
        .map(|a| clean(Some(a)))
        .filter(|a| !a.is_empty());
    let album = album.as_deref();
    let mut hit = None;
    if !title.is_empty() && !artist.is_empty() {
        for name in ["Apple", "Tidal", "comunidad"] {
            let r = match name {
                "Apple" => apple_search(&title, &artist, album).await,
                "Tidal" => tidal_search(&title, &artist, album).await,
                _ => community_search(ctx, &title, &artist, album).await,
            };
            match r {
                Ok(Some(v)) => {
                    hit = Some(v);
                    break;
                }
                Ok(None) => {}
                Err(e) => eprintln!("[canvas] {name} {e}"),
            }
        }
    }
    match &hit {
        Some(v) => eprintln!(
            "[canvas] {artist} — {title}: portada animada de {}",
            js::to_display(&v["source"])
        ),
        None => eprintln!("[canvas] {artist} — {title}: sin portada animada"),
    }
    let v = hit.unwrap_or(Value::Null);
    let mut c = cache();
    c.push((key, v.clone()));
    if c.len() > 100 {
        c.remove(0);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que dan las funciones de `src/canvas.js` (`fixtures/canvas-text.mjs`).
    #[test]
    fn text_like_js() {
        let j: Value =
            serde_json::from_str(include_str!("../../app-cases/fixtures/canvas-text.json"))
                .unwrap_or(Value::Null);
        let strings: Vec<String> = j["strings"]
            .as_array()
            .map(|a| a.iter().map(js::to_display).collect())
            .unwrap_or_default();
        assert_eq!(strings.len(), 71);
        let mut credited = String::new();
        for (i, s) in strings.iter().enumerate() {
            let v = json!(s);
            assert_eq!(json!(norm(s)), j["norm"][i], "norm({s:?})");
            assert_eq!(
                json!(split_artists(s)),
                j["split"][i],
                "splitArtists({s:?})"
            );
            assert_eq!(json!(clean(Some(&v))), j["clean"][i], "clean({s:?})");
            assert_eq!(
                json!(is_compilation(Some(&v))),
                j["compilation"][i],
                "isCompilation({s:?})"
            );
            for g in strings.iter().take(40) {
                credited.push(if main_credited(s, g) { '1' } else { '0' });
            }
        }
        assert_eq!(json!(credited), j["credited"]);
    }

    #[test]
    fn base64url_like_buffer() {
        assert_eq!(base64url_lossy("eyJhIjoxfQ"), r#"{"a":1}"#);
        // Como Node: los bits que sobran forman bytes mientras lleguen a 8, y `=` corta.
        assert_eq!(base64url_lossy("eyJhIjoxfQA"), "{\"a\":1}\0");
        assert_eq!(base64url_lossy("eyJhIjoxfQAB"), "{\"a\":1}\0\u{1}");
        assert_eq!(base64url_lossy("eyJhIjoxfQ=x"), r#"{"a":1}"#);
        assert_eq!(base64url_lossy("w7E"), "ñ");
        assert_eq!(base64url_lossy("_-8"), "\u{FFFD}\u{FFFD}");
    }

    #[test]
    fn values_like_js() {
        assert_eq!(clean(None), "");
        assert_eq!(clean(Some(&json!(42))), "42");
        assert_eq!(clean(Some(&json!("(Official Video)"))), "(Official Video)");
        assert_eq!(js_string(None), "undefined");
        assert_eq!(str_or_empty(Some(&json!(0))), "");
        assert!(key_of(&json!({ "id": 5 })) == key_of(&json!({ "id": 5.0 })));
        assert!(key_of(&json!({ "id": 5 })) != key_of(&json!({ "id": "5" })));
        assert!(key_of(&json!(null)) == Key::Str("undefined|undefined".into()));
        assert!(
            key_of(&json!({ "id": "", "title": 1, "artist": null })) == Key::Str("1|null".into())
        );
        assert!(key_of(&json!({ "id": {} })) == Key::Unique);
    }

    #[test]
    fn scores_like_js() {
        let a = json!({ "name": "Luz de Neón (Remix)", "artistName": "Ana Sol & Beto", "albumName": "Noches" });
        assert_eq!(
            apple_score(&a, "Luz de Neón", "Ana Sol, Beto", Some("Noches")),
            Some(31)
        );
        let a = json!({ "name": "Luz de Neón", "artistName": "Ana Sol", "albumName": "Noches (Deluxe)" });
        assert_eq!(
            apple_score(&a, "Luz de Neón", "Ana Sol, Beto", Some("Noches")),
            Some(35)
        );
        let a = json!({ "artistName": "Mar Alta" });
        assert_eq!(apple_score(&a, "Marea", "Mar Alta", Some("Olas")), Some(17));
        let a = json!({ "name": "x", "artistName": "Ana", "albumName": "Today's Hits" });
        assert_eq!(apple_score(&a, "x", "Ana", None), None);
        assert_eq!(apple_score(&Value::Null, "x", "Ana", None), None);
    }

    #[test]
    fn lines_like_js() {
        let l: Vec<&str> = js_lines("a\r\nb\u{2028}c").collect();
        assert_eq!(l, ["a", "", "b", "c"]);
        assert_eq!(
            resolve("../c/x.mp4?t=1", "http://h/a/b/v.m3u8?x=1").ok(),
            Some("http://h/a/c/x.mp4?t=1".to_owned())
        );
        assert!(resolve("x", "no es url").is_err());
    }
}
