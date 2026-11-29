//! Port de `src/proxy.js` (y del `startProxy` de `src/mock.js`): el servidor local en 127.0.0.1
//! (47831, o cualquiera libre) que da a la interfaz el audio y las imágenes (ADR-010):
//!   /stream/<id>  audio de YouTube (o JioSaavn, o la descarga), por rangos
//!   /local/<id>, /cover/<id>, /webdav/<id>, /webdavcover/<id>, /plcover/<id>, /dlcover/<id>
//!   /img?u=<url>  carátulas con CORS;  /vis/…, /automix/…  archivos del visualizador y Automix
//! El audio de googlevideo se pide a trozos con las cabeceras del cliente que dio la URL, y si
//! una URL muere a mitad de canción se pide el mismo formato a otro cliente.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use regex::Regex;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::{js, Ctx};

const CORS_ORIGIN: &str = "*";
const CORS_EXPOSE: &str = "Content-Range, Content-Length, Accept-Ranges";

/// La raíz del repositorio (archivos del visualizador y de Automix, en desarrollo).
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    // INFALLIBLE: expresiones fijas de este archivo.
    cell.get_or_init(|| {
        Regex::new(src).unwrap_or_else(|_| Regex::new("$^").unwrap_or_else(|_| unreachable!()))
    })
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Body,
}

impl Resp {
    fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Body::empty(),
        }
    }
    fn cors(mut self) -> Self {
        self.headers
            .push(("Access-Control-Allow-Origin".into(), CORS_ORIGIN.into()));
        self.headers
            .push(("Access-Control-Expose-Headers".into(), CORS_EXPOSE.into()));
        self
    }
    fn h(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
    fn body(mut self, b: impl Into<Body>) -> Self {
        self.body = b.into();
        self
    }
    fn build(self) -> Response {
        let mut r = Response::new(self.body);
        *r.status_mut() =
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        for (k, v) in self.headers {
            if let (Ok(k), Ok(v)) = (
                axum::http::HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(&v),
            ) {
                r.headers_mut().append(k, v);
            }
        }
        r
    }
}

/// El puerto en uso (`proxyPort` de `main.js`).
pub fn port() -> &'static OnceLock<u16> {
    static P: OnceLock<u16> = OnceLock::new();
    &P
}

/// `startProxy()`: 47831 (las URLs guardadas siguen valiendo entre arranques) o uno libre.
pub async fn start(ctx: Ctx) -> Result<u16, String> {
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", 47831)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| e.to_string())?,
    };
    let p = listener.local_addr().map_err(|e| e.to_string())?.port();
    let _ = port().set(p);
    let app = axum::Router::new().fallback(handle).with_state(ctx);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    eprintln!("media server on port {p}");
    Ok(p)
}

async fn handle(State(ctx): State<Ctx>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or_default().to_owned();
    let headers = req.headers().clone();
    let r = if ctx.mock {
        mock(&ctx, &path, &headers).await
    } else {
        real(&ctx, &method, &path, &query, &headers).await
    };
    match r {
        Ok(r) => r.build(),
        Err(e) => {
            eprintln!("[proxy] {path} {e}");
            Resp::new(502)
                .cors()
                .h("Content-Type", "text/plain; charset=utf-8")
                .body(e)
                .build()
        }
    }
}

/// `new URLSearchParams(query).get(k)`.
fn param(query: &str, k: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(n, _)| n == k)
        .map(|(_, v)| v.into_owned())
}

/// `u.pathname.split('/')`: `[, kind, id]` sin decodificar, como en JS.
fn kind_id(path: &str) -> (String, String) {
    let mut it = path.split('/').skip(1);
    (
        it.next().unwrap_or_default().to_owned(),
        it.next().unwrap_or_default().to_owned(),
    )
}

