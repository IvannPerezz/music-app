//! Port de `src/playlists.js`: portadas propias de las playlists de YouTube Music (solo en este
//! PC), en `<userData>/playlist-covers/` con el índice `yt-playlist-covers.json`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::js;

pub struct Playlists {
    cover_dir: PathBuf,
    file: PathBuf,
    covers: Mutex<Option<Map<String, Value>>>,
}

/// `bare(id)`: sin el «VL» que YouTube pone a veces delante.
fn bare(id: &str) -> String {
    id.strip_prefix("VL").unwrap_or(id).to_owned()
}

/// `ytKey(id)`.
fn yt_key(id: &str) -> String {
    let b: String = bare(id)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    format!("yt-{b}")
}

impl Playlists {
    pub fn new(user_data: &Path) -> Self {
        Self {
            cover_dir: user_data.join("playlist-covers"),
            file: user_data.join("yt-playlist-covers.json"),
            covers: Mutex::new(None),
        }
    }

    /// `coverPath(id)`.
    pub fn cover_path(&self, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        self.cover_dir.join(format!("{safe}.jpg"))
    }

    /// `ytLoad()`, con el índice ya cargado a partir de la primera vez.
    fn with<R>(&self, f: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
        let mut g = self.covers.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            let m = std::fs::read_to_string(&self.file)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| match v {
                    Value::Object(m) => Some(m),
                    _ => None,
                })
                .unwrap_or_default();
            *g = Some(m);
        }
        f(g.get_or_insert_with(Map::new))
    }

    fn save(&self, m: &Map<String, Value>) -> std::io::Result<()> {
        std::fs::write(&self.file, Value::Object(m.clone()).to_string())
    }

    /// `ytCoverMap()`: cada portada con y sin «VL».
    pub fn yt_cover_map(&self) -> Value {
        self.with(|m| {
            let mut out = Map::new();
            for (id, at) in m.iter() {
                let url = format!("/plcover/{}?v={}", yt_key(id), js::to_display(at));
                out.insert(bare(id), json!(url));
                out.insert(format!("VL{}", bare(id)), json!(url));
            }
            Value::Object(out)
        })
    }

    /// `setYtCover(id, bytes)`: recorte cuadrado, JPEG de hasta 1000 px.
    pub fn set_yt_cover(&self, id: &str, bytes: &[u8], err_image: String) -> Result<Value, String> {
        let id = bare(id);
        let jpeg = crate::images::square_jpeg(bytes, 1000).ok_or(err_image)?;
        std::fs::create_dir_all(&self.cover_dir).map_err(|e| e.to_string())?;
        std::fs::write(self.cover_path(&yt_key(&id)), jpeg).map_err(|e| e.to_string())?;
        self.with(|m| {
            m.shift_remove(&format!("VL{id}"));
            m.insert(id.clone(), js::num(js::now_ms()));
            self.save(m).map_err(|e| e.to_string())
        })?;
        Ok(self.yt_cover_map()[&id].clone())
    }

    /// `removeYtCover(id)`.
    pub fn remove_yt_cover(&self, id: &str) {
        let _ = std::fs::remove_file(self.cover_path(&yt_key(id)));
        self.with(|m| {
            m.shift_remove(id);
            m.shift_remove(&bare(id));
            m.shift_remove(&format!("VL{}", bare(id)));
            let _ = self.save(m);
        });
    }
}
