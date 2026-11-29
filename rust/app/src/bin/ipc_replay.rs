//! Reproduce las llamadas IPC grabadas (ADR-024) contra el backend de Rust.
//!
//! `ipc-replay [carpeta-o-archivos.jsonl...]` (por defecto `rust/app-cases/ipc`). Para cada canal
//! portado, la respuesta de Rust tiene que ser el mismo valor JSON que la grabada (ADR-007: el
//! orden de las claves no cuenta). Los canales sin portar cuentan como fallback. Sale con 1 si
//! algún canal portado no coincide.
//!
//! Cada archivo se reproduce con su propia carpeta de datos vacía y en modo mock, como
//! `tests/smoke.mjs`, y en el orden grabado, porque los canales con estado (`settings-set`)
//! cambian lo que responden los siguientes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bitchord::{dispatch, is_ported, Ctx};
use serde_json::Value;

#[derive(Default)]
struct Stat {
    calls: usize,
    matched: usize,
    first_diff: Option<String>,
}

fn files(args: &[String]) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = if args.is_empty() {
        vec![Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("app-cases")
            .join("ipc")]
    } else {
        args.iter().map(PathBuf::from).collect()
    };
    let mut out = Vec::new();
    for r in roots {
        if r.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&r) {
                let mut v: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
                    .collect();
                v.sort();
                out.extend(v);
            }
        } else {
            out.push(r);
        }
    }
    out
}

/// Primera diferencia entre dos valores, como ruta JSON (`$.data.sidebar[3].on`).
fn first_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => {
                        if let Some(d) = first_diff(v, w, &format!("{path}.{k}")) {
                            return Some(d);
                        }
                    }
                    None => return Some(format!("{path}.{k}: falta en Rust")),
                }
            }
            y.keys()
                .find(|k| !x.contains_key(*k))
                .map(|k| format!("{path}.{k}: sobra en Rust"))
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!(
                    "{path}: {} elementos grabados, {} en Rust",
                    x.len(),
                    y.len()
                ));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (v, w))| first_diff(v, w, &format!("{path}[{i}]")))
        }
        _ if a == b => None,
        _ => Some(format!("{path}: grabado {a}, Rust {b}")),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stats: BTreeMap<String, Stat> = BTreeMap::new();
    let mut total = 0usize;
    for file in files(&args) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            eprintln!("no se pudo leer {}", file.display());
            continue;
        };
        let dir = std::env::temp_dir().join(format!("bitchord-replay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let ctx = Ctx::with_user_data(&dir, true);
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(rec) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let ch = rec["ch"].as_str().unwrap_or_default().to_string();
            let call_args: Vec<Value> = rec["args"].as_array().cloned().unwrap_or_default();
            total += 1;
            let st = stats.entry(ch.clone()).or_default();
            st.calls += 1;
            if !is_ported(&ch) {
                continue;
            }
            let got = dispatch(&ctx, &ch, &call_args).await;
            match first_diff(&rec["res"], &got, "$") {
                None => st.matched += 1,
                Some(d) => {
                    st.first_diff.get_or_insert(d);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    let ported: Vec<_> = stats.iter().filter(|(c, _)| is_ported(c)).collect();
    let fallback_calls: usize = stats
        .iter()
        .filter(|(c, _)| !is_ported(c))
        .map(|(_, s)| s.calls)
        .sum();
    let mut failed = false;
    println!("Canales portados:");
    for (ch, s) in &ported {
        let ok = s.matched == s.calls;
        failed |= !ok;
        println!(
            "  {} {ch}: {}/{}{}",
            if ok { "OK " } else { "MAL" },
            s.matched,
            s.calls,
            s.first_diff
                .as_ref()
                .map(|d| format!("  ({d})"))
                .unwrap_or_default()
        );
    }
    let pending: Vec<_> = stats
        .iter()
        .filter(|(c, _)| !is_ported(c))
        .map(|(c, s)| format!("{c} ({})", s.calls))
        .collect();
    println!(
        "Sin portar ({} canales): {}",
        pending.len(),
        pending.join(", ")
    );
    let rate = if total > 0 {
        100.0 * fallback_calls as f64 / total as f64
    } else {
        0.0
    };
    println!(
        "Fallback: {fallback_calls}/{total} llamadas ({rate:.1} %), {}/{} canales grabados sin portar",
        pending.len(),
        stats.len()
    );
    if failed {
        std::process::exit(1);
    }
}