async fn real(
    ctx: &Ctx,
    method: &Method,
    path: &str,
    query: &str,
    headers: &HeaderMap,
) -> Result<Resp, String> {
    let (kind, id) = kind_id(path);
    if method == Method::OPTIONS {
        return Ok(Resp::new(204)
            .cors()
            .h("Access-Control-Allow-Headers", "Range"));
    }
    let range = headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let head = method == Method::HEAD;
    match kind.as_str() {
        "stream" => {
            if let Some(file) = ctx.downloads.local_path(&id) {
                return serve_file(Path::new(&file), range.as_deref(), head).await;
            }
            let d = param(query, "d")
                .map(|s| js::parse_float(&s))
                .filter(|n| !n.is_nan() && *n != 0.0)
                .unwrap_or(0.0);
            let meta = json!({ "title": param(query, "t").unwrap_or_default(), "artist": param(query, "a").unwrap_or_default(), "duration": js::num(d) });
            return serve_stream(ctx, &id, range.as_deref(), head, &meta).await;
        }
        "webdav" | "webdavcover" => {
            return match ctx.webdav.source(&id, kind == "webdavcover") {
                Some((url, auth)) => passthrough(&url, auth, range.as_deref(), head).await,
                None => Ok(Resp::new(404).cors()),
            };
        }
        "local" => {
            return match ctx.local.path_for(&id) {
                Some(p) => serve_file(Path::new(&p), range.as_deref(), head).await,
                None => Ok(Resp::new(404).cors()),
            };
        }
        "cover" => {
            return Ok(match ctx.local.cover(&id) {
                Some((mime, data)) => Resp::new(200)
                    .cors()
                    .h("Content-Type", mime)
                    .h("Cache-Control", "max-age=86400")
                    .body(data),
                None => Resp::new(404).cors(),
            });
        }
        "plcover" => {
            return Ok(jpeg_file(
                &ctx.playlists.cover_path(&id),
                "max-age=31536000",
            ))
        }
        "dlcover" => {
            let safe: String = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            return Ok(jpeg_file(
                &ctx.user_data.join("covers").join(format!("{safe}.jpg")),
                "max-age=86400",
            ));
        }
        _ => {}
    }
    if path == "/img" {
        return serve_image(param(query, "u")).await;
    }
    if let Some(r) = serve_visualizer(path) {
        return Ok(r);
    }
    if let Some(r) = serve_automix(path) {
        return Ok(r);
    }
    Ok(Resp::new(404).cors())
}

fn jpeg_file(p: &Path, cache: &str) -> Resp {
    match std::fs::read(p) {
        Ok(b) => Resp::new(200)
            .cors()
            .h("Content-Type", "image/jpeg")
            .h("Cache-Control", cache)
            .body(b),
        Err(_) => Resp::new(404).cors(),
    }
}

/// `serveImage(src)`: solo de los servidores de carátulas.
async fn serve_image(src: Option<String>) -> Result<Resp, String> {
    let Some(src) = src.filter(|s| !s.is_empty()) else {
        return Ok(Resp::new(400).cors());
    };
    let host = url::Url::parse(&src)
        .map_err(|_| "Invalid URL".to_string())?
        .host_str()
        .unwrap_or_default()
        .to_owned();
    static ALLOWED: OnceLock<Regex> = OnceLock::new();
    if !re(
        &ALLOWED,
        r"(^|\.)(googleusercontent\.com|ggpht\.com|ytimg\.com|lrclib\.net)$",
    )
    .is_match(&host)
    {
        return Ok(Resp::new(403).cors());
    }
    let r = crate::http::get(&src, &[], Duration::from_secs(60))
        .await
        .ok_or("fetch failed")?;
    let kind = r
        .header("content-type")
        .unwrap_or_else(|| "image/jpeg".into());
    Ok(Resp::new(r.status)
        .cors()
        .h("Content-Type", kind)
        .h("Cache-Control", "max-age=86400")
        .body(r.body))
}

/// `serveVisualizer(pathname)`.
fn serve_visualizer(path: &str) -> Option<Resp> {
    let rel = path.strip_prefix("/vis/")?;
    static R: OnceLock<Regex> = OnceLock::new();
    if !re(
        &R,
        r"^(visualizer\.html|vis\.js|vendor/[A-Za-z0-9_-]+\.min\.js)$",
    )
    .is_match(rel)
    {
        return Some(Resp::new(404));
    }
    let kind = if rel.ends_with(".html") {
        "text/html; charset=utf-8"
    } else {
        "text/javascript; charset=utf-8"
    };
    let data = std::fs::read(repo_root().join("renderer").join("visualizer").join(rel))
        .unwrap_or_default();
    Some(
        Resp::new(200)
            .h("Content-Type", kind)
            .h("Cache-Control", "no-cache")
            .body(data),
    )
}

