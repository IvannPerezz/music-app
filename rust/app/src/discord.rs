//! Port de `src/discord.js`: Rich Presence por la tubería local de Discord («Escuchando BitChord»).
//! Un solo hilo de fondo tiene la conexión; `set_enabled` y `update` le mandan órdenes en orden.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::js;

const CLIENT_ID: &str = "1557508206761091182";

fn pipe_path(i: u32) -> String {
    let prefix = std::env::var("BITCHORD_DISCORD_PIPE").unwrap_or_else(|_| "discord-ipc-".into());
    format!(r"\\?\pipe\{prefix}{i}")
}

fn frame(op: i32, data: &Value) -> Vec<u8> {
    let json = data.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + json.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(json.len() as i32).to_le_bytes());
    out.extend(json);
    out
}

enum Cmd {
    Enable(bool),
    Update(Value),
}

/// El estado compartido con el hilo de la conexión.
pub struct Discord {
    tx: OnceLock<mpsc::UnboundedSender<Cmd>>,
    enabled: Mutex<bool>,
}

impl Default for Discord {
    fn default() -> Self {
        Self {
            tx: OnceLock::new(),
            enabled: Mutex::new(false),
        }
    }
}

impl Discord {
    fn sender(&self) -> &mpsc::UnboundedSender<Cmd> {
        self.tx.get_or_init(|| {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(run(rx));
            tx
        })
    }

    /// `setEnabled(on)`.
    pub fn set_enabled(&self, on: bool) {
        if let Ok(mut e) = self.enabled.lock() {
            *e = on;
        }
        let _ = self.sender().send(Cmd::Enable(on));
    }

    /// `update(st)`.
    pub fn update(&self, st: &Value) {
        if !self.enabled.lock().map(|e| *e).unwrap_or(false) {
            return;
        }
        let _ = self.sender().send(Cmd::Update(activity(st)));
    }
}

/// La actividad de `update(st)` (`null` si no suena nada).
fn activity(st: &Value) -> Value {
    let t = &st["track"];
    if !(js::truthy(t) && js::truthy(&st["playing"])) {
        return Value::Null;
    }
    let now = js::now_ms();
    let s = |v: &Value| {
        if js::truthy(v) {
            js::to_display(v)
        } else {
            String::new()
        }
    };
    let artists: Vec<String> = t["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            if a["name"].is_null() {
                String::new()
            } else {
                js::to_display(&a["name"])
            }
        })
        .collect();
    let artists = artists.join(", ");
    let title = js::slice_utf16(&s(&t["title"]), 128);
    let mut a = Map::new();
    a.insert("type".into(), json!(2));
    a.insert(
        "details".into(),
        json!(if title.is_empty() {
            "BitChord".to_owned()
        } else {
            title
        }),
    );
    a.insert(
        "state".into(),
        json!(js::slice_utf16(
            if artists.is_empty() {
                "BitChord"
            } else {
                &artists
            },
            128
        )),
    );
    let duration = st["duration"].as_f64().unwrap_or(f64::NAN);
    if duration != 0.0 && !duration.is_nan() {
        let pos = st["position"].as_f64().unwrap_or(f64::NAN);
        a.insert("timestamps".into(), json!({ "start": js::num(js::math_round(now - pos * 1000.0)), "end": js::num(js::math_round(now + (duration - pos) * 1000.0)) }));
    }
    let thumb = s(&t["thumb"]);
    let large_text = [&t["album"]["name"], &t["title"]]
        .into_iter()
        .map(s)
        .find(|x| !x.is_empty())
        .unwrap_or_default();
    a.insert("assets".into(), json!({ "large_image": if thumb.starts_with("https:") { thumb } else { "logo".into() }, "large_text": js::slice_utf16(&large_text, 128) }));
    if !js::truthy(&t["local"]) {
        let id = if t.get("id").is_none() {
            "undefined".into()
        } else {
            js::to_display(&t["id"])
        };
        a.insert("buttons".into(), json!([{ "label": "Escuchar en YouTube Music", "url": format!("https://music.youtube.com/watch?v={id}") }]));
    }
    a.insert("instance".into(), json!(false));
    Value::Object(a)
}

