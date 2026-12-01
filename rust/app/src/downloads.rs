//! Port de `src/downloads.js`: el índice (`downloads.json`), la cola de descargas (dos a la vez),
//! descargar por rangos con las cabeceras del cliente que dio el audio, la carátula, la letra
//! sincronizada (`.lrc`) y el remuxado con etiquetas (`mux.rs`).
//!
//! `BITCHORD_DOWNLOAD_FAKE=<url>` pide `resolveStream` y `markRefused` a un servidor falso, como
//! `src/downloads.js` en `rust-port` (ADR-036); si no, a `src/yt.js` en su ventana (ADR-030).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Map, Value};

use crate::{js, nodepath};

pub struct Downloads {
    index_file: PathBuf,
    cover_dir: PathBuf,
    index: Mutex<Map<String, Value>>,
    /// `jobs`: id → `{ id, track, status, progress, abort?, error? }`, en orden de llegada.
    jobs: Mutex<Map<String, Value>>,
    /// Cada tarea con su número: una tarea cancelada (y quizá vuelta a poner) no toca la nueva.
    gens: Mutex<std::collections::HashMap<String, u64>>,
    next_gen: std::sync::atomic::AtomicU64,
    queue: Mutex<std::collections::VecDeque<String>>,
    running: Mutex<usize>,
}

const CONCURRENCY: usize = 2;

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
            jobs: Mutex::default(),
            gens: Mutex::default(),
            next_gen: std::sync::atomic::AtomicU64::new(1),
            queue: Mutex::default(),
            running: Mutex::new(0),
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
        let active: Vec<Value> = lock(&self.jobs).values().cloned().collect();
        json!({ "done": done, "active": active, "dir": self.dir(dir_setting) })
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

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- la cola

use crate::Ctx;

fn emit(ctx: &Ctx) {
    let list = ctx.downloads.list(&ctx.settings().get("downloadDir"));
    ctx.host.emit("downloads", &list);
}

/// Cambia campos de una tarea, si sigue siendo la misma (no cancelada).
fn job_set(ctx: &Ctx, id: &str, gen: u64, pairs: &[(&str, Value)]) {
    let d = &ctx.downloads;
    if lock(&d.gens).get(id) != Some(&gen) {
        return;
    }
    if let Some(Value::Object(j)) = lock(&d.jobs).get_mut(id) {
        for (k, v) in pairs {
            j.insert((*k).into(), v.clone());
        }
    }
}

fn cancelled(ctx: &Ctx, id: &str, gen: u64) -> bool {
    lock(&ctx.downloads.gens).get(id) != Some(&gen)
}

/// `enqueue(tracks)` (canal `download`).
pub fn enqueue(ctx: &Ctx, tracks: &Value) -> Result<(), String> {
    let items: &[Value] = match tracks {
        Value::Array(a) => a,
        Value::String(_) => &[],
        _ => return Err("tracks is not iterable".into()),
    };
    let d = &ctx.downloads;
    for t in items {
        let id = &t["id"];
        if !js::truthy(id) {
            continue;
        }
        let Some(id) = id.as_str() else {
            return Err("t.id.startsWith is not a function".into());
        };
        if id.starts_with('L') || lock(&d.index).contains_key(id) || lock(&d.jobs).contains_key(id)
        {
            continue;
        }
        let mut track = t.as_object().cloned().unwrap_or_default();
        track.shift_remove("_k");
        let gen = d
            .next_gen
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        lock(&d.gens).insert(id.to_owned(), gen);
        let job = json!({ "id": id, "track": track, "status": "queued", "progress": 0 });
        lock(&d.jobs).insert(id.to_owned(), job);
        lock(&d.queue).push_back(id.to_owned());
    }
    emit(ctx);
    pump(ctx);
    Ok(())
}

