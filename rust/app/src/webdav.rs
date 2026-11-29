//! Port de `src/sources/webdav.js`: servidores WebDAV (Nextcloud, NAS…) como fuente de música.
//! Las contraseñas se guardan con `os_crypt`, igual que `safeStorage` (ADR-018).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::{collate, i18n, js, os_crypt};

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    // INFALLIBLE: expresiones fijas de este archivo, comprobadas por los tests.
    cell.get_or_init(|| {
        Regex::new(src).unwrap_or_else(|_| Regex::new("$^").unwrap_or_else(|_| unreachable!()))
    })
}

fn is_audio(name: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"(?i-u:\.(mp3|m4a|mp4|aac|flac|ogg|opus|wav|webm|weba|alac|wma))\z",
    )
    .is_match(name)
}

fn is_cover(name: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"\A(?i-u:(cover|folder|front|album|artwork)\.(jpe?g|png|webp))\z",
    )
    .is_match(name)
}

/// `decodeURIComponent(s)`. `Err("URI malformed")` donde JS lanza.
fn decode_uri_component(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or("URI malformed")?;
            out.push(hex);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "URI malformed".to_string())
}

/// `new URL(u).pathname`.
fn pathname(u: &str) -> Result<String, String> {
    url::Url::parse(u)
        .map(|x| x.path().to_owned())
        .map_err(|_| "Invalid URL".to_string())
}

/// `nameOf(u)`.
fn name_of(u: &str) -> Result<String, String> {
    let p = pathname(u)?;
    let p = p.strip_suffix('/').unwrap_or(&p);
    decode_uri_component(p.rsplit('/').next().unwrap_or_default())
}

fn sha15(s: &str) -> String {
    Sha1::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()[..15]
        .to_owned()
}

struct Item {
    url: String,
    is_dir: bool,
}

#[derive(Default)]
struct State {
    index_file: PathBuf,
    servers_file: PathBuf,
    by_id: Map<String, Value>,
    servers: Vec<Value>,
    seq: u32,
}

