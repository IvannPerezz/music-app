//! Port de `src/local.js`: biblioteca de música local (índice en `local-index.json`, nombres y
//! portadas de carpetas en `local-folders.json`, vigilancia de cambios). ADR-027.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::media::{self, Metadata, Options};
use crate::{collate, js, nodepath};

const EXT: [&str; 11] = [
    ".mp3", ".m4a", ".mp4", ".aac", ".flac", ".ogg", ".opus", ".wav", ".webm", ".weba", ".wma",
];

fn sha15(s: &str) -> String {
    let d = Sha1::digest(s.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect::<String>()[..15].to_owned()
}

/// `idFor(p)`.
pub fn id_for(p: &str) -> String {
    format!("L{}", sha15(p))
}

/// `norm(p)`: `path.resolve(p)` en minúsculas (Windows).
fn norm(p: &str) -> String {
    nodepath::resolve(p).to_lowercase()
}

/// `inside(file, folder)`.
pub fn inside(file: &str, folder: &str) -> bool {
    let f = norm(folder);
    let p = norm(file);
    p == f
        || p.starts_with(&if f.ends_with('\\') {
            f.clone()
        } else {
            format!("{f}\\")
        })
}

/// `folderId(folder)`.
pub fn folder_id(folder: &str) -> String {
    format!("F{}", sha15(&norm(folder)))
}

/// `fs.statSync(p).mtimeMs` como lo calcula Node: segundos × 1000 + nanosegundos / 1e6.
fn mtime_ms(md: &std::fs::Metadata) -> f64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as f64 * 1000.0 + d.subsec_nanos() as f64 / 1e6)
        .unwrap_or(0.0)
}

/// `walk(dir)`: archivos de audio, sin entrar en lo que empieza por «.», hasta 12 niveles.
fn walk(dir: &str, depth: u32, out: &mut Vec<String>) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = nodepath::join(&[dir, &name]);
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            walk(&p, depth + 1, out);
        } else if EXT.contains(&nodepath::extname(&name).to_lowercase().as_str()) {
            out.push(p);
        }
    }
}

/// Un número de `m.format` con `|| null`.
fn or_null(x: Option<f64>) -> Value {
    match x {
        Some(v) if v != 0.0 && !v.is_nan() => js::num(v),
        _ => Value::Null,
    }
}

/// La entrada del índice que escribe `scan` para un archivo leído.
fn entry_for(p: &str, size: u64, mtime: f64, m: &Metadata) -> Value {
    let id = id_for(p);
    let c = &m.common;
    let f = &m.format;
    let artists: Vec<String> = if !c.artists.is_empty() {
        c.artists.clone()
    } else {
        c.artist.clone().into_iter().collect()
    };
    let artists: Vec<Value> = if artists.is_empty() {
        vec![json!({ "name": "Artista desconocido", "id": null })]
    } else {
        artists
            .into_iter()
            .map(|name| json!({ "name": name, "id": null }))
            .collect()
    };
    let has_cover = !c.picture.is_empty();
    let ext = nodepath::extname(p);
    let title = c
        .title
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| nodepath::basename(p, Some(&ext)));
    let duration = f
        .duration
        .filter(|d| *d != 0.0 && !d.is_nan())
        .unwrap_or(0.0);
    let bitrate = f.bitrate.filter(|b| *b != 0.0 && !b.is_nan());
    // music-metadata saca el bitrate del tamaño del archivo; aquí se quita la carátula.
    let pics: f64 = c.picture.iter().map(|x| x.data.len() as f64).sum();
    let ogg = f
        .container
        .as_deref()
        .is_some_and(|k| k.to_lowercase().contains("ogg"));
    let from_size = if duration != 0.0 {
        (size as f64 - pics * if ogg { 4.0 / 3.0 } else { 1.0 }).max(0.0) * 8.0 / duration
    } else {
        f64::INFINITY
    };
    let file_bitrate = js::math_round(bitrate.unwrap_or(f64::INFINITY).min(from_size) / 1000.0);
    let file_bitrate = if file_bitrate == 0.0 || file_bitrate.is_nan() {
        js::num(0.0)
    } else {
        js::num(file_bitrate)
    };
    let year = c.year.filter(|y| *y != 0.0 && !y.is_nan());
    json!({
        "path": p,
        "mtime": js::num(mtime),
        "hasCover": has_cover,
        "v": 2,
        "track": {
            "kind": "track", "id": id, "local": true,
            "title": title,
            "artists": artists,
            "album": c.album.as_ref().filter(|a| !a.is_empty()).map(|a| json!({ "id": null, "name": a })),
            "duration": js::num(js::math_round(duration)),
            "trackNo": c.track.no.map(js::num).unwrap_or(json!(0)),
            "thumb": if has_cover { json!(format!("/cover/{id}")) } else { Value::Null },
            "codec": f.codec.clone().unwrap_or_default(),
            "bitrate": js::num(js::math_round(bitrate.unwrap_or(0.0) / 1000.0)),
            "sampleRate": or_null(f.sample_rate),
            "file": {
                "ext": ext.get(1..).unwrap_or_default().to_uppercase(),
                "container": f.container.clone().unwrap_or_default(),
                "codec": f.codec.clone().unwrap_or_default(),
                "profile": f.codec_profile.clone().unwrap_or_default(),
                "lossless": f.lossless.unwrap_or(false),
                "bitrate": file_bitrate,
                "sampleRate": or_null(f.sample_rate),
                "bitDepth": or_null(f.bits_per_sample),
                "channels": or_null(f.channels),
                "size": size,
                "year": year.map(js::num).unwrap_or(Value::Null),
                "genre": c.genre.join(", "),
                "trackNo": or_null(c.track.no),
                "trackOf": or_null(c.track.of),
                "disc": or_null(c.disk.no),
                "path": p,
                "modified": js::num(mtime),
            },
        },
    })
}

