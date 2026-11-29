//! Grupo «Música local» (`main.js`, `src/local.js`).

use std::sync::Arc;

use serde_json::{json, Value};

use crate::{js, ChannelResult, Ctx};

fn folder_list(ctx: &Ctx) -> Vec<String> {
    match ctx.settings().get("localFolders") {
        Value::Array(a) => a
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn arg_str(args: &[Value], i: usize) -> String {
    args.get(i)
        .map(js::to_display)
        .unwrap_or_else(|| "undefined".into())
}

/// `rescanLocal(only)`: escanea, avisa a la ventana (`local-scan`) y da la lista.
pub async fn rescan(ctx: &Ctx, only: Option<Vec<String>>) -> Vec<Value> {
    let folders = folder_list(ctx);
    ctx.host.emit("local-scan", &json!({ "scanning": true }));
    let host = ctx.host.clone();
    let only_ids: Option<Vec<String>> = only
        .as_ref()
        .map(|o| o.iter().map(|f| crate::local::folder_id(f)).collect());
    let list = ctx
        .local
        .scan(folders, only, move |n| {
            host.emit("local-scan", &json!({ "scanning": true, "count": n }))
        })
        .await;
    ctx.host.emit(
        "local-scan",
        &json!({ "scanning": false, "count": list.len(), "folders": only_ids }),
    );
    list
}

/// `applyLocalWatch()`.
pub fn apply_watch(ctx: &Ctx) {
    let list = if js::truthy(&ctx.settings().get("localWatch")) {
        folder_list(ctx)
    } else {
        Vec::new()
    };
    let c = ctx.clone();
    let on_change: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |folder: String| {
        eprintln!("[local] cambios en {folder}");
        let c = c.clone();
        tokio::spawn(async move {
            rescan(&c, Some(vec![folder])).await;
        });
    });
    ctx.local.watch(&list, on_change);
}

/// Lo que `settings-set` hace con `localFolders` y `localWatch`.
pub fn settings_changed(ctx: &Ctx, patch: &Value, before: &Value) {
    let Some(p) = patch.as_object() else { return };
    if let Some(next) = p.get("localFolders") {
        let changed =
            serde_json::to_string(&before["localFolders"]).ok() != serde_json::to_string(next).ok();
        if changed {
            let list: Vec<String> = next
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            ctx.local.prune_folder_meta(&list);
            let c = ctx.clone();
            tokio::spawn(async move {
                rescan(&c, None).await;
            });
        }
    }
    if p.contains_key("localFolders") || p.contains_key("localWatch") {
        apply_watch(ctx);
    }
}

pub fn tracks(ctx: &Ctx) -> ChannelResult {
    Ok(Value::Array(ctx.local.tracks()))
}

pub fn details(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    Ok(ctx.local.details(&arg_str(args, 0)))
}

pub async fn rescan_all(ctx: &Ctx) -> ChannelResult {
    Ok(Value::Array(rescan(ctx, None).await))
}

pub fn folders(ctx: &Ctx) -> ChannelResult {
    let list = folder_list(ctx);
    let out: Vec<Value> = ctx
        .local
        .folders(&list)
        .into_iter()
        .map(|mut f| {
            let watched = ctx.local.watched(f["path"].as_str().unwrap_or_default());
            f.insert("watched".into(), json!(watched));
            Value::Object(f)
        })
        .collect();
    Ok(Value::Array(out))
}

pub fn folder_get(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let mut f = ctx
        .local
        .folder_get(&folder_list(ctx), &arg_str(args, 0))
        .ok_or_else(|| ctx.tr("Esa carpeta ya no está en BitChord"))?;
    let watching = js::truthy(&ctx.settings().get("localWatch"));
    f.insert("watching".into(), json!(watching));
    Ok(Value::Object(f))
}

pub fn folder_rename(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    ctx.local
        .rename_folder(&arg_str(args, 0), args.get(1).unwrap_or(&Value::Null))?;
    Ok(json!(true))
}

pub fn folder_cover_data(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let bytes = crate::value_bytes(args.get(1).unwrap_or(&Value::Null));
    ctx.local.set_folder_cover(
        &arg_str(args, 0),
        &bytes,
        ctx.tr("No se pudo leer la imagen (usa JPG, PNG, WebP o BMP)"),
    )
}

pub fn folder_cover_remove(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    ctx.local.remove_folder_cover(&arg_str(args, 0));
    Ok(json!(true))
}

pub fn folder_open(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let id = arg_str(args, 0);
    let f = folder_list(ctx)
        .into_iter()
        .find(|x| crate::local::folder_id(x) == id);
    if let Some(f) = &f {
        ctx.host.open_path(f);
    }
    Ok(json!(f.is_some()))
}

pub async fn folder_rescan(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let id = arg_str(args, 0);
    let f = folder_list(ctx)
        .into_iter()
        .find(|x| crate::local::folder_id(x) == id);
    let list = rescan(ctx, f.map(|f| vec![f])).await;
    Ok(json!(list.len()))
}