fn set_activity(activity: &Value) -> Vec<u8> {
    let nonce = format!("{}{}", js::now_ms(), rand_fraction());
    frame(
        1,
        &json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": activity }, "nonce": nonce }),
    )
}

/// `Math.random()` como texto («0.…»), solo para el nonce.
fn rand_fraction() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("0.{n}")
}

type Pipe = tokio::net::windows::named_pipe::NamedPipeClient;

/// `tryConnect()`: la primera tubería de 0 a 9 que responda, con el saludo.
async fn connect() -> Option<Pipe> {
    for i in 0..10 {
        if let Ok(mut p) = tokio::net::windows::named_pipe::ClientOptions::new().open(pipe_path(i))
        {
            if p.write_all(&frame(0, &json!({ "v": 1, "client_id": CLIENT_ID })))
                .await
                .is_ok()
            {
                return Some(p);
            }
        }
    }
    None
}

/// Lee un mensaje `(op, json)`.
async fn read_frame(p: &mut Pipe) -> Option<(i32, Value)> {
    let mut h = [0u8; 8];
    p.read_exact(&mut h).await.ok()?;
    let op = i32::from_le_bytes([h[0], h[1], h[2], h[3]]);
    let len = i32::from_le_bytes([h[4], h[5], h[6], h[7]]).max(0) as usize;
    let mut body = vec![0u8; len];
    p.read_exact(&mut body).await.ok()?;
    Some((op, serde_json::from_slice(&body).unwrap_or(json!({}))))
}

/// El bucle de la conexión: mismo comportamiento que las variables `sock`, `ready`, `pending` y el
/// reintento a los 15 s de `src/discord.js`.
async fn run(mut rx: mpsc::UnboundedReceiver<Cmd>) {
    let mut enabled = false;
    let mut pipe: Option<Pipe> = None;
    let mut ready = false;
    let mut pending = Value::Null;
    let mut retry_at: Option<tokio::time::Instant> = None;
    loop {
        // Esperar una orden, un mensaje de Discord o el reintento.
        let next_retry = retry_at;
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { return };
                match cmd {
                    Cmd::Enable(true) => {
                        enabled = true;
                        if pipe.is_none() {
                            pipe = connect().await;
                            if pipe.is_none() { retry_at = Some(tokio::time::Instant::now() + Duration::from_secs(15)); }
                        }
                    }
                    Cmd::Enable(false) => {
                        enabled = false;
                        retry_at = None;
                        if let (Some(p), true) = (pipe.as_mut(), ready) {
                            let _ = p.write_all(&set_activity(&Value::Null)).await;
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        pipe = None;
                        ready = false;
                    }
                    Cmd::Update(a) => {
                        pending = a;
                        if ready {
                            if let Some(p) = pipe.as_mut() {
                                let _ = p.write_all(&set_activity(&pending)).await;
                            }
                        } else if enabled && pipe.is_none() {
                            pipe = connect().await;
                            if pipe.is_none() && retry_at.is_none() { retry_at = Some(tokio::time::Instant::now() + Duration::from_secs(15)); }
                        }
                    }
                }
            }
            msg = async { match pipe.as_mut() { Some(p) => read_frame(p).await, None => std::future::pending().await } } => {
                match msg {
                    Some((1, m)) if m["evt"] == "READY" => {
                        ready = true;
                        if let Some(p) = pipe.as_mut() {
                            if !pending.is_null() {
                                let _ = p.write_all(&set_activity(&pending)).await;
                            }
                        }
                    }
                    Some((2, _)) | None => {
                        // Cerrada (o Discord pidió cerrar): reintento a los 15 s.
                        pipe = None;
                        ready = false;
                        if enabled && retry_at.is_none() { retry_at = Some(tokio::time::Instant::now() + Duration::from_secs(15)); }
                    }
                    Some((_, m)) => {
                        if m["evt"] == "ERROR" { eprintln!("[discord] {}", m["data"]["message"]); }
                    }
                }
            }
            _ = async { match next_retry { Some(t) => tokio::time::sleep_until(t).await, None => std::future::pending().await } } => {
                retry_at = None;
                if enabled && pipe.is_none() {
                    pipe = connect().await;
                    if pipe.is_none() { retry_at = Some(tokio::time::Instant::now() + Duration::from_secs(15)); }
                }
            }
        }
    }
}