#[derive(Default)]
struct State {
    index_file: PathBuf,
    meta_file: PathBuf,
    cover_dir: PathBuf,
    by_id: Map<String, Value>,
    meta: Map<String, Value>,
}

/// La biblioteca local. Los escaneos van de uno en uno (`scan_lock`).
pub struct Local {
    state: Mutex<State>,
    scan_lock: tokio::sync::Mutex<()>,
    watchers: Mutex<Vec<(String, notify::RecommendedWatcher)>>,
}

fn json_one_space(v: &Value) -> String {
    use serde::Serialize as _;
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    let _ = v.serialize(&mut ser);
    String::from_utf8(out).unwrap_or_default()
}

impl Local {
    /// `init(userData)`.
    pub fn load(user_data: &Path) -> Self {
        let index_file = user_data.join("local-index.json");
        let meta_file = user_data.join("local-folders.json");
        let meta = std::fs::read_to_string(&meta_file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        let mut by_id = Map::new();
        if let Some(Value::Array(arr)) = std::fs::read_to_string(&index_file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
        {
            for e in arr {
                if let Some(id) = e["track"]["id"].as_str() {
                    by_id.insert(id.to_owned(), e.clone());
                }
            }
        }
        Self {
            state: Mutex::new(State {
                index_file,
                meta_file,
                cover_dir: user_data.join("playlist-covers"),
                by_id,
                meta,
            }),
            scan_lock: tokio::sync::Mutex::new(()),
            watchers: Mutex::new(Vec::new()),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn path_for(&self, id: &str) -> Option<String> {
        self.st()
            .by_id
            .get(id)
            .and_then(|e| e["path"].as_str().map(str::to_owned))
    }

    /// `tracks()`: por artista, álbum y número de pista.
    pub fn tracks(&self) -> Vec<Value> {
        let mut v: Vec<Value> = self
            .st()
            .by_id
            .values()
            .map(|e| e["track"].clone())
            .collect();
        let s = |t: &Value, p: &str| {
            t.pointer(p)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        v.sort_by(|a, b| {
            collate::compare(&s(a, "/artists/0/name"), &s(b, "/artists/0/name"))
                .then_with(|| collate::compare(&s(a, "/album/name"), &s(b, "/album/name")))
                .then_with(|| {
                    let n = |t: &Value| t["trackNo"].as_f64().unwrap_or(0.0);
                    n(a).partial_cmp(&n(b)).unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        v
    }

    /// `scan(folders, onProgress, { only })` (el escaneo pendiente de JS es otro escaneo
    /// completo después del actual; aquí, esperar al actual y escanear).
    pub async fn scan(
        self: &Arc<Self>,
        folders: Vec<String>,
        only: Option<Vec<String>>,
        progress: impl Fn(usize) + Send + 'static,
    ) -> Vec<Value> {
        let _guard = self.scan_lock.lock().await;
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.scan_blocking(&folders, only.as_deref(), &progress))
            .await
            .unwrap_or_default()
    }

    fn scan_blocking(
        &self,
        folders: &[String],
        only: Option<&[String]>,
        progress: &dyn Fn(usize),
    ) -> Vec<Value> {
        let mut seen: Vec<String> = Vec::new();
        let roots = only.unwrap_or(folders);
        let mut n = 0usize;
        for folder in roots {
            let mut files = Vec::new();
            walk(folder, 0, &mut files);
            for p in files {
                let id = id_for(&p);
                seen.push(id.clone());
                let Ok(md) = std::fs::metadata(&p) else {
                    continue;
                };
                let mtime = mtime_ms(&md);
                let unchanged = self.st().by_id.get(&id).is_some_and(|prev| {
                    prev["mtime"].as_f64() == Some(mtime) && prev["v"] == json!(2)
                });
                if unchanged {
                    continue;
                }
                match media::parse_file(Path::new(&p), Options { skip_covers: false }) {
                    Ok(m) => {
                        let e = entry_for(&p, md.len(), mtime, &m);
                        self.st().by_id.insert(id, e);
                    }
                    Err(e) => eprintln!("[local] skip {p} {e}"),
                }
                n += 1;
                if n.is_multiple_of(25) {
                    progress(n);
                }
            }
        }
        {
            let mut st = self.st();
            let drop: Vec<String> = st
                .by_id
                .iter()
                .filter(|(id, _)| !seen.contains(id))
                .filter(|(_, e)| {
                    let p = e["path"].as_str().unwrap_or_default();
                    match only {
                        Some(only) => {
                            only.iter().any(|f| inside(p, f))
                                || !folders.iter().any(|f| inside(p, f))
                        }
                        None => true,
                    }
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in drop {
                st.by_id.shift_remove(&id);
            }
            let arr = Value::Array(st.by_id.values().cloned().collect());
            let _ = std::fs::write(
                &st.index_file,
                serde_json::to_string(&arr).unwrap_or_default(),
            );
        }
        self.tracks()
    }

    /// `details(id)`.
    pub fn details(&self, id: &str) -> Value {
        let Some(p) = self.path_for(id) else {
            return Value::Null;
        };
        match media::parse_file(Path::new(&p), Options { skip_covers: true }) {
            Ok(m) => {
                let (c, f) = (&m.common, &m.format);
                let db = |r: &Option<media::Ratio>| {
                    r.as_ref().map(|r| js::num(r.db)).unwrap_or(Value::Null)
                };
                json!({
                    "trackGain": db(&c.replaygain_track_gain),
                    "trackPeak": c.replaygain_track_peak.as_ref().map(|r| js::num(r.ratio)).unwrap_or(Value::Null),
                    "albumGain": db(&c.replaygain_album_gain),
                    "tool": f.tool.clone().unwrap_or_default(),
                    "container": f.container.clone().unwrap_or_default(),
                    "profile": f.codec_profile.clone().unwrap_or_default(),
                    "channels": or_null(f.channels),
                    "numberOfSamples": or_null(f.number_of_samples),
                })
            }
            Err(e) => json!({ "error": e }),
        }
    }

    /// `cover(id)`: la carátula incrustada (para el proxy).
    pub fn cover(&self, id: &str) -> Option<(String, Vec<u8>)> {
        let p = self.path_for(id)?;
        let m = media::parse_file(Path::new(&p), Options { skip_covers: false }).ok()?;
        let pic = m.common.picture.into_iter().next()?;
        let mime = if pic.format.is_empty() {
            "image/jpeg".to_owned()
        } else {
            pic.format
        };
        Some((mime, pic.data))
    }

    // ------------------------------------------------------------ carpetas como playlists

    fn folder_entries(&self, folder: &str) -> Vec<Value> {
        let mut v: Vec<Value> = self
            .st()
            .by_id
            .values()
            .filter(|e| inside(e["path"].as_str().unwrap_or_default(), folder))
            .cloned()
            .collect();
        v.sort_by(|a, b| {
            collate::compare_numeric_base(
                a["path"].as_str().unwrap_or_default(),
                b["path"].as_str().unwrap_or_default(),
            )
        });
        v
    }

    fn folder_summary(&self, folder: &str, entries: &[Value]) -> Map<String, Value> {
        let id = folder_id(folder);
        let m = self.st().meta.get(&id).cloned().unwrap_or(json!({}));
        let mut thumbs: Vec<Value> = Vec::new();
        let mut seen_albums: Vec<String> = Vec::new();
        for e in entries {
            let thumb = &e["track"]["thumb"];
            if !js::truthy(thumb) {
                continue;
            }
            let k = e["track"]["album"]["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or(e["path"].as_str())
                .unwrap_or_default()
                .to_owned();
            if seen_albums.contains(&k) {
                continue;
            }
            seen_albums.push(k);
            thumbs.push(thumb.clone());
            if thumbs.len() >= 4 {
                break;
            }
        }
        let custom = m.get("name").filter(|n| js::truthy(n)).cloned();
        let base = nodepath::basename(folder.trim_end_matches(['\\', '/']), None);
        let name = custom.clone().unwrap_or_else(|| {
            Value::String(if base.is_empty() {
                folder.to_owned()
            } else {
                base
            })
        });
        let duration: f64 = entries
            .iter()
            .map(|e| {
                e["track"]["duration"]
                    .as_f64()
                    .filter(|d| *d != 0.0)
                    .unwrap_or(0.0)
            })
            .sum();
        let size: f64 = entries
            .iter()
            .map(|e| {
                e["track"]["file"]["size"]
                    .as_f64()
                    .filter(|d| *d != 0.0)
                    .unwrap_or(0.0)
            })
            .sum();
        let cover = m
            .get("coverAt")
            .filter(|c| js::truthy(c))
            .map(|c| json!(format!("/plcover/{id}?v={}", js::to_display(c))))
            .unwrap_or(Value::Null);
        let mut out = Map::new();
        out.insert("id".into(), json!(id));
        out.insert("path".into(), json!(folder));
        out.insert("name".into(), name);
        out.insert("customName".into(), json!(custom.is_some()));
        out.insert("count".into(), json!(entries.len()));
        out.insert("duration".into(), js::num(duration));
        out.insert("size".into(), js::num(size));
        out.insert("thumbs".into(), Value::Array(thumbs));
        out.insert("cover".into(), cover);
        out
    }

    /// `folders(list)`.
    pub fn folders(&self, list: &[String]) -> Vec<Map<String, Value>> {
        list.iter()
            .map(|f| self.folder_summary(f, &self.folder_entries(f)))
            .collect()
    }

    /// `folderGet(list, id)`. `None` si la carpeta ya no está.
    pub fn folder_get(&self, list: &[String], id: &str) -> Option<Map<String, Value>> {
        let folder = list.iter().find(|f| folder_id(f) == id)?;
        let entries = self.folder_entries(folder);
        let mut s = self.folder_summary(folder, &entries);
        s.insert(
            "tracks".into(),
            Value::Array(entries.iter().map(|e| e["track"].clone()).collect()),
        );
        Some(s)
    }

    fn save_meta(st: &State) {
        let _ = std::fs::write(
            &st.meta_file,
            json_one_space(&Value::Object(st.meta.clone())),
        );
    }

    /// `renameFolder(id, name)`: el nombre recortado a 120 unidades, o sin nombre propio.
    pub fn rename_folder(&self, id: &str, name: &Value) -> Result<(), String> {
        let mut st = self.st();
        let mut entry = match st.meta.get(id) {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        let text = match name {
            Value::String(s) => Some(js::trim(s).to_owned()),
            v if !js::truthy(v) => None,
            _ => return Err("name.trim is not a function".into()),
        };
        match text.filter(|t| !t.is_empty()) {
            Some(t) => {
                entry.insert("name".into(), json!(js::slice_utf16(&t, 120)));
            }
            None => {
                entry.shift_remove("name");
            }
        }
        st.meta.insert(id.to_owned(), Value::Object(entry));
        Self::save_meta(&st);
        Ok(())
    }

    fn cover_path(st: &State, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        st.cover_dir.join(format!("{safe}.jpg"))
    }

    /// `setFolderCover(id, bytes)`: recorte centrado, como mucho 1000 px, JPEG.
    pub fn set_folder_cover(
        &self,
        id: &str,
        bytes: &[u8],
        err_image: String,
    ) -> Result<Value, String> {
        let jpeg = crate::images::square_jpeg(bytes, 1000).ok_or(err_image)?;
        let mut st = self.st();
        let file = Self::cover_path(&st, id);
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, jpeg).map_err(|e| e.to_string())?;
        let at = js::now_ms();
        let mut entry = match st.meta.get(id) {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        entry.insert("coverAt".into(), js::num(at));
        st.meta.insert(id.to_owned(), Value::Object(entry));
        Self::save_meta(&st);
        Ok(json!(format!(
            "/plcover/{id}?v={}",
            js::number_to_string(&serde_json::Number::from(at as i64))
        )))
    }

    /// `removeFolderCover(id)`.
    pub fn remove_folder_cover(&self, id: &str) {
        let mut st = self.st();
        let _ = std::fs::remove_file(Self::cover_path(&st, id));
        if let Some(Value::Object(m)) = st.meta.get_mut(id) {
            m.shift_remove("coverAt");
            Self::save_meta(&st);
        }
    }

    /// `pruneFolderMeta(list)`.
    pub fn prune_folder_meta(&self, list: &[String]) {
        let keep: Vec<String> = list.iter().map(|f| folder_id(f)).collect();
        let ids: Vec<String> = self
            .st()
            .meta
            .keys()
            .filter(|id| !keep.contains(id))
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.remove_folder_cover(id);
            self.st().meta.shift_remove(id);
        }
        Self::save_meta(&self.st());
    }

    // ------------------------------------------------------------ vigilancia

    pub fn watched(&self, folder: &str) -> bool {
        self.watchers
            .lock()
            .map(|w| w.iter().any(|(f, _)| f == folder))
            .unwrap_or(false)
    }

    /// `watch(list, onChange)`: avisa (4 s después de la última novedad) de cambios de audio.
    pub fn watch(&self, list: &[String], on_change: Arc<dyn Fn(String) + Send + Sync>) {
        use notify::Watcher as _;
        let Ok(mut ws) = self.watchers.lock() else {
            return;
        };
        ws.retain(|(f, _)| list.contains(f));
        for folder in list {
            if ws.iter().any(|(f, _)| f == folder) {
                continue;
            }
            let pending = Arc::new(Mutex::new(None::<tokio::task::JoinHandle<()>>));
            let rt = tokio::runtime::Handle::try_current().ok();
            let (cb, f2) = (on_change.clone(), folder.clone());
            let handler = move |res: notify::Result<notify::Event>| {
                let Ok(ev) = res else { return };
                let audio = ev.paths.iter().any(|p| {
                    let e = nodepath::extname(&p.to_string_lossy()).to_lowercase();
                    e.is_empty() || EXT.contains(&e.as_str())
                });
                if !audio {
                    return;
                }
                let Some(rt) = &rt else { return };
                let mut slot = pending.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(h) = slot.take() {
                    h.abort();
                }
                let (cb, f) = (cb.clone(), f2.clone());
                *slot = Some(rt.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                    cb(f);
                }));
            };
            match notify::recommended_watcher(handler) {
                Ok(mut w) => match w.watch(Path::new(folder), notify::RecursiveMode::Recursive) {
                    Ok(()) => ws.push((folder.clone(), w)),
                    Err(e) => eprintln!("[local] no se puede vigilar {folder} {e}"),
                },
                Err(e) => eprintln!("[local] no se puede vigilar {folder} {e}"),
            }
        }
    }
}
