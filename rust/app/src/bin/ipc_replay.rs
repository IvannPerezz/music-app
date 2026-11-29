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
    /// Llamadas que el port aún no cubre en ese modo (YouTube de verdad, por ejemplo).
    not_ported: usize,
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

/// Arranca `node rust/app-cases/fakes/<script>` y espera su «PORT <n>».
/// (Con `log`: el archivo donde el servidor falso guarda lo que recibe. Escribe «PORT <n>», que es
/// la URL, o «VALUE <x>», el valor tal cual.)
fn start_fake(script: &str, log: &Path) -> Option<(std::process::Child, String)> {
    use std::io::BufRead as _;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("app-cases")
        .join("fakes")
        .join(script);
    let mut child = std::process::Command::new("node")
        .arg(path)
        .arg(log)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let mut line = String::new();
    std::io::BufReader::new(out).read_line(&mut line).ok()?;
    let line = line.trim();
    if let Some(port) = line.strip_prefix("PORT ") {
        return Some((child, format!("http://127.0.0.1:{port}")));
    }
    let value = line.strip_prefix("VALUE ")?.to_owned();
    Some((child, value))
}

/// Recorta un mensaje de diferencia (los valores pueden ser letras enteras).
fn short(s: &str) -> String {
    let mut out: String = s.chars().take(160).collect();
    if s.chars().count() > 160 {
        out.push('…');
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
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--detalle`: cada llamada distinta, con su ruta y la forma de los dos valores.
    let detail = args.iter().any(|a| a == "--detalle");
    // `--vivo`: también las grabaciones contra internet (sin mock ni servidores falsos), que solo
    // valen justo después de grabarlas (ADR-029). Sin él se omiten.
    let live = args.iter().any(|a| a == "--vivo");
    args.retain(|a| a != "--detalle" && a != "--vivo");
    let mut skipped_live: Vec<String> = Vec::new();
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
        // La carpeta de datos de la grabación ("userData" de la primera línea) pasa a ser la de
        // aquí en todo lo grabado: respuestas, archivos y peticiones. Va escapada para JSON una vez
        // (cadenas del .jsonl) o dos (archivos JSON guardados como cadena).
        let esc = |s: &str| {
            serde_json::to_string(s)
                .unwrap_or_default()
                .trim_matches('"')
                .to_owned()
        };
        let here = dir.display().to_string();
        let recorded_ud = text
            .lines()
            .next()
            .and_then(|l| serde_json::from_str::<Value>(l).ok())
            .and_then(|v| v["userData"].as_str().map(str::to_owned));
        let text = match &recorded_ud {
            Some(u) if !u.is_empty() => text
                .replace(&esc(&esc(u)), &esc(&esc(&here)))
                .replace(&esc(u), &esc(&here)),
            _ => text,
        };
        let lines: Vec<Value> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect();
        // Primera línea opcional `{"seed": {"<archivo>": "<contenido>"}}`: archivos de la carpeta de
        // datos antes de arrancar (los escribe `record-calls.mjs`). "$USERDATA" es la carpeta.
        if let Some(Value::Object(seed)) = lines.first().and_then(|l| l.get("seed")) {
            for (name, content) in seed {
                let p = dir.join(name);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(
                    &p,
                    content
                        .as_str()
                        .unwrap_or_default()
                        .replace("$USERDATA", &esc(&here)),
                );
            }
        }
        let mock = lines
            .first()
            .and_then(|l| l.get("mock"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let has_fakes = lines
            .first()
            .and_then(|l| l.get("fakes"))
            .and_then(Value::as_object)
            .is_some_and(|f| !f.is_empty());
        if !mock && !has_fakes && !live {
            skipped_live.push(
                file.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            continue;
        }
        // Nunca el Discord de verdad: una tubería que no existe, salvo que el caso traiga la suya.
        // (ipc-replay no tiene otros hilos leyendo el entorno a la vez.)
        std::env::set_var("BITCHORD_DISCORD_PIPE", "bitchord-replay-sin-discord-");
        // Ids de servidores WebDAV en orden, como en las grabaciones.
        std::env::set_var("BITCHORD_TEST_SEQ_IDS", "1");
        // Las pasadas de `tests/smoke.mjs` (smoke-*.jsonl, sin primera línea de caso) arrancan con
        // BITCHORD_MOCK_ACCOUNT=1 y BITCHORD_TEST_EXPORT, como hace ese script.
        let is_smoke = file
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("smoke-"));
        if is_smoke {
            std::env::set_var("BITCHORD_MOCK_ACCOUNT", "1");
        }
        // `"env"`: las variables de entorno del caso (se quitan al acabar).
        let mut case_env: Vec<String> = lines
            .first()
            .and_then(|l| l.get("env"))
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        std::env::set_var(k, v.as_str().unwrap_or_default());
                        k.clone()
                    })
                    .collect()
            })
            .unwrap_or_default();
        // `"fakes": {"VARIABLE": "script.mjs"}`: los mismos servidores falsos que en la grabación.
        let mut fakes: Vec<(String, std::process::Child, PathBuf)> = Vec::new();
        if let Some(Value::Object(f)) = lines.first().and_then(|l| l.get("fakes")) {
            for (var, script) in f {
                let log = dir.join(format!("fake-{var}.log"));
                match start_fake(script.as_str().unwrap_or_default(), &log) {
                    Some((child, value)) => {
                        std::env::set_var(var, value);
                        fakes.push((var.clone(), child, log));
                    }
                    None => eprintln!("no se pudo arrancar el servidor falso {script}"),
                }
            }
        }
        if is_smoke {
            case_env.push("BITCHORD_MOCK_ACCOUNT".into());
        }
        let mut ctx = Ctx::new(&dir, mock, Arc::new(NullHost));
        ctx.test_export = Some(dir.join("prueba.bitchord"));
        bitchord::startup(&ctx, false);
        for rec in lines
            .iter()
            .filter(|l| l.get("ch").is_some() || l.get("wait").is_some() || l.get("send").is_some())
        {
            // `{"wait": ms}`: la grabación esperó ahí (a que terminara algo en segundo plano).
            if let Some(ms) = rec.get("wait").and_then(Value::as_u64) {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                continue;
            }
            // `{"send": canal, "arg": …}`: un ipcRenderer.send (sin respuesta).
            if let Some(ch) = rec.get("send").and_then(Value::as_str) {
                bitchord::send(&ctx, ch, &rec["arg"]);
                tokio::task::yield_now().await;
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
            // Un canal portado solo en modo mock responde «no portado» con YouTube de verdad:
            // cuenta como pendiente, no como diferencia.
            if got["ok"] == Value::Bool(false)
                && got["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with(bitchord::NOT_PORTED))
            {
                st.not_ported += 1;
                continue;
            }
            match first_diff(&rec["res"], &got, "$") {
                None => st.matched += 1,
                Some(d) => {
                    if detail {
                        // Sin valores (pueden ser letras o datos del usuario): solo forma.
                        let path = d.split(':').next().unwrap_or_default().to_owned();
                        let shape = |v: &Value| match v {
                            Value::Null => "null".to_owned(),
                            Value::String(s) => format!("texto de {} car.", s.chars().count()),
                            Value::Array(a) => format!("lista de {}", a.len()),
                            Value::Object(o) => format!(
                                "objeto ({})",
                                o.keys().take(3).cloned().collect::<Vec<_>>().join(",")
                            ),
                            v => v.to_string(),
                        };
                        let at = |v: &Value| {
                            v.pointer(&path.replacen('$', "", 1).replace('.', "/"))
                                .cloned()
                                .unwrap_or(Value::Null)
                        };
                        let who: Vec<String> = call_args
                            .iter()
                            .map(|a| {
                                a["title"]
                                    .as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| a.as_str().unwrap_or("·").to_owned())
                            })
                            .collect();
                        println!(
                            "  ≠ {ch} [{}] {path}: grabado {}, Rust {}",
                            who.join(" | "),
                            shape(&at(&rec["res"])),
                            shape(&at(&got))
                        );
                    }
                    st.first_diff.get_or_insert(short(&d));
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
        // `{"fakeLog": {"VARIABLE": [peticiones]}}`: lo que recibió cada servidor falso. Se compara
        // como conjunto (las peticiones a la vez pueden llegar en otro orden) y se avisa si el orden
        // cambia.
        if !fakes.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        }
        let want_logs = lines
            .iter()
            .find_map(|l| l.get("fakeLog"))
            .cloned()
            .unwrap_or(Value::Null);
        let case = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        for (var, mut child, log) in fakes {
            let _ = child.kill();
            let got: Vec<Value> = std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            let want: Vec<Value> = want_logs[&var].as_array().cloned().unwrap_or_default();
            let key = |v: &Vec<Value>| {
                let mut k: Vec<String> = v.iter().map(|x| x.to_string()).collect();
                k.sort();
                k
            };
            let verdict = if got == want {
                None
            } else if key(&got) == key(&want) {
                println!("  (aviso) {case}: {var}: las mismas peticiones en otro orden");
                None
            } else {
                let first = want
                    .iter()
                    .zip(&got)
                    .position(|(a, b)| a != b)
                    .unwrap_or(want.len().min(got.len()));
                Some(format!(
                    "{} grabadas, {} en Rust; primera distinta n.º {}: {}",
                    want.len(),
                    got.len(),
                    first + 1,
                    short(&match (want.get(first), got.get(first)) {
                        (Some(a), Some(b)) => first_diff(a, b, "$").unwrap_or_default(),
                        (Some(_), None) => "falta en Rust".into(),
                        _ => "sobra en Rust".into(),
                    })
                ))
            };
            disk.push((format!("{case}: servidor falso {var}"), verdict));
            std::env::remove_var(&var);
        }
        for k in case_env {
            std::env::remove_var(k);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    if !skipped_live.is_empty() {
        println!(
            "Omitidas (en vivo, usa --vivo): {}",
            skipped_live.join(", ")
        );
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
        .map(|(c, s)| if is_ported(c) { s.not_ported } else { s.calls })
        .sum();
    let mut failed = false;
    println!("Canales portados:");
    for (ch, s) in &ported {
        let ok = s.matched + s.not_ported == s.calls;
        failed |= !ok;
        println!(
            "  {} {ch}: {}/{}{}{}",
            if ok { "OK " } else { "MAL" },
            s.matched,
            s.calls - s.not_ported,
            if s.not_ported > 0 {
                format!(" (+{} sin portar con YouTube de verdad)", s.not_ported)
            } else {
                String::new()
            },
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
