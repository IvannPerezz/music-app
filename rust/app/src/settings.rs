//! Port de `src/settings.js`: ajustes persistentes en `<userData>/settings.json`, en el mismo
//! formato, para que Electron y Tauri compartan el archivo (ADR-009, ADR-018).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::js;

/// `LYRICS_PROVIDERS`, en el mismo orden.
const LYRICS_PROVIDERS_JSON: &str = r#"[
  { "id": "binilyrics", "label": "BiniLyrics", "detail": "Letras de Apple Music, palabra a palabra", "word": true },
  { "id": "spicy", "label": "Spicy Lyrics", "detail": "Necesita una clave tuya y la sesión de Spotify", "word": true },
  { "id": "lyricsplus", "label": "LyricsPlus", "detail": "Sílaba a sílaba, en espejos comunitarios", "word": true },
  { "id": "betterlyrics", "label": "BetterLyrics", "detail": "Tiempos de Apple Music, palabra a palabra", "word": true },
  { "id": "simpmusic", "label": "SimpMusic", "detail": "Emparejada con el vídeo exacto", "word": true },
  { "id": "unison", "label": "Unison", "detail": "Aportadas por la comunidad", "word": true },
  { "id": "netease", "label": "NetEase", "detail": "Palabra a palabra; algunas vienen censuradas", "word": true },
  { "id": "betterlyrics_qq", "label": "BetterLyrics Portato", "detail": "Karaoke de QQ Music", "word": true },
  { "id": "musixmatch", "label": "Musixmatch", "detail": "El catálogo con licencia de Spotify (necesita la sesión de Spotify)", "word": false },
  { "id": "lrclib", "label": "LRCLIB", "detail": "Por líneas, siempre disponible", "word": false },
  { "id": "kugou", "label": "KuGou", "detail": "Por líneas, fuerte fuera del catálogo inglés", "word": false },
  { "id": "youtube", "label": "YouTube Music", "detail": "Texto sin sincronizar de la pestaña Letra", "word": false }
]"#;

/// `SIDEBAR_DEFAULT`.
const SIDEBAR_DEFAULT_JSON: &str = r#"[
  { "id": "search", "on": true }, { "id": "home", "on": true }, { "id": "library", "on": true },
  { "id": "lib:local", "on": true }, { "id": "lib:playlists", "on": true }, { "id": "lib:likes", "on": false }, { "id": "lib:downloads", "on": true },
  { "id": "lib:network", "on": false }, { "id": "lib:history", "on": false }, { "id": "lib:account", "on": false },
  { "id": "nowplaying", "on": false }, { "id": "queue", "on": false }
]"#;

/// `DEFAULTS`, en el mismo orden de claves. `sidebar` y `lyricsOrder` se rellenan en `defaults()`.
const DEFAULTS_JSON: &str = r##"{
  "sidebar": null,
  "sidebarMode": "fixed",
  "sidebarOpen": true,
  "localInfo": { "format": true, "bitrate": true, "sampleRate": true, "bitDepth": true, "channels": false, "size": true, "year": false, "genre": false, "album": true, "path": false },
  "streamQuality": "max",
  "downloadQuality": "max",
  "downloadFormat": "opus",
  "downloadDir": "",
  "crossfade": 4,
  "gapless": true,
  "automix": true,
  "automixBars": 16,
  "normalize": true,
  "skipSilence": false,
  "speed": 1,
  "eqEnabled": true,
  "eqPreset": "rock",
  "eqBands": [4, 3, 2, 0, -1, -1, 1, 3, 4, 4],
  "preamp": 0,
  "lyricsOrder": null,
  "lyricsDisabled": [],
  "lyricsWordSync": true,
  "lyricsFontSize": 30,
  "lyricsOffsetMs": 0,
  "updateCheck": true,
  "updateAuto": true,
  "updateSkip": "",
  "spicyLyricsKey": "",
  "lyricsGlow": 200, "lyricsWave": 100, "lyricsBlur": 100, "lyricsSmooth": 150,
  "lyricsGlowSpread": 100, "lyricsFillSoft": 100, "lyricsLift": 100, "lyricsUnsung": 30, "lyricsOtherSize": 97,
  "lyricsDistFade": 0, "lyricsCascade": 100, "lyricsSpacing": 100, "lyricsBgSize": 62, "lyricsBgBright": 80,
  "autoplayRadio": true,
  "resumeOnStart": true,
  "trackCols": { "num": false, "thumb": true, "artists": true, "album": true, "duration": true },
  "playlistOrder": [],
  "hiddenPlaylists": [{ "id": "VLSE", "title": "Episodios para más tarde" }, { "id": "LM", "title": "Me gusta" }],
  "windowButtons": "mac",
  "closeToTray": false,
  "discordRpc": true,
  "listenbrainzToken": "",
  "lastfmApiKey": "",
  "lastfmSecret": "",
  "lastfmSession": "",
  "lastfmUser": "",
  "scrobblePercent": 50,
  "sourceJioSaavn": true,
  "localFolders": [],
  "localWatch": true,
  "theme": "default",
  "customThemes": [],
  "npLyricsHidden": false,
  "homeHidden": ["forgotten"],
  "performanceMode": false,
  "hardwareAcceleration": true,
  "dedicatedGpu": true,
  "animatedCovers": true,
  "ambient": true,
  "ambientMode": "cover",
  "ambientIntensity": 55,
  "ambientBlur": 110,
  "ambientSpeed": 75,
  "ambientSize": 100,
  "ambientSaturation": 125,
  "micaSidebar": true,
  "micaQueue": true,
  "micaPlayer": true,
  "micaLyrics": true,
  "visualizer": false,
  "visPreset": "martin - ghost city",
  "visAuto": "song",
  "visFavorites": [
    "Geiss - Color Pox (Acid Impression Mix) (color saturation remix)", "$$$ Royal - Mashup (307)", "Zylot - Star Ornament",
    "suksma - heretical crosscut playpen", "flexi - jelly fish mandala",
    "flexi - patternton, district of media, capitol of the united abstractions of fractopia", "martin - reflections on black tiles",
    "Flexi - alien fader", "martin - gate to moria", "martin - extreme heat"
  ],
  "appleEmoji": true,
  "buttonStyle": "flat",
  "uiFont": "sf",
  "circleMode": false,
  "circleGain": 0.2,
  "circleSize": 1,
  "circlePulse": 1,
  "circleParticles": true,
  "circleShake": true,
  "circleColor": "cover",
  "circleBg": "cover",
  "visUseFavs": false,
  "fsButtons": { "queue": true, "eq": true, "more": true, "lyricsSource": true, "lyricsToggle": true, "like": true, "shuffle": true, "repeat": true, "vis": true, "circle": true },
  "micaTint": 30,
  "micaBlur": 30,
  "micaSaturation": 190,
  "dynamicAccent": true,
  "accentMode": null,
  "customAccent": "#940825",
  "uiLanguage": "es",
  "language": "es",
  "region": "ES"
}"##;