/// `cancel(id)`.
pub fn cancel(ctx: &Ctx, id: &str) {
    let d = &ctx.downloads;
    if lock(&d.jobs).shift_remove(id).is_none() {
        return;
    }
    lock(&d.gens).remove(id);
    lock(&d.queue).retain(|q| q != id);
    emit(ctx);
}

fn pump(ctx: &Ctx) {
    let d = &ctx.downloads;
    loop {
        let next = {
            let mut running = lock(&d.running);
            if *running >= CONCURRENCY {
                return;
            }
            let Some(id) = lock(&d.queue).pop_front() else {
                return;
            };
            let Some(gen) = lock(&d.gens).get(&id).copied() else {
                continue;
            };
            *running += 1;
            (id, gen)
        };
        let c = ctx.clone();
        tokio::spawn(async move {
            let (id, gen) = next;
            if let Err(e) = run(&c, &id, gen).await {
                if !cancelled(&c, &id, gen) {
                    eprintln!("[dl] {id} {e}");
                    job_set(
                        &c,
                        &id,
                        gen,
                        &[("status", json!("error")), ("error", json!(e))],
                    );
                    emit(&c);
                }
            }
            *lock(&c.downloads.running) -= 1;
            pump(&c);
        });
    }
}

/// `settings.maxKbps(q)`.
fn max_kbps(q: &Value) -> f64 {
    match q.as_str() {
        Some("low") => 64.0,
        Some("normal") => 96.0,
        Some("high") => 160.0,
        _ => 9999.0,
    }
}

fn fake_base() -> Option<String> {
    std::env::var("BITCHORD_DOWNLOAD_FAKE")
        .ok()
        .filter(|b| !b.is_empty())
}

/// `resolveStream(id, opts)`: del servidor falso o de `src/yt.js`.
async fn resolve(ctx: &Ctx, id: &str, opts: Value) -> Result<Value, String> {
    let Some(base) = fake_base() else {
        return ctx
            .host
            .yt_call("resolveStream", vec![json!(id), opts])
            .await;
    };
    let mut body = Map::new();
    body.insert("id".into(), json!(id));
    js::spread_into(&mut body, &opts);
    let url = format!("{base}/resolve");
    let r = crate::http::post(&url, &[], Value::Object(body).to_string())
        .await
        .ok_or("fetch failed")?;
    if !r.ok() {
        return Err(r.text());
    }
    r.json().ok_or_else(|| "Unexpected token in JSON".into())
}

/// `markRefused(id, client)`: sin esperar la respuesta.
fn refused(ctx: &Ctx, id: &str, client: &Value) {
    let (c, id, client) = (ctx.clone(), id.to_owned(), client.clone());
    tokio::spawn(async move {
        match fake_base() {
            Some(base) => {
                let body = json!({ "id": id, "client": client }).to_string();
                let _ = crate::http::post(&format!("{base}/refused"), &[], body).await;
            }
            None => {
                let _ = c.host.yt_call("markRefused", vec![json!(id), client]).await;
            }
        }
    });
}

/// Lo que `safe()` quita: `<>:"/\|?*` y los caracteres de control.
fn unsafe_char(c: char) -> bool {
    "<>:\"/\\|?*".contains(c) || u32::from(c) < 0x20
}

/// `safe(s)`: un nombre de archivo válido en Windows, de hasta 120 unidades UTF-16.
fn safe(s: &str) -> String {
    let mut spaced = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !unsafe_char(*c)) {
        if js::is_js_space(c) {
            if !spaced.ends_with(' ') {
                spaced.push(' ');
            }
        } else {
            spaced.push(c);
        }
    }
    let t = js::trim(&spaced).trim_end_matches(['.', ' ']);
    let out = js::slice_utf16(t, 120);
    if out.is_empty() {
        "Sin título".into()
    } else {
        out
    }
}