/// `serveAutomix(pathname)`.
fn serve_automix(path: &str) -> Option<Resp> {
    let rel = path.strip_prefix("/automix/")?;
    static R: OnceLock<Regex> = OnceLock::new();
    let file = repo_root().join("assets").join("automix").join(rel);
    if !re(&R, r"^[A-Za-z0-9_.-]+\.(onnx|wasm)$").is_match(rel) || !file.exists() {
        return Some(Resp::new(404));
    }
    let data = std::fs::read(&file).unwrap_or_default();
    Some(
        Resp::new(200)
            .h(
                "Content-Type",
                if rel.ends_with(".wasm") {
                    "application/wasm"
                } else {
                    "application/octet-stream"
                },
            )
            .h("Content-Length", data.len().to_string())
            .h("Access-Control-Allow-Origin", "*")
            .h("Cache-Control", "max-age=86400")
            .body(data),
    )
}

/// `parseRange(header, size)`: (inicio, fin, parcial).
fn parse_range(header: Option<&str>, size: f64) -> (f64, f64, bool) {
    static R: OnceLock<Regex> = OnceLock::new();
    let (mut start, mut end) = (0.0, size - 1.0);
    let m = header.and_then(|h| re(&R, r"bytes=(\d*)-(\d*)").captures(h));
    if let Some(m) = &m {
        let a = m.get(1).map(|x| x.as_str()).unwrap_or_default();
        let b = m.get(2).map(|x| x.as_str()).unwrap_or_default();
        if !a.is_empty() {
            start = js::parse_int(a).unwrap_or(f64::NAN);
        } else if !b.is_empty() {
            start = (size - js::parse_int(b).unwrap_or(f64::NAN)).max(0.0);
        }
        if !a.is_empty() && !b.is_empty() {
            end = js::parse_int(b).unwrap_or(f64::NAN).min(size - 1.0);
        }
    }
    (start, end, m.is_some())
}

/// `downloads.mimeFor(file)`.
fn mime_for(file: &Path) -> &'static str {
    match file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("opus" | "ogg") => "audio/ogg",
        Some("m4a" | "mp4") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("webm" | "weba") => "audio/webm",
        _ => "application/octet-stream",
    }
}

/// `serveFile(file)`: un archivo del disco por rangos.
async fn serve_file(file: &Path, range: Option<&str>, head: bool) -> Result<Resp, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len() as f64;
    let (start, end, partial) = parse_range(range, size);
    if start >= size {
        return Ok(Resp::new(416)
            .cors()
            .h("Content-Range", format!("bytes */{size}")));
    }
    let mut r = Resp::new(if partial { 206 } else { 200 })
        .cors()
        .h("Content-Type", mime_for(file))
        .h("Accept-Ranges", "bytes")
        .h(
            "Content-Length",
            js::to_display(&js::num(end - start + 1.0)),
        );
    if partial {
        r = r.h(
            "Content-Range",
            format!(
                "bytes {}-{}/{}",
                js::to_display(&js::num(start)),
                js::to_display(&js::num(end)),
                js::to_display(&js::num(size))
            ),
        );
    }
    if head {
        return Ok(r);
    }
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut f = tokio::fs::File::open(file)
        .await
        .map_err(|e| e.to_string())?;
    f.seek(std::io::SeekFrom::Start(start.max(0.0) as u64))
        .await
        .map_err(|e| e.to_string())?;
    let len = (end - start + 1.0).max(0.0) as u64;
    let stream = tokio_util_stream(f.take(len));
    Ok(r.body(Body::from_stream(stream)))
}

/// Un lector como flujo de trozos de 64 KiB.
fn tokio_util_stream<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    mut r: R,
) -> tokio_stream::wrappers::ReceiverStream<Result<Bytes, std::io::Error>> {
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match r.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if tx
                        .send(Ok(Bytes::copy_from_slice(&buf[..n])))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
    });
    tokio_stream::wrappers::ReceiverStream::new(rx)
}

/// `servePassthrough(src)`: WebDAV, con sus cabeceras y el rango de la petición.
async fn passthrough(
    url: &str,
    auth: Option<String>,
    range: Option<&str>,
    head: bool,
) -> Result<Resp, String> {
    let mut req = crate::http::client().get(url);
    if let Some(a) = auth {
        req = req.header("Authorization", a);
    }
    if let Some(r) = range {
        req = req.header("Range", r);
    }
    let r = req.send().await.map_err(|_| "fetch failed".to_string())?;
    let mut out = Resp::new(r.status().as_u16()).cors();
    let mut has_ranges = false;
    for h in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
    ] {
        if let Some(v) = r.headers().get(h).and_then(|v| v.to_str().ok()) {
            has_ranges |= h == "accept-ranges";
            out = out.h(h, v);
        }
    }
    if !has_ranges {
        out = out.h("accept-ranges", "bytes");
    }
    if head {
        return Ok(out);
    }
    Ok(out.body(Body::from_stream(r.bytes_stream())))
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

