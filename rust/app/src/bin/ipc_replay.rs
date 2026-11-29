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

use std::sync::Arc;

use bitchord::{dispatch, is_ported, Ctx, NullHost};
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

/// Dónde empiezan a diferir dos textos: línea y las dos versiones de esa línea.
fn text_diff(want: Option<&str>, got: Option<&str>) -> String {
    match (want, got) {
        (None, None) => "igual".into(),
        (Some(_), None) => "no existe en Rust".into(),
        (None, Some(_)) => "Rust lo escribe y el original no".into(),
        (Some(w), Some(g)) => {
            let (wl, gl): (Vec<&str>, Vec<&str>) =
                (w.split('\n').collect(), g.split('\n').collect());
            let i = wl
                .iter()
                .zip(&gl)
                .position(|(a, b)| a != b)
                .unwrap_or(wl.len().min(gl.len()));
            format!(
                "línea {}: grabado {:?}, Rust {:?}",
                i + 1,
                wl.get(i).copied().unwrap_or("<fin>"),
                gl.get(i).copied().unwrap_or("<fin>")
            )
        }
    }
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
    let mut disk: Vec<(String, Option<String>)> = Vec::new();
    for file in files(&args) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            eprintln!("no se pudo leer {}", file.display());
            continue;
        };
        let dir = std::env::temp_dir().join(format!("bitchord-replay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let lines: Vec<Value> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect();
        // Primera línea opcional `{"seed": {"<archivo>": "<contenido>"}}`: archivos de la carpeta de
        // datos antes de arrancar (los escribe `record-calls.mjs`).
        if let Some(Value::Object(seed)) = lines.first().and_then(|l| l.get("seed")) {
            for (name, content) in seed {
                let p = dir.join(name);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&p, content.as_str().unwrap_or_default());
            }
        }
        let mut ctx = Ctx::new(&dir, true, Arc::new(NullHost));
        ctx.test_export = Some(dir.join("prueba.bitchord"));
        bitchord::startup(&ctx, false);
        for rec in lines
            .iter()
            .filter(|l| l.get("ch").is_some() || l.get("wait").is_some())
        {
            // `{"wait": ms}`: la grabación esperó ahí (a que terminara algo en segundo plano).
            if let Some(ms) = rec.get("wait").and_then(Value::as_u64) {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                continue;
            }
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
        // Última línea opcional `{"after": {"<archivo>": "<contenido>" | null}}`: lo que quedó
        // escrito en disco, byte a byte.
        if let Some(Value::Object(after)) = lines.last().and_then(|l| l.get("after")) {
            let case = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            for (name, want) in after {
                let got = std::fs::read_to_string(dir.join(name)).ok();
                let want = want.as_str().map(str::to_owned);
                let diff = (got != want).then(|| text_diff(want.as_deref(), got.as_deref()));
                disk.push((format!("{case}: {name}"), diff));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    if !disk.is_empty() {
        println!("Archivos escritos:");
        for (name, diff) in &disk {
            match diff {
                None => println!("  OK  {name}"),
                Some(d) => println!("  MAL {name}  ({d})"),
            }
        }
    }
    let disk_failed = disk.iter().any(|(_, d)| d.is_some());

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
    if failed || disk_failed {
        std::process::exit(1);
    }
}