/// `t.thumb.replace(/=w\d+-h\d+[^&?#]*$/, '=w1200-h1200-l95-rj')`.
fn big_thumb(u: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    // INFALLIBLE: expresión fija.
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"=w[0-9]+-h[0-9]+[^&?#]*\z").unwrap_or_else(|e| unreachable!("{e}"))
    });
    re.replacen(u, 1, "=w1200-h1200-l95-rj").into_owned()
}

async fn sleep_ms(ms: f64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms as u64)).await;
}

/// Un rango del audio con las cabeceras del cliente que lo dio (como al reproducir).
async fn fetch_range(stream: &Value, pos: f64, end: f64) -> Result<crate::http::Response, String> {
    let range = format!(
        "bytes={}-{}",
        js::to_display(&js::num(pos)),
        js::to_display(&js::num(end))
    );
    let mut headers: Vec<(String, String)> = js::spread_entries(&stream["headers"])
        .into_iter()
        .map(|(k, v)| (k, js::to_display(&v)))
        .collect();
    headers.push(("Range".into(), range));
    let h: Vec<(&str, &str)> = headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let url = js::to_display(&stream["url"]);
    crate::http::get(&url, &h, std::time::Duration::from_secs(120))
        .await
        .ok_or_else(|| "fetch failed".to_owned())
}

/// `run(job)`: descargar, etiquetar y guardar una canción.
async fn run(ctx: &Ctx, id: &str, gen: u64) -> Result<(), String> {
    let d = &ctx.downloads;
    let Some(job) = lock(&d.jobs).get(id).cloned() else {
        return Ok(());
    };
    let t = job["track"].clone();
    job_set(ctx, id, gen, &[("status", json!("resolving"))]);
    emit(ctx);
    let (format, quality) = {
        let s = ctx.settings();
        (s.get("downloadFormat"), s.get("downloadQuality"))
    };
    let max = js::num(max_kbps(&quality));
    let prefer = if format == "m4a" { "m4a" } else { "opus" };
    let opts = json!({ "maxKbps": max, "prefer": prefer, "fresh": true });
    let mut stream = resolve(ctx, id, opts).await?;
    job_set(ctx, id, gen, &[("status", json!("downloading"))]);
    emit(ctx);
    // (`job.abort = new AbortController()`: en la lista sale como `{}`.)
    job_set(ctx, id, gen, &[("abort", json!({}))]);

    let num = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let mut parts: Vec<u8> = Vec::new();
    let mut pos = 0.0f64;
    let mut last_emit = 0.0f64;
    while pos < num(&stream["size"]) {
        let size = num(&stream["size"]);
        let end = (pos + num(&stream["chunk"]) * 4.0 - 1.0).min(size - 1.0);
        let mut tries = 0u32;
        let r = loop {
            let r = fetch_range(&stream, pos, end).await?;
            if r.status == 206 || (r.status == 200 && pos == 0.0) {
                break r;
            }
            tries += 1;
            if tries > 3 {
                let vars = [("status", r.status.to_string())];
                let lang = ctx.lang();
                return Err(crate::i18n::tr(
                    &lang,
                    "HTTP {status} al descargar",
                    Some(&vars),
                ));
            }
            if r.status == 403 && js::truthy(&stream["clientName"]) {
                // Rechazado pasado el límite de autorización: el mismo formato de otro cliente.
                refused(ctx, id, &stream["clientName"]);
                let opts = json!({ "maxKbps": max, "itag": stream["itag"], "fresh": true });
                if let Ok(next) = resolve(ctx, id, opts).await {
                    if js::truthy(&next) && next["size"] == stream["size"] {
                        stream = next;
                        continue;
                    }
                }
            }
            sleep_ms(800.0 * f64::from(tries)).await;
        };
        parts.extend_from_slice(&r.body);
        pos += r.body.len() as f64;
        if r.status == 200 {
            break;
        }
        job_set(ctx, id, gen, &[("progress", js::num(pos / size))]);
        if js::now_ms() - last_emit > 300.0 {
            last_emit = js::now_ms();
            emit(ctx);
        }
        if cancelled(ctx, id, gen) {
            return Ok(());
        }
    }
    let progress_done = [("status", json!("tagging")), ("progress", json!(1))];
    job_set(ctx, id, gen, &progress_done);
    emit(ctx);

    let cover = fetch_cover(&t).await;
    // La letra sincronizada, aparte (.lrc) y dentro del m4a.
    let lrc = match crate::lyrics::fetch_lyrics(&ctx.lyrics, &t, &json!("lrclib")).await {
        Some(Ok(l)) if l["format"] == "lrc" => Some(l["data"].clone()),
        _ => None,
    };
    let (ext, data) = remux(id, &t, &stream, &parts, cover.as_ref(), lrc.as_ref())?;
    save_download(ctx, id, gen, &t, &stream, ext, &data, cover, lrc)
}

