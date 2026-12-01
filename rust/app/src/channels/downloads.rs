//! Grupo «Descargas» (`main.js`, `src/downloads.js`).

use serde_json::{json, Value};

use crate::{undefined, ChannelResult, Ctx};

fn arg_str(args: &[Value], i: usize) -> String {
    args.get(i)
        .map(crate::js::to_display)
        .unwrap_or_else(|| "undefined".into())
}

fn list(ctx: &Ctx) -> Value {
    ctx.downloads.list(&ctx.settings().get("downloadDir"))
}

/// `downloads`.
pub fn downloads(ctx: &Ctx) -> ChannelResult {
    Ok(list(ctx))
}

/// `download`: a la cola (dos a la vez).
pub fn download(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    crate::downloads::enqueue(ctx, args.first().unwrap_or(&Value::Null))?;
    Ok(Value::Bool(true))
}

/// `download-cancel`.
pub fn cancel(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    crate::downloads::cancel(ctx, &arg_str(args, 0));
    Ok(undefined())
}

/// `download-remove`.
pub fn remove(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    if ctx.downloads.remove(&arg_str(args, 0)) {
        ctx.host.emit("downloads", &list(ctx));
    }
    Ok(undefined())
}

/// `download-show`: el archivo en el Explorador, o la carpeta de descargas.
pub fn show(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    match ctx.downloads.local_path(&arg_str(args, 0)) {
        Some(p) => ctx.host.show_item_in_folder(&p),
        None => ctx
            .host
            .open_path(&ctx.downloads.dir(&ctx.settings().get("downloadDir"))),
    }
    Ok(undefined())
}

/// `choose-folder`: la carpeta elegida o `null`.
pub fn choose_folder(ctx: &Ctx, args: &[Value]) -> ChannelResult {
    let title = match args.first() {
        Some(t) if crate::js::truthy(t) => crate::js::to_display(t),
        _ => "Elegir carpeta".to_owned(),
    };
    Ok(match ctx.host.pick_folder(&title) {
        Some(p) => json!(p.display().to_string()),
        None => Value::Null,
    })
}