/// `serveStream(videoId)`.
async fn serve_stream(
    ctx: &Ctx,
    video_id: &str,
    range: Option<&str>,
    head: bool,
    meta: &Value,
) -> Result<Resp, String> {
    static ID: OnceLock<Regex> = OnceLock::new();
    if !re(&ID, r"^[A-Za-z0-9_-]{11}$").is_match(video_id) {
        return Ok(Resp::new(400).cors());
    }
    let max_kbps = match ctx.settings().get("streamQuality").as_str() {
        Some("low") => 64,
        Some("normal") => 96,
        Some("high") => 160,
        _ => 9999,
    };
    let enabled = js::truthy(&ctx.settings().get("sourceJioSaavn"));
    let mut stream = ctx.sources.override_stream(enabled, video_id, meta).await;
    if !js::truthy(&stream) {
        stream = ctx
            .host
            .yt_call(
                "resolveStream",
                vec![json!(video_id), json!({ "maxKbps": max_kbps })],
            )
            .await?;
    }
    ctx.sources.note_used(video_id, &stream);
    let size = num(&stream["size"]);
    let (start, end, partial) = parse_range(range, size);
    if start > end || start >= size {
        return Ok(Resp::new(416).cors().h(
            "Content-Range",
            format!("bytes */{}", js::to_display(&stream["size"])),
        ));
    }
    let mut r = Resp::new(if partial { 206 } else { 200 })
        .cors()
        .h("Content-Type", js::to_display(&stream["mime"]))
        .h("Accept-Ranges", "bytes")
        .h(
            "Content-Length",
            js::to_display(&js::num(end - start + 1.0)),
        );
    if partial {
        r = r.h(
            "Content-Range",
            format!(
                "bytes {}-{}/{}",
                js::to_display(&js::num(start)),
                js::to_display(&js::num(end)),
                js::to_display(&stream["size"])
            ),
        );
    }
    r = r.h("Cache-Control", "no-store");
    if head {
        return Ok(r);
    }
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    let ctx = ctx.clone();
    let id = video_id.to_owned();
    tokio::spawn(async move { pump(ctx, id, stream, start, end, max_kbps, tx).await });
    Ok(r.body(Body::from_stream(
        tokio_stream::wrappers::ReceiverStream::new(rx),
    )))
}

/// El bucle de `serveStream`: trozos con `Range`, cambio de cliente si una URL se rechaza, y
/// hasta 3 reintentos si falla la red. Se para cuando la interfaz cierra la conexión.
async fn pump(
    ctx: Ctx,
    video_id: String,
    mut stream: Value,
    start: f64,
    end: f64,
    max_kbps: u32,
    tx: mpsc::Sender<Result<Bytes, std::io::Error>>,
) {
    let mut pos = start;
    let (mut switches, mut net_retries) = (0u32, 0u32);
    let fail = |tx: &mpsc::Sender<Result<Bytes, std::io::Error>>| {
        let _ = tx.try_send(Err(std::io::Error::other("destroy")));
    };
    while pos <= end && !tx.is_closed() {
        let chunk = num(&stream["chunk"]).max(1.0);
        let chunk_end = (pos + chunk - 1.0).min(end);
        let mut req = crate::http::client().get(js::to_display(&stream["url"]));
        if let Some(h) = stream["headers"].as_object() {
            for (k, v) in h {
                req = req.header(k.as_str(), js::to_display(v));
            }
        }
        req = req.header(
            "Range",
            format!(
                "bytes={}-{}",
                js::to_display(&js::num(pos)),
                js::to_display(&js::num(chunk_end))
            ),
        );
        let r = match req.send().await {
            Ok(r) => r,
            Err(_) => {
                if tx.is_closed() {
                    return;
                }
                net_retries += 1;
                if net_retries <= 3 {
                    tokio::time::sleep(Duration::from_millis(400 * net_retries as u64)).await;
                    continue;
                }
                fail(&tx);
                return;
            }
        };
        if r.status().as_u16() != 206 {
            let status = r.status().as_u16();
            let _ = r.bytes().await;
            // switchClient: mismo formato desde otro cliente, desde el mismo byte.
            if tx.is_closed() || switches >= 3 {
                fail(&tx);
                return;
            }
            switches += 1;
            if stream["clientName"] == json!("JIOSAAVN") {
                ctx.sources.invalidate(&video_id);
                fail(&tx);
                return;
            }
            let _ = ctx
                .host
                .yt_call(
                    "markRefused",
                    vec![json!(video_id), stream["clientName"].clone()],
                )
                .await;
            eprintln!(
                "[proxy] {video_id}: HTTP {status} en {pos}/{}; cambiando de cliente",
                js::to_display(&stream["size"])
            );
            let next = ctx
                .host
                .yt_call(
                    "resolveStream",
                    vec![
                        json!(video_id),
                        json!({ "maxKbps": max_kbps, "fresh": true, "itag": stream["itag"] }),
                    ],
                )
                .await;
            match next {
                Ok(n) if n["size"] == stream["size"] => {
                    stream = n;
                    continue;
                }
                Ok(_) => {}
                Err(e) => eprintln!("[proxy] {e}"),
            }
            fail(&tx);
            return;
        }
        use futures_util::StreamExt as _;
        let mut body = r.bytes_stream();
        let mut broke = false;
        while let Some(part) = body.next().await {
            match part {
                Ok(b) => {
                    pos += b.len() as f64;
                    if tx.send(Ok(b)).await.is_err() {
                        return;
                    }
                }
                Err(_) => {
                    broke = true;
                    break;
                }
            }
        }
        if broke {
            if tx.is_closed() {
                return;
            }
            net_retries += 1;
            if net_retries > 3 {
                fail(&tx);
                return;
            }
        } else {
            net_retries = 0;
        }
    }
}