pub struct WebDav {
    user_data: PathBuf,
    state: Mutex<State>,
    scan_lock: tokio::sync::Mutex<()>,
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

impl WebDav {
    /// `init(userData)`.
    pub fn load(user_data: &Path) -> Self {
        let index_file = user_data.join("webdav-index.json");
        let servers_file = user_data.join("webdav-servers.json");
        let mut by_id = Map::new();
        if let Some(Value::Array(a)) = std::fs::read_to_string(&index_file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
        {
            for e in a {
                if let Some(id) = e["track"]["id"].as_str() {
                    by_id.insert(id.to_owned(), e.clone());
                }
            }
        }
        let servers = match std::fs::read_to_string(&servers_file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
        {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        Self {
            user_data: user_data.to_path_buf(),
            state: Mutex::new(State {
                index_file,
                servers_file,
                by_id,
                servers,
                seq: 0,
            }),
            scan_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn enc(&self, s: &str) -> String {
        match os_crypt::encrypt(&self.user_data, s) {
            Some(b) => STANDARD.encode(b),
            None => format!("plain:{}", STANDARD.encode(s)),
        }
    }

    fn dec(&self, s: &Value) -> String {
        let Some(s) = s.as_str().filter(|s| !s.is_empty()) else {
            return String::new();
        };
        if let Some(p) = s.strip_prefix("plain:") {
            return STANDARD
                .decode(p)
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
        }
        STANDARD
            .decode(s)
            .ok()
            .and_then(|b| os_crypt::decrypt(&self.user_data, &b))
            .unwrap_or_default()
    }

    fn save_servers(st: &State) {
        let _ = std::fs::write(
            &st.servers_file,
            json_one_space(&Value::Array(st.servers.clone())),
        );
    }

    fn save_index(st: &State) {
        let _ = std::fs::write(
            &st.index_file,
            Value::Array(st.by_id.values().cloned().collect()).to_string(),
        );
    }

    /// `listServers()`.
    pub fn list_servers(&self) -> Value {
        let st = self.st();
        let out: Vec<Value> = st
            .servers
            .iter()
            .map(|s| {
                let mut m = s.as_object().cloned().unwrap_or_default();
                m.shift_remove("passEnc");
                let n = st
                    .by_id
                    .values()
                    .filter(|e| e["serverId"] == s["id"])
                    .count();
                m.insert("tracks".into(), json!(n));
                Value::Object(m)
            })
            .collect();
        Value::Array(out)
    }

    fn auth_headers(&self, server: &Value) -> Option<String> {
        if !js::truthy(&server["user"]) {
            return None;
        }
        let pair = format!(
            "{}:{}",
            js::to_display(&server["user"]),
            self.dec(&server["passEnc"])
        );
        Some(format!("Basic {}", STANDARD.encode(pair)))
    }

    /// `addServer({ url, user, pass, label })`.
    pub fn add_server(&self, cfg: &Value, lang: &str) -> Result<Value, String> {
        let raw = if js::truthy(&cfg["url"]) {
            js::to_display(&cfg["url"])
        } else {
            String::new()
        };
        let mut url = js::trim(&raw).to_owned();
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(i18n::tr(
                lang,
                "La dirección debe empezar por http:// o https://",
                None,
            ));
        }
        if !url.ends_with('/') {
            url.push('/');
        }
        let pass_enc = if js::truthy(&cfg["pass"]) {
            self.enc(&js::to_display(&cfg["pass"]))
        } else {
            String::new()
        };
        let label = if js::truthy(&cfg["label"]) {
            cfg["label"].clone()
        } else {
            let u = url::Url::parse(&url).map_err(|_| "Invalid URL".to_string())?;
            let host = match (u.host_str(), u.port()) {
                (Some(h), Some(p)) => format!("{h}:{p}"),
                (Some(h), None) => h.to_owned(),
                _ => String::new(),
            };
            json!(host)
        };
        let mut st = self.st();
        let rid = if std::env::var_os("BITCHORD_TEST_SEQ_IDS").is_some() {
            st.seq += 1;
            format!("{:08}", st.seq)
        } else {
            let mut b = [0u8; 4];
            use aes_gcm::aead::rand_core::RngCore as _;
            aes_gcm::aead::OsRng.fill_bytes(&mut b);
            b.iter().map(|x| format!("{x:02x}")).collect()
        };
        let id = format!("w{rid}");
        let user = if js::truthy(&cfg["user"]) {
            cfg["user"].clone()
        } else {
            json!("")
        };
        st.servers.push(
            json!({ "id": id, "url": url, "user": user, "passEnc": pass_enc, "label": label }),
        );
        Self::save_servers(&st);
        Ok(json!(id))
    }

    /// `removeServer(id)`.
    pub fn remove_server(&self, id: &Value) {
        let mut st = self.st();
        st.servers.retain(|s| &s["id"] != id);
        st.by_id.retain(|_, e| &e["serverId"] != id);
        Self::save_servers(&st);
        Self::save_index(&st);
    }

    /// `propfind(server, url)`.
    async fn propfind(&self, server: &Value, url: &str, lang: &str) -> Result<Vec<Item>, String> {
        let parsed = url::Url::parse(url).map_err(|_| format!("Failed to parse URL from {url}"))?;
        let method = reqwest::Method::from_bytes(b"PROPFIND").map_err(|e| e.to_string())?;
        let mut req = crate::http::client().request(method, parsed);
        if let Some(a) = self.auth_headers(server) {
            req = req.header("Authorization", a);
        }
        req = req
            .header("Depth", "1")
            .header("Content-Type", "application/xml")
            .body(r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#);
        let r = req.send().await.map_err(|_| "fetch failed".to_string())?;
        let status = r.status().as_u16();
        if status == 401 {
            return Err(i18n::tr(lang, "Usuario o contraseña incorrectos", None));
        }
        if status != 207 {
            return Err(i18n::tr(
                lang,
                "El servidor respondió HTTP {status} (¿es una dirección WebDAV?)",
                Some(&[("status", status.to_string())]),
            ));
        }
        let xml = crate::media::utf8_pub(&r.bytes().await.map_err(|_| "fetch failed".to_string())?);
        static RESP: OnceLock<Regex> = OnceLock::new();
        static HREF: OnceLock<Regex> = OnceLock::new();
        static COLL: OnceLock<Regex> = OnceLock::new();
        let resp = re(
            &RESP,
            r"(?:<(?:[A-Za-z0-9_]+:)?(?i-u:response)(?-u:\b)[^>]*>)((?s:.)*?)(?:</(?:[A-Za-z0-9_]+:)?(?i-u:response)>)",
        );
        let href = re(
            &HREF,
            r"<(?:[A-Za-z0-9_]+:)?(?i-u:href)[^>]*>((?s:.)*?)</(?:[A-Za-z0-9_]+:)?(?i-u:href)>",
        );
        let coll = re(
            &COLL,
            r"<(?:[A-Za-z0-9_]+:)?(?i-u:collection)[\s\x{FEFF}]*/?>",
        );
        let base = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
        let mut out = Vec::new();
        for m in resp.captures_iter(&xml) {
            let body = m.get(1).map(|x| x.as_str()).unwrap_or_default();
            let Some(h) = href
                .captures(body)
                .and_then(|c| c.get(1))
                .map(|x| js::trim(x.as_str()).to_owned())
            else {
                continue;
            };
            if h.is_empty() {
                continue;
            }
            let abs = base
                .join(&h.replace("&amp;", "&"))
                .map_err(|_| "Invalid URL".to_string())?;
            out.push(Item {
                url: abs.to_string(),
                is_dir: coll.is_match(body),
            });
        }
        Ok(out)
    }

    /// `test({ url, user, pass })`.
    pub async fn test(&self, cfg: &Value, lang: &str) -> Result<Value, String> {
        let url = match &cfg["url"] {
            Value::String(s) => s.clone(),
            Value::Null => {
                return Err("Cannot read properties of undefined (reading 'endsWith')".into())
            }
            _ => return Err("url.endsWith is not a function".into()),
        };
        let url = if url.ends_with('/') {
            url
        } else {
            format!("{url}/")
        };
        let pass_enc = if js::truthy(&cfg["pass"]) {
            self.enc(&js::to_display(&cfg["pass"]))
        } else {
            String::new()
        };
        let server = json!({ "url": url, "user": cfg.get("user").cloned().unwrap_or(Value::Null), "passEnc": pass_enc });
        let items = self.propfind(&server, &url, lang).await?;
        Ok(json!({ "ok": true, "entries": items.len() as i64 - 1 }))
    }

    /// `trackFromPath(server, fileUrl, coverUrl)`.
    fn track_from_path(
        server: &Value,
        file_url: &str,
        cover_url: Option<&str>,
    ) -> Result<Value, String> {
        static NUM: OnceLock<Regex> = OnceLock::new();
        static DASH: OnceLock<Regex> = OnceLock::new();
        static EXT: OnceLock<Regex> = OnceLock::new();
        let decoded = decode_uri_component(&pathname(file_url)?)?;
        let mut segs: Vec<&str> = decoded.split('/').filter(|s| !s.is_empty()).collect();
        let file = segs.pop().unwrap_or_default().to_owned();
        let album = segs.last().map(|s| s.to_string()).unwrap_or_default();
        let artist_dir = if segs.len() > 1 {
            segs[segs.len() - 2].to_owned()
        } else {
            String::new()
        };
        let mut base = re(&EXT, r"\.[^.]+\z").replace(&file, "").into_owned();
        let mut track_no = 0f64;
        let num = re(
            &NUM,
            r"\A(\d{1,3})[\s\x{FEFF}._-]+([^\n\r\x{2028}\x{2029}]*)\z",
        );
        if let Some(c) = num.captures(&base.clone()) {
            track_no = c[1].parse::<f64>().unwrap_or(0.0);
            base = c[2].to_owned();
        }
        let (mut artist, mut title) = (artist_dir, base.clone());
        let dash = re(
            &DASH,
            r"\A([^\n\r\x{2028}\x{2029}]+?)[\s\x{FEFF}]+-[\s\x{FEFF}]+([^\n\r\x{2028}\x{2029}]+)\z",
        );
        if let Some(c) = dash.captures(&base) {
            artist = c[1].to_owned();
            title = c[2].to_owned();
        }
        let id = format!("W{}", sha15(file_url));
        let title = js::trim(&title).to_owned();
        let artist = if artist.is_empty() {
            js::to_display(&server["label"])
        } else {
            artist
        };
        Ok(json!({
            "serverId": server["id"], "url": file_url, "coverUrl": cover_url,
            "track": {
                "kind": "track", "id": id, "local": true, "remote": true, "source": "webdav",
                "title": if title.is_empty() { file } else { title },
                "artists": [{ "name": js::trim(&artist), "id": null }],
                "album": if album.is_empty() { Value::Null } else { json!({ "id": null, "name": album }) },
                "duration": 0, "trackNo": js::num(track_no),
                "thumb": if cover_url.is_some() { json!(format!("/webdavcover/{id}")) } else { Value::Null },
            },
        }))
    }

    /// `scan(onProgress)`. Mientras hay uno en marcha, se espera a ese (como `return scanning`).
    pub async fn scan(&self, lang: &str, progress: impl Fn(usize)) -> Result<Vec<Value>, String> {
        let Ok(_guard) = self.scan_lock.try_lock() else {
            let _wait = self.scan_lock.lock().await;
            return Ok(self.tracks());
        };
        let servers = self.st().servers.clone();
        let mut seen: Vec<String> = Vec::new();
        let mut count = 0usize;
        for server in &servers {
            let mut queue: std::collections::VecDeque<(String, u32)> =
                std::collections::VecDeque::from([(js::to_display(&server["url"]), 0)]);
            let mut visited: Vec<String> = Vec::new();
            while count < 20000 {
                let Some((url, depth)) = queue.pop_front() else {
                    break;
                };
                if visited.contains(&url) {
                    continue;
                }
                visited.push(url.clone());
                let items = match self.propfind(server, &url, lang).await {
                    Ok(i) => i,
                    Err(e) => {
                        eprintln!("[webdav] {url} {e}");
                        continue;
                    }
                };
                let me = url.strip_suffix('/').unwrap_or(&url).to_owned();
                let entries: Vec<&Item> = items
                    .iter()
                    .filter(|i| i.url.strip_suffix('/').unwrap_or(&i.url) != me)
                    .collect();
                let mut cover: Option<&str> = None;
                for e in &entries {
                    if !e.is_dir && is_cover(&name_of(&e.url)?) {
                        cover = Some(&e.url);
                        break;
                    }
                }
                for e in &entries {
                    if e.is_dir {
                        if depth < 8 {
                            queue.push_back((
                                if e.url.ends_with('/') {
                                    e.url.clone()
                                } else {
                                    format!("{}/", e.url)
                                },
                                depth + 1,
                            ));
                        }
                        continue;
                    }
                    if !is_audio(&name_of(&e.url)?) {
                        continue;
                    }
                    let t = Self::track_from_path(server, &e.url, cover)?;
                    let id = t["track"]["id"].as_str().unwrap_or_default().to_owned();
                    seen.push(id.clone());
                    {
                        let mut st = self.st();
                        if !st.by_id.contains_key(&id) {
                            st.by_id.insert(id, t);
                        }
                    }
                    count += 1;
                    if count.is_multiple_of(50) {
                        progress(count);
                    }
                }
            }
        }
        {
            let mut st = self.st();
            st.by_id.retain(|k, _| seen.contains(k));
            Self::save_index(&st);
        }
        Ok(self.tracks())
    }

    /// `tracks()`.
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
                    let d = a["trackNo"].as_f64().unwrap_or(f64::NAN)
                        - b["trackNo"].as_f64().unwrap_or(f64::NAN);
                    d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| collate::compare(&s(a, "/title"), &s(b, "/title")))
        });
        v
    }

    /// `source(id, cover)`: URL y cabeceras para el proxy.
    pub fn source(&self, id: &str, cover: bool) -> Option<(String, Option<String>)> {
        let (e, server) = {
            let st = self.st();
            let e = st.by_id.get(id)?.clone();
            let server = st
                .servers
                .iter()
                .find(|s| s["id"] == e["serverId"])?
                .clone();
            (e, server)
        };
        let url = if cover { &e["coverUrl"] } else { &e["url"] };
        let url = url.as_str().filter(|u| !u.is_empty())?.to_owned();
        Some((url, self.auth_headers(&server)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths_like_js() {
        assert!(is_audio("x.FLAC") && is_audio("a.b.opus") && !is_audio("a.txt"));
        assert!(is_cover("cover.JPG") && is_cover("Folder.png") && !is_cover("my cover.jpg"));
        assert_eq!(decode_uri_component("Ca%C3%B1%20x").as_deref(), Ok("Cañ x"));
        assert!(decode_uri_component("%E0%A4%A").is_err());
        let server = json!({ "id": "w1", "label": "NAS" });
        let t = WebDav::track_from_path(
            &server,
            "http://h/dav/Lúa%20Vega/Álbum/03%20-%20Otro%20-%20Título.ogg",
            None,
        )
        .unwrap_or(Value::Null);
        assert_eq!(t["track"]["trackNo"], json!(3));
        assert_eq!(t["track"]["artists"][0]["name"], json!("Otro"));
        assert_eq!(t["track"]["title"], json!("Título"));
        assert_eq!(t["track"]["album"]["name"], json!("Álbum"));
        let t = WebDav::track_from_path(&server, "http://h/x.mp3", None).unwrap_or(Value::Null);
        assert_eq!(t["track"]["artists"][0]["name"], json!("NAS"));
        assert_eq!(t["track"]["album"], Value::Null);
    }
}