fn parse_const(src: &str) -> Value {
    // INFALLIBLE: constantes de este archivo, comprobadas por `constants_parse`.
    serde_json::from_str(src).unwrap_or(Value::Null)
}

pub fn lyrics_providers() -> &'static Value {
    static V: OnceLock<Value> = OnceLock::new();
    V.get_or_init(|| parse_const(LYRICS_PROVIDERS_JSON))
}

fn sidebar_default() -> &'static Value {
    static V: OnceLock<Value> = OnceLock::new();
    V.get_or_init(|| parse_const(SIDEBAR_DEFAULT_JSON))
}

fn provider_ids() -> Vec<Value> {
    lyrics_providers()
        .as_array()
        .map(|a| a.iter().map(|p| p["id"].clone()).collect())
        .unwrap_or_default()
}

/// `DEFAULTS`.
pub fn defaults() -> &'static Map<String, Value> {
    static V: OnceLock<Map<String, Value>> = OnceLock::new();
    V.get_or_init(|| {
        let mut m = match parse_const(DEFAULTS_JSON) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        m.insert("sidebar".into(), sidebar_default().clone());
        m.insert("lyricsOrder".into(), Value::Array(provider_ids()));
        m
    })
}

pub struct Settings {
    file: PathBuf,
    data: Map<String, Value>,
}

impl Settings {
    /// `load(userData)`. Cualquier fallo (archivo que falta, JSON roto, o un valor que hace
    /// lanzar al original) deja los valores por defecto, como el `catch` del original.
    pub fn load(user_data: &Path) -> Self {
        let file = user_data.join("settings.json");
        let data = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|saved| merge_saved(&saved))
            .unwrap_or_else(|| defaults().clone());
        Self { file, data }
    }

    /// `get()`: una copia de todos los ajustes.
    pub fn all(&self) -> Value {
        Value::Object(self.data.clone())
    }

    /// `get(k)`. `Null` si no existe (en JS, `undefined`).
    pub fn get(&self, k: &str) -> Value {
        self.data.get(k).cloned().unwrap_or(Value::Null)
    }

    /// `set(patch)`: mezcla, guarda (`.tmp` y renombrar) y devuelve todo.
    pub fn set(&mut self, patch: &Value) -> Value {
        js::spread_into(&mut self.data, patch);
        if let Err(e) = self.save() {
            eprintln!("[settings] save failed {e}");
        }
        self.all()
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = PathBuf::from(format!("{}.tmp", self.file.display()));
        // `JSON.stringify(data, null, 2)`.
        let text = serde_json::to_string_pretty(&Value::Object(self.data.clone()))
            .map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.file)
    }
}

