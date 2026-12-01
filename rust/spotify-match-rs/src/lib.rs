//! JS bindings for `src/spotify-match.js`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;
pub mod utf16;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `norm`.
#[napi(js_name = "norm")]
pub fn norm(s: String) -> napi::Result<String> {
    run(move || {
        let s = crate::js::from_json(&s)?;
        let out = port::norm(s)?;
        crate::js::to_json(&out)
    })
}

/// `similarity`.
#[napi(js_name = "similarity")]
pub fn similarity(a: String, b: String) -> napi::Result<String> {
    run(move || {
        let a = crate::js::from_json(&a)?;
        let b = crate::js::from_json(&b)?;
        let out = port::similarity(a, b)?;
        crate::js::to_json(&out)
    })
}

/// `artistScore`.
#[napi(js_name = "artistScore")]
pub fn artist_score(spotify_artist: String, yt_artists: String) -> napi::Result<String> {
    run(move || {
        let spotify_artist = crate::js::from_json(&spotify_artist)?;
        let yt_artists = crate::js::from_json(&yt_artists)?;
        let out = port::artist_score(spotify_artist, yt_artists)?;
        crate::js::to_json(&out)
    })
}

/// `score`.
#[napi(js_name = "score")]
pub fn score(src: String, cand: String) -> napi::Result<String> {
    run(move || {
        let src = crate::js::from_json(&src)?;
        let cand = crate::js::from_json(&cand)?;
        let out = port::score(src, cand)?;
        crate::js::to_json(&out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| *w.borrow_mut() = Some((input, output, len)));
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_NORM_0: wire::Schema = wire::Schema::Dyn;
static S_NORM_OUT: wire::Schema = wire::Schema::Dyn;

/// `norm` over the binary wire.
#[napi(js_name = "normWire")]
pub fn norm_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let s: serde_json::Value = wire::read_value(r, &S_NORM_0)?;
        let out = &port::norm(s)?;
        wire::write_value(w, out, &S_NORM_OUT)?;
        Ok(())
    })
}

static S_SIMILARITY_0: wire::Schema = wire::Schema::Dyn;
static S_SIMILARITY_1: wire::Schema = wire::Schema::Dyn;
static S_SIMILARITY_OUT: wire::Schema = wire::Schema::Dyn;

/// `similarity` over the binary wire.
#[napi(js_name = "similarityWire")]
pub fn similarity_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let a: serde_json::Value = wire::read_value(r, &S_SIMILARITY_0)?;
        let b: serde_json::Value = wire::read_value(r, &S_SIMILARITY_1)?;
        let out = &port::similarity(a, b)?;
        wire::write_value(w, out, &S_SIMILARITY_OUT)?;
        Ok(())
    })
}

static S_ARTIST_SCORE_0: wire::Schema = wire::Schema::Dyn;
static S_ARTIST_SCORE_1: wire::Schema = wire::Schema::Dyn;
static S_ARTIST_SCORE_OUT: wire::Schema = wire::Schema::Dyn;

/// `artistScore` over the binary wire.
#[napi(js_name = "artistScoreWire")]
pub fn artist_score_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let spotify_artist: serde_json::Value = wire::read_value(r, &S_ARTIST_SCORE_0)?;
        let yt_artists: serde_json::Value = wire::read_value(r, &S_ARTIST_SCORE_1)?;
        let out = &port::artist_score(spotify_artist, yt_artists)?;
        wire::write_value(w, out, &S_ARTIST_SCORE_OUT)?;
        Ok(())
    })
}

static S_SCORE_0: wire::Schema = wire::Schema::Dyn;
static S_SCORE_1: wire::Schema = wire::Schema::Dyn;
static S_SCORE_OUT: wire::Schema = wire::Schema::Dyn;

/// `score` over the binary wire.
#[napi(js_name = "scoreWire")]
pub fn score_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let src: serde_json::Value = wire::read_value(r, &S_SCORE_0)?;
        let cand: serde_json::Value = wire::read_value(r, &S_SCORE_1)?;
        let out = &port::score(src, cand)?;
        wire::write_value(w, out, &S_SCORE_OUT)?;
        Ok(())
    })
}
