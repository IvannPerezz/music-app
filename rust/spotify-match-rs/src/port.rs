//! The Rust port of `src/spotify-match.js`: how well a YouTube Music result matches a Spotify song.
//!
//! The values arrive as JS values (any JSON, with the bridge's `$undefined`, `$num` and `$utf16`
//! markers), so `String(x)`, truthiness and property reads follow JS. `matchTrack` stays in the
//! original (it takes the search function); `rust/app` calls `score_of` from its own version.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::js;

/// The patterns of `src/spotify-match.js`, as JS reads them: `\s` is Unicode `White_Space`
/// without U+0085 plus U+FEFF (`is_js_space` is the same set), `.` stops at line terminators,
/// `\b` and `/i` without `u` are ASCII only (`ſ` is not `s`, the Kelvin sign is not `k`).
/// In order: marks, `(… remaster …)`, `- … live`, `feat …`, the artist separators, `unwanted`.
fn patterns() -> &'static [Regex; 6] {
    static P: OnceLock<[Regex; 6]> = OnceLock::new();
    P.get_or_init(|| {
        let (s, dot) = (r"[[\s\x{FEFF}]--\x{85}]", r"[^\n\r\x{2028}\x{2029}]");
        let words = r"(remaster|version|versión|live|en vivo|edit|mix|feat|ft\.?|with)";
        [
            r"\p{M}".to_owned(),
            format!(r"{s}*[\(\[][^\)\]]*{words}[^\)\]]*[\)\]]"),
            format!(r"{s}+-{s}+{dot}*(remaster|version|live|edit|mix){dot}*\z"),
            format!(r"(?-u:\b)(feat|ft)\.?{s}{dot}*\z"),
            r"(?i-u:,|&| x | y )".to_owned(),
            r"(?i-u:live|en vivo|karaoke|instrumental|remix|sped up|slowed|cover)".to_owned(),
        ]
        // INFALLIBLE: fixed patterns, all compiled by the tests.
        .map(|p| Regex::new(&p).unwrap_or_else(|e| unreachable!("{e}")))
    })
}

fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// A bridge marker (`undefined`, NaN/-0/Infinity, a string with lone surrogates) as plain JSON.
fn unmark(v: &Value) -> Option<Value> {
    if js::is_undefined(v) {
        return Some(Value::Null);
    }
    let num = js::as_number(v).map(|n| Value::from(if n.is_nan() { 0.0 } else { n }));
    num.or_else(|| js::string_units(v).map(|u| Value::String(String::from_utf16_lossy(&u))))
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) => true,
        Value::Object(_) => unmark(v).is_none_or(|u| truthy(&u)),
    }
}

/// `String(v)`; `Array.prototype.join` leaves `null` and `undefined` elements empty.
fn to_string(v: &Value) -> String {
    let join = |x: &Value| (!x.is_null() && !js::is_undefined(x)).then(|| to_string(x));
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|x| join(x).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(","),
        _ if js::is_undefined(v) => "undefined".into(),
        _ => match (js::as_number(v), js::string_units(v)) {
            (Some(n), _) => js::number_to_string(n),
            (_, Some(u)) => String::from_utf16_lossy(&u),
            _ => "[object Object]".into(),
        },
    }
}

/// `String(s || '')`.
fn str_or_empty(v: &Value) -> String {
    if truthy(v) {
        to_string(v)
    } else {
        String::new()
    }
}

/// `v.key`: `Ok(None)` for `undefined`; reading a property of `null` or `undefined` throws.
fn read<'a>(v: &'a Value, key: &str) -> Result<Option<&'a Value>, String> {
    let what = if v.is_null() { "null" } else { "undefined" };
    if v.is_null() || js::is_undefined(v) {
        return Err(format!(
            "TypeError: Cannot read properties of {what} (reading '{key}')"
        ));
    }
    Ok(v.as_object()
        .and_then(|o| o.get(key))
        .filter(|x| !js::is_undefined(x)))
}

/// `norm(s)`: lower case, no accents, no version/featuring packaging, only letters and digits.
fn norm_str(s: &str) -> String {
    let [marks, paren, dash, feat, _, _] = patterns();
    let nfd: String = s.to_lowercase().nfd().collect();
    let s = marks.replace_all(&nfd, "");
    let s = paren.replace_all(&s, " ");
    let s = dash.replace_all(&s, " ");
    let s = feat.replace_all(&s, " ").replace('&', " and ");
    // `[^a-z0-9]+` → one space, then `trim()` (no ASCII upper case is left after `toLowerCase`).
    let words = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

fn similarity_of(a: &Value, b: &Value) -> f64 {
    similarity_str(&norm_str(&str_or_empty(a)), &norm_str(&str_or_empty(b)))
}

fn similarity_str<'a>(a: &'a str, b: &'a str) -> f64 {
    let set = |s: &'a str| s.split(' ').collect::<HashSet<_>>();
    match (a, b) {
        _ if a.is_empty() || b.is_empty() => 0.0,
        _ if a == b => 1.0,
        _ if a.starts_with(b) || b.starts_with(a) => 0.9,
        _ => {
            let (set_a, set_b) = (set(a), set(b));
            let inter = set_a.intersection(&set_b).count();
            (2 * inter) as f64 / (set_a.len() + set_b.len()) as f64
        }
    }
}

