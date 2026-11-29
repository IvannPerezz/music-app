//! Port de `src/downloads.js`, la parte que no depende de YouTube: el índice (`downloads.json`),
//! la lista, borrar, cancelar y la carpeta. Poner canciones a descargar (`download`) necesita
//! `resolveStream` (grupo YouTube) y llega con él; el remuxado y las etiquetas ya están en `mux.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Map, Value};

use crate::{js, nodepath};

pub struct Downloads {
    index_file: PathBuf,
    cover_dir: PathBuf,
    index: Mutex<Map<String, Value>>,
}

fn json_one_space(v: &Value) -> String {
    use serde::Serialize as _;
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(
        &mut out,
        serde_json::ser::PrettyFormatter::with_indent(b" "),
    );
    let _ = v.serialize(&mut ser);
    String::from_utf8(out).unwrap_or_default()
}

/// `fs.existsSync(p)` para un valor de JS (`undefined`/no cadena: `false`).
fn exists(p: &Value) -> bool {
    p.as_str()
        .is_some_and(|s| !s.is_empty() && Path::new(s).exists())
}

impl Downloads {
    /// `init(userData)`: carga el índice y olvida los archivos que el usuario borró a mano.
    pub fn load(user_data: &Path) -> Self {
        let index_file = user_data.join("downloads.json");
        let mut index = match std::fs::read_to_string(&index_file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let before = index.len();
        index.retain(|_, e| exists(&e["path"]));
        let d = Self {
            index_file,
            cover_dir: user_data.join("covers"),
            index: Mutex::new(index),
        };
        if d.idx().len() != before {
            d.save();
        }
        d
    }

    fn idx(&self) -> MutexGuard<'_, Map<String, Value>> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self) {
        let text = json_one_space(&Value::Object(self.idx().clone()));
        let tmp = PathBuf::from(format!("{}.tmp", self.index_file.display()));
        let r = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.index_file));
        if let Err(e) = r {
            eprintln!("[dl] save {e}");
        }
    }

    /// `dir()`: la carpeta de los ajustes o «Música\BitChord».
    pub fn dir(&self, setting: &Value) -> String {
        if js::truthy(setting) {
            return js::to_display(setting);
        }
        let music = dirs::audio_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        nodepath::join(&[&music, "BitChord"])
    }

    /// `entry(id)`.
    pub fn entry(&self, id: &str) -> Option<Value> {
        self.idx().get(id).cloned()
    }

    /// `localPath(id)`.
    pub fn local_path(&self, id: &str) -> Option<String> {
        let idx = self.idx();
        let e = idx.get(id)?;
        exists(&e["path"]).then(|| js::to_display(&e["path"]))
    }

    /// `list()`: hechas (las más nuevas primero), en curso y la carpeta.
    pub fn list(&self, dir_setting: &Value) -> Value {
        let mut done: Vec<Value> = self.idx().values().cloned().collect();
        done.sort_by(|a, b| {
            let d = b["at"].as_f64().unwrap_or(f64::NAN) - a["at"].as_f64().unwrap_or(f64::NAN);
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        json!({ "done": done, "active": [], "dir": self.dir(dir_setting) })
    }

    /// `remove(id)`: el audio, la letra y la carátula. `false` si no estaba (nada que avisar).
    pub fn remove(&self, id: &str) -> bool {
        let Some(e) = self.idx().get(id).cloned() else {
            return false;
        };
        let cover = self.cover_dir.join(format!("{id}.jpg"));
        for p in [
            e["path"].as_str().map(PathBuf::from),
            e["lrc"].as_str().map(PathBuf::from),
            Some(cover),
        ]
        .into_iter()
        .flatten()
        {
            if p.as_os_str().is_empty() {
                continue;
            }
            // `fs.rmSync(p, { force: true })`: sin error si no existe; una carpeta da error (ignorado).
            let _ = std::fs::remove_file(&p);
        }
        self.idx().shift_remove(id);
        self.save();
        true
    }
}