/// La carátula (cuadrada): `(mime, bytes)`, o nada si falla.
async fn fetch_cover(t: &Value) -> Option<(&'static str, Vec<u8>)> {
    let thumb = t["thumb"]
        .as_str()
        .filter(|u| u.starts_with("http:") || u.starts_with("https:"))?;
    let r = crate::http::get(&big_thumb(thumb), &[], std::time::Duration::from_secs(120)).await?;
    if !r.ok() {
        return None;
    }
    let png = r.header("content-type").is_some_and(|c| c.contains("png"));
    Some((if png { "image/png" } else { "image/jpeg" }, r.body))
}

/// Los nombres de los artistas (`undefined` donde falta) y el primero, si tiene.
fn artist_names(t: &Value) -> (Vec<Value>, Option<Value>) {
    let artists = t["artists"].as_array().cloned().unwrap_or_default();
    let names = artists
        .iter()
        .map(|a| a.get("name").cloned().unwrap_or(json!("undefined")))
        .collect();
    let first = artists
        .first()
        .map(|a| a["name"].clone())
        .filter(js::truthy);
    (names, first)
}

/// `webmToOggOpus` o `tagMp4` con las etiquetas de la canción: `(extensión, bytes)`.
fn remux(
    id: &str,
    t: &Value,
    stream: &Value,
    parts: &[u8],
    cover: Option<&(&'static str, Vec<u8>)>,
    lrc: Option<&Value>,
) -> Result<(&'static str, Vec<u8>), String> {
    let (names, first) = artist_names(t);
    let album = Some(t["album"]["name"].clone())
        .filter(js::truthy)
        .unwrap_or(json!(""));
    let title = t.get("title").cloned().unwrap_or(json!("undefined"));
    let comment = json!(format!("https://music.youtube.com/watch?v={id}"));
    let first = first.unwrap_or(json!(""));
    let picture = cover.map(|(m, b)| (*m, b.as_slice()));
    if js::to_display(&stream["mime"]).contains("webm") {
        let mut tags = vec![
            ("TITLE".to_owned(), title),
            ("ARTIST".to_owned(), json!(names)),
            ("ALBUM".to_owned(), album),
            ("ALBUMARTIST".to_owned(), first),
            ("COMMENT".to_owned(), comment),
        ];
        if let Some(l) = lrc {
            tags.push(("LYRICS".to_owned(), l.clone()));
        }
        return Ok((
            "opus",
            crate::mux::webm_to_ogg_opus(parts, &tags, picture, None)?,
        ));
    }
    let artist: Vec<String> = names
        .iter()
        .filter(|n| js::truthy(n) && *n != "undefined")
        .map(js::to_display)
        .collect();
    let mut fields = vec![
        ("title".to_owned(), title),
        ("artist".to_owned(), json!(artist.join(", "))),
        ("album".to_owned(), album),
        ("albumArtist".to_owned(), first),
        ("comment".to_owned(), comment),
    ];
    if let Some(l) = lrc {
        fields.push(("lyrics".to_owned(), l.clone()));
    }
    fields.push(("encoder".to_owned(), json!("BitChord Desktop")));
    let tags = crate::mux::Mp4Tags { fields };
    Ok(("m4a", crate::mux::tag_mp4(parts, &tags, picture)?))
}

/// El archivo (con « (2)» si ya existe), la carátula, el `.lrc` y la entrada del índice.
#[expect(
    clippy::too_many_arguments,
    reason = "los datos de `run()` del original"
)]
fn save_download(
    ctx: &Ctx,
    id: &str,
    gen: u64,
    t: &Value,
    stream: &Value,
    ext: &str,
    data: &[u8],
    cover: Option<(&'static str, Vec<u8>)>,
    lrc: Option<Value>,
) -> Result<(), String> {
    let d = &ctx.downloads;
    let folder = d.dir(&ctx.settings().get("downloadDir"));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let (_, first) = artist_names(t);
    let prefix = first
        .map(|n| format!("{} - ", js::to_display(&n)))
        .unwrap_or_default();
    let title = t.get("title").map_or("undefined".into(), js::to_display);
    let base = safe(&format!("{prefix}{title}"));
    let mut file = nodepath::join(&[&folder, &format!("{base}.{ext}")]);
    let mut i = 2;
    while Path::new(&file).exists() {
        file = nodepath::join(&[&folder, &format!("{base} ({i}).{ext}")]);
        i += 1;
    }
    std::fs::write(&file, data).map_err(|e| e.to_string())?;
    let mut offline_thumb = Value::Null;
    if let Some(("image/jpeg", bytes)) = &cover {
        let jpg = d.cover_dir.join(format!("{id}.jpg"));
        if std::fs::create_dir_all(&d.cover_dir)
            .and_then(|_| std::fs::write(jpg, bytes))
            .is_ok()
        {
            offline_thumb = json!(true);
        }
    }
    let mut lrc_path = Value::Null;
    if let Some(l) = &lrc {
        // `file.replace(/\.[^.]+$/, '.lrc')`.
        let p = match file.rfind('.') {
            Some(dot) => format!("{}.lrc", &file[..dot]),
            None => file.clone(),
        };
        std::fs::write(&p, js::to_display(l)).map_err(|e| e.to_string())?;
        lrc_path = json!(p);
    }
    let mut track = t.as_object().cloned().unwrap_or_default();
    track.insert("downloaded".into(), json!(true));
    let mut e = Map::new();
    e.insert("id".into(), json!(id));
    e.insert("path".into(), json!(file));
    e.insert("lrc".into(), lrc_path);
    e.insert("format".into(), json!(ext));
    for k in ["codec", "bitrate"] {
        if let Some(v) = stream.get(k) {
            e.insert(k.into(), v.clone());
        }
    }
    e.insert("size".into(), json!(data.len()));
    e.insert("at".into(), js::num(js::now_ms()));
    e.insert("offlineThumb".into(), offline_thumb);
    e.insert("track".into(), Value::Object(track));
    lock(&d.index).insert(id.to_owned(), Value::Object(e));
    d.save();
    if !cancelled(ctx, id, gen) {
        lock(&d.jobs).shift_remove(id);
        lock(&d.gens).remove(id);
    }
    emit(ctx);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_like_js() {
        assert_eq!(safe("Ñu - Solo texto: <raro>?"), "Ñu - Solo texto raro");
        assert_eq!(safe("C - Entera. . "), "C - Entera");
        assert_eq!(safe("  \t "), "Sin título");
        assert_eq!(safe("a\u{1}b   c"), "ab c");
        assert_eq!(
            big_thumb("https://x/a=w120-h120-l90-rj"),
            "https://x/a=w1200-h1200-l95-rj"
        );
        assert_eq!(big_thumb("https://x/a=w1-h1?x"), "https://x/a=w1-h1?x");
    }
}