fn artist_score_of(spotify_artist: &Value, yt_artists: &Value) -> Result<f64, String> {
    let Value::String(artist) = spotify_artist else {
        read(spotify_artist, "split")?;
        return Err("TypeError: spotifyArtist.split is not a function".into());
    };
    let pieces = patterns()[4]
        .split(artist)
        .map(|w| w.trim_matches(is_js_space));
    let wanted: Vec<String> = pieces.filter(|w| !w.is_empty()).map(norm_str).collect();
    let Value::Array(items) = yt_artists else {
        read(yt_artists, "map")?;
        return Err("TypeError: ytArtists.map is not a function".into());
    };
    let name = |a| read(a, "name").map(|n| norm_str(&n.map(str_or_empty).unwrap_or_default()));
    let names = items.iter().map(name).collect::<Result<Vec<_>, _>>()?;
    let pairs = wanted
        .iter()
        .flat_map(|w| names.iter().map(move |n| similarity_str(w, n)));
    Ok(pairs.fold(0.0, f64::max))
}

/// `/(live|en vivo|karaoke|instrumental|remix|sped up|slowed|cover)/i.test(v)`.
fn unwanted(v: Option<&Value>) -> bool {
    patterns()[5].is_match(&v.map_or_else(|| "undefined".to_owned(), to_string))
}

/// Port of `norm` (`src/spotify-match.js:5`).
pub fn norm(s: serde_json::Value) -> Result<serde_json::Value, String> {
    Ok(Value::String(norm_str(&str_or_empty(&s))))
}

/// Port of `similarity` (`src/spotify-match.js:13`).
pub fn similarity(a: serde_json::Value, b: serde_json::Value) -> Result<serde_json::Value, String> {
    Ok(js::number(similarity_of(&a, &b)))
}

/// Port of `artistScore` (`src/spotify-match.js:23`).
pub fn artist_score(
    spotify_artist: serde_json::Value,
    yt_artists: serde_json::Value,
) -> Result<serde_json::Value, String> {
    artist_score_of(&spotify_artist, &yt_artists).map(js::number)
}

/// Port of `score` (`src/spotify-match.js:32`): 0 to 1.
pub fn score(src: serde_json::Value, cand: serde_json::Value) -> Result<serde_json::Value, String> {
    score_of(&src, &cand).map(js::number)
}

/// `score(src, cand)` on plain values, for `rust/app`.
pub fn score_of(src: &Value, cand: &Value) -> Result<f64, String> {
    let undef = js::undefined();
    let (src_title, cand_title) = (read(src, "title")?, read(cand, "title")?);
    let t = similarity_of(src_title.unwrap_or(&undef), cand_title.unwrap_or(&undef));
    let artists = read(cand, "artists")?.filter(|a| truthy(a)).cloned();
    let src_artist = read(src, "artist")?.unwrap_or(&undef);
    let a = artist_score_of(src_artist, &artists.unwrap_or(Value::Array(Vec::new())))?;
    let src_album = read(src, "album")?.filter(|x| truthy(x));
    let cand_album = read(cand, "album")?.filter(|al| !al.is_null());
    let name = cand_album.map(|al| read(al, "name")).transpose()?.flatten();
    let al = match (src_album, name.filter(|x| truthy(x))) {
        (Some(sa), Some(cn)) => similarity_of(sa, cn),
        _ => 0.5,
    };
    let mut s = t * 0.55 + a * 0.35 + al * 0.1;
    // Live/remix/karaoke versions that the Spotify title didn't ask for are worse matches.
    if unwanted(cand_title) && !unwanted(src_title) {
        s -= 0.2;
    }
    Ok(s.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn like_js() {
        for (s, want) in [
            ("Midnight Drive - 2011 Remaster", "midnight drive"),
            ("Golden Hour (feat. Kacey)", "golden hour"),
            ("Hello ft. Adele", "hello"),
            ("Rock & Roll", "rock and roll"),
            ("İstanbul", "istanbul"),
            ("  ", ""),
        ] {
            assert_eq!(norm_str(s), want, "norm({s:?})");
        }
        assert_eq!(str_or_empty(&json!({ "a": 1 })), "[object Object]");
        assert_eq!(str_or_empty(&json!(["a", null, 1])), "a,,1");
        assert_eq!(str_or_empty(&js::undefined()), "");
        assert_eq!(similarity_str("a b", "a c"), 0.5);
        assert!(!unwanted(None));
        assert!(unwanted(Some(&json!("SPED UP"))));
        assert!(!unwanted(Some(&json!("ſlowed"))));
        assert!(is_js_space('\u{feff}') && !is_js_space('\u{85}'));
        assert!(artist_score_of(&Value::Null, &json!([])).is_err_and(|e| e.contains("null")));
        assert!(artist_score_of(&json!("a"), &json!({})).is_err_and(|e| e.contains("map")));
        let src = json!({ "title": "x", "artist": "a" });
        assert!(score_of(&src, &json!({ "title": "x", "artists": [null] })).is_err());
        let ok = score_of(&src, &json!({ "title": "x", "artists": [{ "name": "A" }] }));
        assert!(ok.is_ok_and(|s| (s - 0.95).abs() < 1e-12));
    }
}