/// El cuerpo del `try` de `load`. `None` donde el original lanza (y acaba en `DEFAULTS`).
fn merge_saved(saved: &Value) -> Option<Map<String, Value>> {
    // `saved.localInfo` lanza con `null`.
    if saved.is_null() {
        return None;
    }
    let mut data = defaults().clone();
    js::spread_into(&mut data, saved);
    let mut local_info = match &defaults()["localInfo"] {
        Value::Object(m) => m.clone(),
        _ => Map::new(),
    };
    let saved_li = saved
        .get("localInfo")
        .filter(|v| js::truthy(v))
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    js::spread_into(&mut local_info, &saved_li);
    data.insert("localInfo".into(), Value::Object(local_info));
    data.shift_remove("uiStyle");

    // Proveedores de letra nuevos entran en su sitio; los que ya no existen se quitan.
    // (Con un `lyricsOrder` que no es array, `splice`/`filter` lanzan.)
    let ids = provider_ids();
    let mut order = match data.get("lyricsOrder") {
        Some(Value::Array(a)) => a.clone(),
        _ => return None,
    };
    let known: Vec<Value> = order.clone();
    for (i, id) in ids.iter().enumerate() {
        if !known.contains(id) {
            let at = i.min(order.len());
            order.insert(at, id.clone());
        }
    }
    order.retain(|id| ids.contains(id));
    data.insert("lyricsOrder".into(), Value::Array(order));

    // Barra lateral: solo entradas conocidas, y las que falten al final.
    let default_sidebar = sidebar_default().as_array().cloned().unwrap_or_default();
    let known_ids: Vec<&Value> = default_sidebar.iter().map(|x| &x["id"]).collect();
    let mut sidebar = Vec::new();
    if let Some(Value::Array(a)) = data.get("sidebar") {
        for x in a {
            // `x.id` lanza con `null` (y `undefined` no llega en JSON).
            if x.is_null() {
                return None;
            }
            if let Some(id) = x.get("id") {
                if known_ids.contains(&id) {
                    sidebar.push(x.clone());
                }
            }
        }
    }
    for d in &default_sidebar {
        if !sidebar.iter().any(|x| x.get("id") == d.get("id")) {
            sidebar.push(d.clone());
        }
    }
    data.insert("sidebar".into(), Value::Array(sidebar));
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn load_from(text: Option<&str>) -> Settings {
        let dir = std::env::temp_dir().join(format!(
            "bitchord-settings-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        if let Some(t) = text {
            let _ = std::fs::write(dir.join("settings.json"), t);
        }
        let s = Settings::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        s
    }

    #[test]
    fn constants_parse() {
        assert_eq!(lyrics_providers().as_array().map(Vec::len), Some(12));
        assert_eq!(sidebar_default().as_array().map(Vec::len), Some(12));
        // 104 claves, como `DEFAULTS` (tests/check_settings_constants.mjs compara valor a valor).
        assert_eq!(defaults().len(), 104);
        assert_eq!(
            defaults().keys().next().map(String::as_str),
            Some("sidebar")
        );
        assert_eq!(defaults()["lyricsOrder"][11], json!("youtube"));
    }

    #[test]
    fn load_fallbacks() {
        assert_eq!(load_from(None).all(), Value::Object(defaults().clone()));
        assert_eq!(
            load_from(Some("{roto")).all(),
            Value::Object(defaults().clone())
        );
        assert_eq!(
            load_from(Some("null")).all(),
            Value::Object(defaults().clone())
        );
        assert_eq!(
            load_from(Some(r#"{"lyricsOrder": "x"}"#)).all(),
            Value::Object(defaults().clone())
        );
        assert_eq!(
            load_from(Some(r#"{"sidebar": [null]}"#)).all(),
            Value::Object(defaults().clone())
        );
    }

    #[test]
    fn load_merges_like_js() {
        let s = load_from(Some(
            r#"{"uiStyle": "glass", "windowBounds": {"width": 1}, "localInfo": {"path": true},
               "lyricsOrder": ["lrclib", "gone", "spicy"],
               "sidebar": [{"id": "queue", "on": true}, {"id": "nope"}, 5, {"id": "home", "on": false}]}"#,
        ));
        let all = s.all();
        assert!(all.get("uiStyle").is_none());
        assert_eq!(all["windowBounds"], json!({ "width": 1 }));
        assert_eq!(all["localInfo"]["path"], json!(true));
        assert_eq!(all["localInfo"]["format"], json!(true));
        let order: Vec<&str> = all["lyricsOrder"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        // JS: [lrclib, gone, spicy] → inserta binilyrics en 0, lyricsplus en 2… y quita «gone».
        assert_eq!(order.len(), 12);
        assert_eq!(
            &order[..4],
            ["binilyrics", "lrclib", "lyricsplus", "betterlyrics"]
        );
        let side: Vec<&str> = all["sidebar"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x["id"].as_str())
            .collect();
        assert_eq!(&side[..2], ["queue", "home"]);
        assert_eq!(side.len(), 12);
        // Las claves nuevas del archivo van detrás de las de DEFAULTS.
        let keys: Vec<&String> = all
            .as_object()
            .map(|m| m.keys().collect())
            .unwrap_or_default();
        assert_eq!(keys.last().map(|k| k.as_str()), Some("windowBounds"));
    }
}
