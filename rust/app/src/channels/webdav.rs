//! Grupo «WebDAV» (`main.js`, `src/sources/webdav.js`).

use serde_json::{json, Value};

use crate::{ChannelResult, Ctx};

fn arg(args: &[Value], i: usize) -> &Value {
    args.get(i).unwrap_or(&Value::Null)
}

/// `rescanWebdav()`: escanea y avisa a la ventana (`local-scan` con `source: 'webdav'`).
pub async fn rescan(ctx: &Ctx) -> ChannelResult {
    ctx.host.emit(
        "local-scan",
        &json!({ "scanning": true, "source": "webdav" }),
    );
    let host = ctx.host.clone();
    let list = ctx
        .webdav
        .scan(&ctx.lang(), move |n| {
            host.emit(
                "local-scan",
                &json!({ "scanning": true, "source": "webdav", "count": n }),
            )
        })
        .await?;
    ctx.host.emit(
        "local-scan",
        &json!({ "scanning": false, "source": "webdav", "count": list.len() }),
    );
    Ok(Value::Array(list))
}

pub async fn add(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let cfg = arg(args, 0);
    ctx.webdav.test(cfg, &ctx.lang()).await?;
    let id = ctx.webdav.add_server(cfg, &ctx.lang())?;
    let c = ctx.clone();
    tokio::spawn(async move {
        let _ = rescan(&c).await;
    });
    Ok(id)
}

pub async fn test(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    ctx.webdav.test(arg(args, 0), &ctx.lang()).await
}

pub fn remove(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    ctx.webdav.remove_server(arg(args, 0));
    Ok(json!(true))
}

pub fn servers(ctx: &Ctx) -> ChannelResult {
    Ok(ctx.webdav.list_servers())
}

pub fn tracks(ctx: &Ctx) -> ChannelResult {
    Ok(Value::Array(ctx.webdav.tracks()))
}