// ------------------------------------------------------------------ modo mock (src/mock.js)

/// `beatTrack(seconds, bpm, seed)`: un WAV de prueba con golpes, como el del mock.
fn beat_track(seconds: u32, bpm: f64, seed: u64) -> Vec<u8> {
    let rate = 22050u32;
    let n = (rate * seconds) as usize;
    let mut buf = Vec::with_capacity(44 + n * 2);
    buf.extend_from_slice(b"RIFF");
    buf.extend(((36 + n * 2) as u32).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend(16u32.to_le_bytes());
    buf.extend(1u16.to_le_bytes());
    buf.extend(1u16.to_le_bytes());
    buf.extend(rate.to_le_bytes());
    buf.extend((rate * 2).to_le_bytes());
    buf.extend(2u16.to_le_bytes());
    buf.extend(16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend(((n * 2) as u32).to_le_bytes());
    let mut x = vec![0f32; n];
    let rate_f = rate as f64;
    let beat = 60.0 / bpm;
    let lead = 1.0;
    let mut noise = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
        | 1;
    let mut rnd = move || {
        noise ^= noise << 13;
        noise ^= noise >> 7;
        noise ^= noise << 17;
        (noise >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut t, mut k) = (lead, 0u32);
    while t < seconds as f64 - 3.0 {
        let s = js::math_round(t * rate_f) as usize;
        let mut i = 0usize;
        while (i as f64) < rate_f * 0.15 && s + i < n {
            let fi = i as f64;
            let v = (if k % 4 == 0 { 0.9 } else { 0.6 })
                * (-fi / (rate_f * 0.03)).exp()
                * (2.0 * std::f64::consts::PI * (55.0 + 90.0 * (-fi / (rate_f * 0.01)).exp()) * fi
                    / rate_f)
                    .sin();
            x[s + i] += v as f32;
            i += 1;
        }
        let h = js::math_round((t + beat / 2.0) * rate_f) as usize;
        let mut i = 0usize;
        while (i as f64) < rate_f * 0.03 && h + i < n {
            x[h + i] +=
                (0.12 * (-(i as f64) / (rate_f * 0.005)).exp() * (rnd() * 2.0 - 1.0)) as f32;
            i += 1;
        }
        t += beat;
        k += 1;
    }
    let root = [220.0, 246.9, 261.6, 293.7, 329.6][(seed % 5) as usize];
    let from = js::math_round(lead * rate_f) as usize;
    let to = n.saturating_sub((rate_f * 3.0) as usize);
    for (i, v) in x.iter_mut().enumerate().take(to).skip(from) {
        let fi = i as f64;
        *v += (0.06 * (2.0 * std::f64::consts::PI * root * fi / rate_f).sin()
            + 0.04 * (2.0 * std::f64::consts::PI * root * 1.5 * fi / rate_f).sin())
            as f32;
    }
    for v in x {
        let s = js::math_round(v as f64 * 20000.0).clamp(-32767.0, 32767.0) as i16;
        buf.extend(s.to_le_bytes());
    }
    buf
}

fn beat_cache() -> &'static Mutex<std::collections::HashMap<u64, Bytes>> {
    static C: OnceLock<Mutex<std::collections::HashMap<u64, Bytes>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// `startProxy` de `src/mock.js`.
async fn mock(ctx: &Ctx, path: &str, headers: &HeaderMap) -> Result<Resp, String> {
    if let Some(r) = serve_visualizer(path) {
        return Ok(r);
    }
    if let Some(r) = serve_automix(path) {
        return Ok(r);
    }
    let (kind, id) = kind_id(path);
    let range = headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if kind == "plcover" {
        let p = ctx.playlists.cover_path(&id);
        return Ok(match std::fs::read(&p) {
            Ok(b) => Resp::new(200)
                .h("Content-Type", "image/jpeg")
                .h("Access-Control-Allow-Origin", "*")
                .body(b),
            Err(_) => Resp::new(404),
        });
    }
    static R: OnceLock<Regex> = OnceLock::new();
    let rx = re(&R, r"bytes=(\d*)-(\d*)");
    if kind == "local" {
        let Some(p) = ctx.local.path_for(&id).filter(|p| Path::new(p).exists()) else {
            return Ok(Resp::new(404));
        };
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let m = range.as_deref().and_then(|h| rx.captures(h));
        let start = m
            .as_ref()
            .and_then(|m| m.get(1))
            .map(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let end = m
            .as_ref()
            .and_then(|m| m.get(2))
            .map(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(size.saturating_sub(1));
        let data = std::fs::read(&p).map_err(|e| e.to_string())?;
        let slice = data
            .get(start as usize..=(end as usize).min(data.len().saturating_sub(1)))
            .unwrap_or_default()
            .to_vec();
        let mut r = Resp::new(if m.is_some() { 206 } else { 200 })
            .h("Access-Control-Allow-Origin", "*")
            .h("Content-Type", "audio/flac")
            .h("Accept-Ranges", "bytes")
            .h(
                "Content-Length",
                (end + 1).saturating_sub(start).to_string(),
            );
        if m.is_some() {
            r = r.h("Content-Range", format!("bytes {start}-{end}/{size}"));
        }
        return Ok(r.body(slice));
    }
    let digits: String = id.chars().filter(|c| c.is_ascii_digit()).collect();
    let seed = js::parse_int(if digits.is_empty() { "0" } else { &digits }).unwrap_or(0.0) as u64;
    let data = {
        let cached = beat_cache().lock().ok().and_then(|c| c.get(&seed).cloned());
        match cached {
            Some(d) => d,
            None => {
                let d = Bytes::from(beat_track(40, 118.0 + (seed % 5) as f64 * 3.0, seed));
                if let Ok(mut c) = beat_cache().lock() {
                    c.insert(seed, d.clone());
                }
                d
            }
        }
    };
    let m = range.as_deref().and_then(|h| rx.captures(h));
    let len = data.len() as u64;
    let start = m
        .as_ref()
        .and_then(|m| m.get(1))
        .map(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let end = m
        .as_ref()
        .and_then(|m| m.get(2))
        .map(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(len.saturating_sub(1));
    let slice =
        data.slice((start.min(len)) as usize..((end + 1).min(len)).max(start.min(len)) as usize);
    let mut r = Resp::new(if m.is_some() { 206 } else { 200 })
        .h("Access-Control-Allow-Origin", "*")
        .h("Content-Type", "audio/wav")
        .h("Accept-Ranges", "bytes")
        .h(
            "Content-Length",
            (end + 1).saturating_sub(start).to_string(),
        );
    if m.is_some() {
        r = r.h("Content-Range", format!("bytes {start}-{end}/{len}"));
    }
    Ok(r.body(slice))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_like_js() {
        assert_eq!(parse_range(None, 100.0), (0.0, 99.0, false));
        assert_eq!(parse_range(Some("bytes=10-"), 100.0), (10.0, 99.0, true));
        assert_eq!(parse_range(Some("bytes=10-500"), 100.0), (10.0, 99.0, true));
        assert_eq!(parse_range(Some("bytes=-30"), 100.0), (70.0, 99.0, true));
        assert_eq!(kind_id("/stream/abc?x"), ("stream".into(), "abc?x".into()));
        let w = beat_track(4, 120.0, 3);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 22050 * 4 * 2);
    }
}
