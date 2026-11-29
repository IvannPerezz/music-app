//! Lo que `fetch` de Node hace en las peticiones de los ports: seguir redirecciones, descomprimir,
//! decodificar el cuerpo como UTF-8 (sin BOM, sustituyendo lo no válido) y `r.json()` con los
//! números como los deja JS (dobles: los enteros de más de 2^53 pierden precisión).

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;

pub fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Una respuesta ya leída entera.
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub headers: reqwest::header::HeaderMap,
}

impl Response {
    /// `r.headers.get(name)`.
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    }
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// `r.text()`.
    pub fn text(&self) -> String {
        crate::media::utf8_pub(&self.body)
    }
    /// `r.json()`: `None` si no es JSON.
    pub fn json(&self) -> Option<Value> {
        serde_json::from_str::<Value>(&self.text())
            .ok()
            .map(js_numbers)
    }
}

/// GET con cabeceras y un tiempo máximo para todo (cabeceras y cuerpo), como un `AbortController`.
pub async fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Option<Response> {
    let mut req = client().get(url).timeout(timeout);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let r = req.send().await.ok()?;
    let status = r.status().as_u16();
    let headers = r.headers().clone();
    let body = r.bytes().await.ok()?.to_vec();
    Some(Response {
        status,
        body,
        headers,
    })
}

/// POST con cuerpo. Sin tiempo máximo propio (como `fetch` sin `signal`): el del cliente, 60 s.
pub async fn post(url: &str, headers: &[(&str, &str)], body: String) -> Option<Response> {
    let mut req = client()
        .post(url)
        .timeout(Duration::from_secs(60))
        .body(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let r = req.send().await.ok()?;
    let status = r.status().as_u16();
    let headers = r.headers().clone();
    let body = r.bytes().await.ok()?.to_vec();
    Some(Response {
        status,
        body,
        headers,
    })
}

/// Los enteros que JS no puede guardar exactos pasan a doble, como al hacer `JSON.parse`.
pub fn js_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => {
            let big = n.as_u64().is_some_and(|u| u > (1u64 << 53))
                || n.as_i64().is_some_and(|i| i < -(1i64 << 53));
            if big {
                n.as_f64()
                    .and_then(serde_json::Number::from_f64)
                    .map(Value::Number)
                    .unwrap_or(Value::Null)
            } else {
                Value::Number(n)
            }
        }
        Value::Array(a) => Value::Array(a.into_iter().map(js_numbers).collect()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, js_numbers(v))).collect()),
        v => v,
    }
}

/// `new URLSearchParams(entries).toString()` (application/x-www-form-urlencoded).
pub fn qs(pairs: &[(&str, Value)]) -> String {
    let enc = |s: &str| -> String {
        let mut out = String::new();
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                    out.push(b as char)
                }
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    };
    pairs
        .iter()
        // `v !== undefined && v !== null && v !== ''`
        .filter(|(_, v)| !v.is_null() && v.as_str() != Some(""))
        .map(|(k, v)| format!("{}={}", enc(k), enc(&crate::js::to_display(v))))
        .collect::<Vec<_>>()
        .join("&")
}

/// `encodeURIComponent(s)`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn qs_like_urlsearchparams() {
        let q = qs(&[
            ("track_name", json!("Ñu & co/x")),
            ("d", json!(213)),
            ("al", json!("")),
            ("n", Value::Null),
            ("s", json!("a b*c~")),
        ]);
        assert_eq!(q, "track_name=%C3%91u+%26+co%2Fx&d=213&s=a+b*c%7E");
        assert_eq!(encode_uri_component("a b/ñ~'"), "a%20b%2F%C3%B1~'");
        assert_eq!(
            js_numbers(json!(9007199254740993u64)),
            json!(9007199254740992.0)
        );
    }
}
