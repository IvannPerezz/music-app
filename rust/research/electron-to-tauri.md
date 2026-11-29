# Electron → Tauri 2: APIs del proceso principal, datos de `%APPDATA%\BitChord` y puente `window.bc`

Investigación para la rama `rust-port`. Alcance: todo lo que usa el proceso principal de Electron (`main.js`, `preload.cjs`, `src/*.js`) **salvo YouTube** (`youtubei.js`, `src/yt.js`, `src/potoken.js` en lo que toca a BotGuard), que lo cubre otro informe. Se leyeron `CLAUDE.md`, `main.js`, `preload.cjs`, `src/auth.js`, `src/login-preload.cjs`, `src/settings.js`, `src/discord.js`, `src/downloads.js`, `src/local.js`, `package.json`, y por búsqueda (grep) los demás `src/*.js` que importan `electron` (`potoken.js`, `spotify-web.js`, `spotify-sync.js`, `playlists.js`, `fonts.js`, `updater.js`, `scrobble.js`, `sources/webdav.js`, `backup.js`).

Versiones de referencia (crates.io, consultado el 2026-11-29): `tauri` 2.13.0, `tauri-plugin-single-instance` 2.5.5, `-dialog` 2.8.4, `-opener` 2.7.3, `-log` 2.10.2, `-process` 2.4.0, `-window-state` 2.5.0, `-updater` 2.14.1, `windows` 0.62.2, `webview2-com` 0.39.1, `notify` 9.0.0, `lofty` 0.25.5, `symphonia` 0.6.1, `image` 0.25.10, `zip` 9.9.0, `aes-gcm` 0.11.1, `souvlaki` 0.9.3, `keepawake` 0.6.1, `discord-rich-presence` 1.1.0, `sys-locale` 0.3.2, `rusty-leveldb` 4.0.2.

**Fuentes primarias citadas** (abreviaturas que se usan abajo):

- [E-safe] Electron `safeStorage`: https://www.electronjs.org/docs/latest/api/safe-storage
- [E-src-safe] Electron, `shell/browser/api/electron_api_safe_storage.cc`: https://github.com/electron/electron/blob/main/shell/browser/api/electron_api_safe_storage.cc
- [Cr-dpapi] Chromium, `components/os_crypt/async/browser/dpapi_key_provider.cc`: https://github.com/chromium/chromium/blob/main/components/os_crypt/async/browser/dpapi_key_provider.cc
- [Cr-win] Chromium, `components/os_crypt/async/browser/os_crypt_win.cc`: https://github.com/chromium/chromium/blob/main/components/os_crypt/async/browser/os_crypt_win.cc
- [Cr-enc] Chromium, `components/os_crypt/async/common/encryptor.cc`: https://github.com/chromium/chromium/blob/main/components/os_crypt/async/common/encryptor.cc
- [T-cmd] Tauri, «Calling Rust from the Frontend»: https://v2.tauri.app/develop/calling-rust/
- [T-evt] Tauri, «Calling the Frontend from Rust»: https://v2.tauri.app/develop/calling-frontend/
- [T-evname] Tauri, `crates/tauri/src/event/event_name.rs`: https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/src/event/event_name.rs
- [T-plugins] Tauri, lista de plugins oficiales: https://v2.tauri.app/plugin/
- [T-tray] Tauri, «System Tray»: https://v2.tauri.app/learn/system-tray/
- [T-single] Tauri, plugin single-instance: https://v2.tauri.app/plugin/single-instance/
- [T-opener] Tauri, plugin opener: https://v2.tauri.app/plugin/opener/
- [T-dialog] docs.rs `tauri_plugin_dialog::FileDialogBuilder`: https://docs.rs/tauri-plugin-dialog/latest/tauri_plugin_dialog/struct.FileDialogBuilder.html
- [T-headers] Tauri, «HTTP Headers»: https://v2.tauri.app/security/http-headers/
- [T-wvb] docs.rs `tauri::webview::WebviewWindowBuilder` (2.13.0): https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html
- [T-wv] docs.rs `tauri::webview::Webview`: https://docs.rs/tauri/latest/tauri/webview/struct.Webview.html
- [T-win] docs.rs `tauri::window::Window`: https://docs.rs/tauri/latest/tauri/window/struct.Window.html
- [T-wevt] docs.rs `tauri::WindowEvent`: https://docs.rs/tauri/latest/tauri/enum.WindowEvent.html
- [T-close] docs.rs `tauri::CloseRequestApi`: https://docs.rs/tauri/latest/tauri/struct.CloseRequestApi.html
- [T-path] docs.rs `tauri::path::PathResolver`: https://docs.rs/tauri/latest/tauri/path/struct.PathResolver.html
- [T-mgr] Tauri, `crates/tauri/src/manager/webview.rs` (data_directory por defecto): https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/src/manager/webview.rs
- [T-wv2prof] Tauri, `crates/tauri-runtime-wry/src/webview2_profile.rs`: https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-runtime-wry/src/webview2_profile.rs
- [WV2-diff] Microsoft, «Differences between Microsoft Edge and WebView2»: https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/browser-features
- [MS-thumb] Microsoft, `ITaskbarList3::ThumbBarAddButtons`: https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist3-thumbbaraddbuttons
- [notify] docs.rs `notify` 9.0.0: https://docs.rs/notify/latest/notify/
- [lofty] docs.rs `lofty`: https://docs.rs/lofty/latest/lofty/
- [souvlaki] docs.rs `souvlaki` 0.9.3: https://docs.rs/souvlaki/latest/souvlaki/
- [drp] docs.rs `discord_rich_presence::activity::Activity`: https://docs.rs/discord-rich-presence/latest/discord_rich_presence/activity/struct.Activity.html
- [keepawake] docs.rs `keepawake`: https://docs.rs/keepawake/latest/keepawake/

Cuando algo **no** está en una fuente primaria se marca como *(sin verificar)*.

---

## 1. Inventario y equivalencias

Fit: **completo** = hay API equivalente; **parcial** = existe pero con diferencias que hay que programar; **ninguno** = no hay en Tauri, hace falta Win32/WinRT directo o un crate.

### 1.1 Ciclo de vida de la app

| Electron (dónde) | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `app.requestSingleInstanceLock()` + `second-instance` (main.js:62, 263) | `tauri-plugin-single-instance`, `init(\|app, args, cwd\| …)` [T-single] | completo | Tiene que ser **el primer plugin registrado** [T-single]. Por defecto no enfoca nada: hay que llamar `set_focus()` dentro del callback [T-single], y además `show()`/`unminimize()` si la ventana está oculta en la bandeja. El atajo de Electron de "salir ya, antes de cargar lo pesado" pasa solo: Rust arranca rápido. |
| `app.setAppUserModelId(AUMID)` (main.js:16) | Ninguna API de Tauri en [T-win]. `windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID` | ninguno | El instalador NSIS/MSI de Tauri crea sus propios accesos directos. Si el AUMID cambia, Windows deja de agrupar el botón de la barra de tareas con los `.lnk` antiguos *(sin verificar)*. Conviene mantener `com.music.bitchord.desktop`. |
| `win.setAppDetails`, `shell.readShortcutLink` / `writeShortcutLink` (main.js:124-140, `brandTaskbar`) | Ninguna en Tauri. COM `IShellLinkW` + `IPropertyStore` (`PKEY_AppUserModel_ID`) con el crate `windows`; `SHGetPropertyStoreForWindow` para lo de cada ventana | ninguno | Esto existía solo porque `BitChord.exe` era `electron.exe` renombrado. Con un exe propio de Tauri, el icono y el nombre salen del recurso del exe, así que **probablemente sobra** *(sin verificar)*. Mantenerlo solo para migrar los `.lnk` antiguos. |
| `app.setName`, `app.getVersion` | `tauri.conf.json` `productName`/`version`; `app.package_info()` | completo | — |
| `app.getPath('userData')` y `BITCHORD_USERDATA` | `PathResolver::app_data_dir()` = `data_dir/${bundle_identifier}` [T-path] | parcial | **Trampa**: resuelve con el *identificador* (`%APPDATA%\com.music.bitchord.desktop`), no con `BitChord`. Para leer el perfil actual: `data_dir().join("BitChord")` (`data_dir` = `{FOLDERID_RoamingAppData}` [T-path]) o `app > appDirectoriesOverride` [T-path]. |
| `app.getPath('music'/'desktop'/'appData')` (downloads.js:36, main.js:130/417) | `audio_dir()` = `{FOLDERID_Music}`, `desktop_dir()`, `data_dir()` [T-path] | completo | — |
| `app.getLocaleCountryCode()` (main.js:299) | crate `sys-locale` (`get_locale()` → p. ej. `es-ES`; el país se saca de ahí) | parcial | Electron da el país de la región de Windows, y `sys-locale` da el idioma de la interfaz, que puede ser de otro país *(sin verificar)*. Exacto: `GetUserDefaultGeoName` (Win32). |
| `app.relaunch()` + `app.exit(0)` (main.js:340, 444) | `tauri-plugin-process` (`restart`) [T-plugins]; `AppHandle::restart()` | completo | — |
| `app.quit()`, `before-quit`, `window-all-closed` | `AppHandle::exit()`; `RunEvent::ExitRequested` | completo | El flag `quitting` sigue haciendo falta para distinguir "cerrar a la bandeja" de "salir". |
| `app.commandLine.appendSwitch('disable-accelerated-video-decode' / 'enable-features=SharedArrayBuffer' / 'force_high_performance_gpu')`, `app.disableHardwareAcceleration()` (main.js:21-39) | `WebviewWindowBuilder::additional_browser_args` (solo Windows) [T-wvb] | parcial | (1) Todos los webviews con argumentos distintos **necesitan data directories distintos** [T-wvb]: las ventanas de login, PO token y Spotify tienen que pasar los mismos argumentos que la principal o tener su propia carpeta. (2) Al usar este método se pierden los valores por defecto de wry (`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`), que hay que repetir a mano [T-wvb]. (3) `force_high_performance_gpu` es un switch de Chromium/Electron. Que WebView2 lo respete *(sin verificar)*; la alternativa fiable es la preferencia de GPU por exe de Windows. (4) Como en Electron, solo se aplican al crear el entorno: leer `settings.json` **antes** de crear la ventana. |
| SharedArrayBuffer para ONNX (main.js:24) | Opción A: `--enable-features=SharedArrayBuffer` por `additional_browser_args`. Opción B: cabeceras COOP/COEP con `app.security.headers` (Tauri ≥ 2.1) [T-headers] | parcial | Con la opción B, COEP `require-corp` bloquea todo recurso de otro origen sin CORP/CORS: miniaturas de `googleusercontent`, el proxy `127.0.0.1` (necesitaría `Cross-Origin-Resource-Policy`) y el iframe `/vis/`. Además las cabeceras no se aplican al dev server [T-headers]. Recomendado: opción A. |
| Logging a `bitchord.log` con rotación (main.js:41-58) | `tauri-plugin-log` [T-plugins]; `app_log_dir()` = `local_data_dir/${bundle_identifier}/logs` en Windows [T-path] | parcial | El log se movería de `%APPDATA%\BitChord` a `%LOCALAPPDATA%`. El botón "abrir registro" tiene que apuntar al sitio nuevo. Los `console.*` del renderer **no** llegan a Rust: Tauri no tiene `console-message` en [T-wvb]. Hay que reenviarlos desde el shim (ver §3). |
| `powerSaveBlocker.start('prevent-app-suspension')` (main.js:479) | crate `keepawake` [keepawake], o `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)` | completo | Mantener el handle vivo mientras suene y soltarlo al pausar. |
| `dialog.showErrorBox` (main.js:103) | `tauri-plugin-dialog` `message` / `blocking_show` [T-plugins] | completo | — |
| `loader.js` + `update.bin`/`app-*.asar` + `src/updater.js` | `tauri-plugin-updater` (firma propia) o conservar el flujo actual: descargar el `.exe` de GitHub, comprobar el SHA-256 y lanzar `--auto` | parcial | En Tauri no hay `.asar` que cambiar en caliente: el frontend va embebido en el exe. El mecanismo `update.bin` desaparece. Lo más simple es mantener el instalador propio (`Setup.cs`) lanzado desde Rust (`std::process::Command`). |

### 1.2 Ventana principal

| Electron | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `new BrowserWindow({width,height,x,y,minWidth,minHeight,backgroundColor,title,icon,show:false})` | `WebviewWindowBuilder` con `inner_size`, `position`, `min_inner_size`, `background_color`, `title`, `icon`, `visible(false)` [T-wvb] | completo | `background_color`: en Windows 8+ se ignora el alfa del webview si no es 0 [T-wvb]. |
| Guardar/restaurar `windowBounds` + `maximized` en `settings.json` | A mano con `WindowEvent::Moved`/`Resized` [T-wevt] + `is_maximized`, o `tauri-plugin-window-state` [T-plugins] | completo | Si se usa el plugin, los límites ya no van en `settings.json`. Migrar `windowBounds` una sola vez. |
| `titleBarStyle:'hidden'` + `titleBarOverlay` (botones nativos de Windows, main.js:200-222) | `decorations(false)` [T-wvb] + barra dibujada por el renderer (`data-tauri-drag-region` / `start_dragging` [T-win]) | **ninguno** para el overlay | Tauri 2.13 no tiene equivalente de `titleBarOverlay`: `set_title_bar_style` existe en [T-win], pero es de macOS *(sin verificar)*. El modo `windowButtons:'windows'` habría que **dibujarlo en HTML**, con lo que se pierde el menú de Snap Layouts del botón maximizar, que con `decorations(false)` no aparece *(sin verificar)*. El modo `mac` (botones del renderer) ya funciona así. |
| `win.on('maximize'/'unmaximize'/'minimize'/'restore'/'show'/'hide')` → eventos `maximized`, `window-visible` | `WindowEvent` solo tiene `Resized`, `Moved`, `CloseRequested`, `Destroyed`, `Focused`, `ScaleFactorChanged`, `DragDrop`, `ThemeChanged` [T-wevt] | parcial | **No hay eventos de minimizar/maximizar**: hay que deducirlos en `Resized` con `is_maximized()`/`is_minimized()` [T-win] y emitir solo cuando cambian. `hide()`/`show()` los llama la propia app, así que el evento se emite a mano. |
| `win.on('close')` + `e.preventDefault()` (cerrar a la bandeja) | `WindowEvent::CloseRequested { api }` → `api.prevent_close()` [T-close] | completo | `WindowEvent` es `#[non_exhaustive]` [T-wevt]. |
| `enter/leave-full-screen`, `setFullScreen` | `set_fullscreen`, `is_fullscreen` [T-win] | parcial | No hay evento de pantalla completa: emitir `fullscreen` desde el comando `set-fullscreen`. F11 lo maneja el renderer. |
| `win.minimize/maximize/unmaximize/close/isMaximized/focus/show/hide/setTitle` | Mismos nombres en [T-win] (`set_focus`, `set_title`…) | completo | — |
| `win.setProgressBar(p, {mode})` (main.js:503) | `Window::set_progress_bar(ProgressBarState)` [T-win] | completo | — |
| `win.setThumbarButtons` (prev/play-pausa/next, main.js:161-169) | **No hay en Tauri** [T-win]. `ITaskbarList3::ThumbBarSetImageList` + `ThumbBarAddButtons` + `ThumbBarUpdateButtons` con el crate `windows` [MS-thumb] | ninguno | (1) Máximo 7 botones. **No se pueden añadir ni quitar después**, solo actualizar (icono y tooltip de play/pausa) con `ThumbBarUpdateButtons` [MS-thumb]. (2) El clic llega como `WM_COMMAND` con `HIWORD(wParam)=THBN_CLICKED` a la ventana [MS-thumb]: hay que **subclasificar el HWND** de Tauri (`SetWindowSubclass`), porque Tauri no expone el wndproc. El HWND sale de `window_handle()` (raw-window-handle). No hay `hwnd()` en 2.13 [T-win]. (3) Los botones solo pueden añadirse cuando el botón de la barra de tareas ya existe (mensaje registrado `TaskbarButtonCreated`) *(sin verificar en la página citada; práctica estándar de Win32)*. |
| `webContents.on('will-navigate')` (bloquear navegación) | `on_navigation(\|url\| bool)` [T-wvb] | completo | — |
| `setWindowOpenHandler` → `shell.openExternal` | `on_new_window` [T-wvb] + `tauri-plugin-opener` `open_url` [T-opener] | completo | — |
| `before-input-event`: Ctrl+Shift+I/F12 (devtools), Ctrl+R | `devtools(true)` [T-wvb]. WebView2 ya trae Ctrl+Shift+I y Ctrl+R mientras `browser_accelerator_keys` sea `true` [T-wvb][WV2-diff] | parcial | F12 no figura en la tabla de atajos de WebView2 [WV2-diff]. En release, `devtools` necesita la feature `devtools` de tauri *(sin verificar)*. Ojo: con los atajos activos, Ctrl+F/Ctrl+P/F5 también funcionan [WV2-diff]. |
| `webContents.on('console-message')` → log | No existe | ninguno | El shim envuelve `console.warn/error` y los manda por `invoke`. |
| `webPreferences.backgroundThrottling:false` (la reproducción la necesita) | `background_throttling` **no soportado en Windows** [T-wvb] | **ninguno** | La doc dice que el navegador puede limitar los temporizadores y hasta descargar la vista oculta a los ~5 min, y propone como apaño un WebLock pendiente [T-wvb]. Un `AudioContext` que suena suele librarse de esto, pero no está garantizado *(sin verificar)*: **hay que probarlo** con la app minimizada o en la bandeja más de 5 min, con crossfade/automix (dependen de temporizadores). Riesgo alto para un reproductor. |
| `webPreferences.autoplayPolicy:'no-user-gesture-required'` | `additional_browser_args("--autoplay-policy=no-user-gesture-required")` | parcial | Switch de Chromium. Que WebView2 lo respete *(sin verificar)*. Hace falta para "reanudar al abrir". |
| `nativeTheme.themeSource='dark'` | `theme(Some(Theme::Dark))` [T-wvb] / `set_theme` [T-win] | completo | — |
| `Menu.setApplicationMenu(null)` | Sin menú por defecto en Windows | completo | — |
| `win.loadFile('renderer/index.html')` → `file://` | `frontendDist` servido por el protocolo `tauri` (`http://tauri.localhost` en Windows, `https://` con `use_https_scheme` [T-wvb]) | parcial | **El origen cambia** de `file://` a `http://tauri.localhost`: `localStorage` e IndexedDB empiezan vacíos (ver §2.4). El `fetch()` del worker de Automix ya podría leer los assets desde el protocolo, así que `/automix/` del proxy dejaría de ser obligatorio. El proxy `127.0.0.1` es otro origen y el contenido mixto http↔http no da problemas (con `use_https_scheme` sí) [T-wvb]. Revisar la CSP de `index.html` (`connect-src`/`media-src` del proxy, `ipc:`/`http://ipc.localhost`) *(sin verificar)*. |
| `webContents.send` (main→renderer) | `Emitter::emit` / `emit_to` [T-evt] | completo | Ver §3. |
| HTML5 drag & drop en el renderer (reordenar playlists, soltar portadas) | `disable_drag_drop_handler()` [T-wvb] | parcial | **Sin esto el drag & drop HTML5 no funciona en Windows**, porque Tauri sustituye el handler de WebView2 [T-wvb]. |

### 1.3 Bandeja y medios

| Electron | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `Tray` + `setToolTip` + `Menu.buildFromTemplate` + `tray.on('click')` (main.js:171-187) | `TrayIconBuilder` (feature `tray-icon`), `.menu`, `.on_menu_event`, `.on_tray_icon_event` con `TrayIconEvent::Click{button: Left, button_state: Up}`, `show_menu_on_left_click(false)` [T-tray] | completo | Por defecto el menú se abre **también con clic izquierdo** [T-tray]: poner `show_menu_on_left_click(false)` para mantener "clic = mostrar ventana". Para cambiar "Pausa/Reproducir" e idioma: reconstruir el menú (`set_menu`) o guardar el `MenuItem` y llamar `set_text` *(sin verificar en [T-tray], que remite a la doc de menús)*. |
| `nativeImage.createFromPath` (iconos) | `tauri::image::Image` / `include_bytes!` | completo | — |
| Teclas multimedia / SMTC: hoy lo resuelve **Chromium** con `navigator.mediaSession` (app.js:2179, 3248) | (a) `navigator.mediaSession` dentro de WebView2; (b) `souvlaki` [souvlaki] (necesita un HWND en Windows); (c) `windows::Media::SystemMediaTransportControls` directo | parcial / desconocido | **No hay doc primaria** de que WebView2 conecte Media Session con el SMTC de Windows: la tabla de diferencias Edge/WebView2 no lo menciona [WV2-diff]. Hay que probarlo el primer día. Si funciona, no hace falta nada en Rust. Si no, `souvlaki` con el HWND de la ventana [souvlaki], alimentado desde `player-state`. Ojo con tener **dos sesiones SMTC** (la de WebView2 y la nativa) si se activan las dos. |
| Botones de miniatura | ver §1.2 | ninguno | — |

### 1.4 Sistema de archivos, shell, diálogos

| Electron / Node | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `shell.openExternal(url)` | `tauri-plugin-opener` `open_url` [T-opener] | completo | Si se llama desde Rust no hacen falta permisos de capability. Desde JS, sí (`opener:allow-open-url`) [T-opener]. |
| `shell.openPath(dir)` / `shell.showItemInFolder(p)` | `open_path`, `reveal_item_in_dir` [T-opener] | completo | — |
| `dialog.showOpenDialog({openDirectory})`, `showSaveDialog({filters, defaultPath})` | `FileDialogBuilder::pick_folder` / `save_file` / `pick_file`, `set_title`, `set_directory`, `set_file_name`, `set_parent`, `add_filter` [T-dialog] | completo | Los `blocking_*` **no deben llamarse en el hilo principal** [T-dialog]. Dentro de un `async` command van bien, o se usa la variante con callback + `oneshot`. |
| `node:fs` (JSON atómico `.tmp` + `rename`, `readdirSync` recursivo, `statSync().mtimeMs`) | `std::fs` / `tokio::fs`; `walkdir` | completo | `mtimeMs` es un **f64 con decimales** (milisegundos de JS), y `local-index.json` lo guarda así: comparar con la misma precisión (`SystemTime` → ms f64) o se re-escanea todo una vez. |
| `fs.watch(folder, {recursive:true})` (local.js:232-248) | `notify` 9 con `RecursiveMode::Recursive` [notify] + `notify-debouncer-full` [notify] | completo | Unidades de red: puede que no lleguen eventos [notify]. Renombrar o mover la carpeta vigilada puede no dar evento en Windows [notify]. El debounce de 4 s se mantiene. |
| `crypto.createHash('sha1')` (IDs `L…`/`F…` de local.js) | crate `sha1` | completo | **Los IDs tienen que salir idénticos** (`'L' + sha1(path)[0..15]`, `'F' + sha1(norm(folder))` con `path.resolve` + minúsculas en Windows) o se rompen las portadas de carpetas, `local-folders.json` y las colas guardadas. `path.resolve` de Node normaliza separadores y quita la barra final: replicarlo exactamente. |
| `nativeImage.createFromBuffer().crop().resize().toJPEG(90)` (local.js:199, playlists.js) | crate `image` (`crop_imm`, `resize` con `Lanczos3`, `JpegEncoder::new_with_quality`) | completo | El resultado no será idéntico byte a byte, pero da igual. |

### 1.5 Sesiones, cookies y ventanas auxiliares

| Electron | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `session.fromPartition('persist:google-login' / 'persist:spotify' / PO token)` | `data_directory(...)` (entorno WebView2 aparte) o `profile_identifier([u8;16])` (perfil WebView2 aislado: cookies, localStorage, IndexedDB, caché; necesita WebView2 Runtime 101+) [T-wvb] | completo | `profile_identifier` es lo más parecido a una partición sin crear otro entorno, así que no choca con la regla de "mismos args, mismo directorio" [T-wvb]. Tauri guarda los perfiles en `EBWebView/WV2Profile_<nombre>` [T-wv2prof]. |
| `ses.setUserAgent(LOGIN_UA)` + `loadURL(..., {userAgent})` (auth.js) | `user_agent(...)` [T-wvb] | completo | — |
| `webRequest.onBeforeSendHeaders` (quitar `sec-ch-ua*`/`x-client-data`, forzar UA) | **No en Tauri**: `on_web_resource_request` solo actúa sobre el protocolo `tauri` [T-wvb]. Vía `with_webview` [T-wv] → `ICoreWebView2::AddWebResourceRequestedFilter` + `WebResourceRequested` (`webview2-com`) | ninguno (en Tauri) / parcial (WebView2) | Que WebView2 deje cambiar las cabeceras `sec-ch-ua*` en `WebResourceRequested` *(sin verificar)*. Una alternativa es apagar los Client Hints con `--disable-features=UserAgentClientHint` en `additional_browser_args` *(sin verificar)*, pero entonces esa ventana necesita **otro data_directory** [T-wvb]. |
| `login-preload.cjs` (`contextIsolation:false`, redefine `navigator.*`, borra `window.chrome`) | `initialization_script(...)`: corre "antes de que se analice el documento y antes de cualquier otro script" [T-wvb] | completo | Solo en el frame principal salvo `initialization_script_for_all_frames`. En Windows los scripts se añaden **siempre a los subframes** [T-wvb]. Corre en el mundo de la página (no hay context isolation que saltar), igual que hoy. **Riesgo mayor**: Google bloquea el inicio de sesión en webviews embebidos, WebView2 incluido [WV2-diff]. El truco de Firefox hoy funciona en Electron, pero WebView2 añade sus propias señales (`window.chrome.webview`, tokens `Edg`…). Es un riesgo que **hay que probar pronto**. La salida de emergencia `login-cookie` (pegar la cookie) ya existe. |
| `ses.cookies.get({})` → cabecera `Cookie` de `.youtube.com` | `Webview::cookies()` / `cookies_for_url(url)` [T-wv] | completo | **Deadlock en Windows** si se llama desde un comando síncrono o un manejador de eventos: usar comandos `async` e hilos aparte [T-wv]. Devuelve también las HttpOnly [T-wv]. |
| `did-navigate` / `did-finish-load` → `check()` | `on_page_load` / `on_navigation` [T-wvb] | completo | — |
| `ses.clearStorageData()` (logout) | `clear_all_browsing_data()` [T-wv] | parcial | En Windows borra **el perfil WebView2 compartido** [T-wv]: si el login comparte perfil con la ventana principal, se borraría también el localStorage de la app. El login tiene que ir con su propio `profile_identifier`/`data_directory`. Otra opción: borrar la carpeta del perfil con la app cerrada. |
| Ventanas ocultas (PO token BotGuard, token de Spotify) `show:false` | `visible(false)` [T-wvb] | parcial | El estrangulamiento en segundo plano no se puede desactivar en Windows [T-wvb], y una vista oculta podría suspenderse a los ~5 min [T-wvb]. Para PO token (otro informe) y para el reproductor web de Spotify, crearlas cuando hagan falta y cerrarlas al terminar. |
| `webRequest.onBeforeRequest` (cancelar todo menos `data:/about:/file:`; mirar peticiones `pathfinder` de Spotify y sus cabeceras) | `with_webview` + `WebResourceRequested` de WebView2 (`webview2-com`) | ninguno (Tauri) / parcial | Para **leer** el bearer de Spotify en las peticiones del reproductor, `WebResourceRequested` da acceso a `Request.Headers` *(sin verificar en doc primaria de WebView2)*. Es código COM con `with_webview`, y la doc pide fijar la versión menor de Tauri porque los crates de abajo cambian [T-wv]. |

### 1.6 Cifrado y secretos

| Electron | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `safeStorage.encryptString/decryptString` (auth.bin, `webdav-servers.json` `passEnc`) | Sin equivalente en Tauri. Leer el formato de Chromium con `windows` (`CryptUnprotectData`) + `aes-gcm` (ver §2.1). Para escribir: DPAPI directo (`CryptProtectData`) o el crate `keyring` (Credential Manager) | parcial | Ver §2. El plugin `stronghold` [T-plugins] es otra opción, pero pide una contraseña o clave propia: no aporta nada frente a DPAPI. |

### 1.7 Red e integraciones

| Electron / Node | Tauri 2 / crate | Fit | Trampas |
|---|---|---|---|
| `net.createConnection('\\\\?\\pipe\\discord-ipc-N')` (discord.js) | `tokio::net::windows::named_pipe::ClientOptions` (marco propio de 8 bytes, igual que ahora) o `discord-rich-presence` [drp] | completo | `discord-rich-presence` tiene `activity_type`, `timestamps`, `assets` y como mucho 2 botones [drp]. En la página no aparece `instance` [drp]. Que el `pid` vaya en `SET_ACTIVITY` *(sin verificar)*. Portar las 90 líneas propias es trivial y sin riesgo. |
| `fetch` global (Node) en descargas, letras, scrobble | `reqwest` | completo | Las cabeceras del cliente que firmó la URL (`stream.headers`) se pasan igual. |
| Servidor local `src/proxy.js` (127.0.0.1:47831) | `axum`/`hyper` sobre `tokio` | completo | Lo detalla el informe de YouTube. Lo que importa aquí: el renderer sigue pidiendo `proxyPort()` y no cambia. |
| `powerSaveBlocker`, `setProgressBar`, título con la canción | ver §1.1/§1.2 | — | — |
| Notificaciones, autostart, protocolos propios, atajos globales | **No se usan en el código actual**: grep de `Notification`, `setLoginItemSettings`, `protocol.`, `globalShortcut` sin resultados en `main.js`/`src`. Si se quieren: `tauri-plugin-notification`, `-autostart`, `-deep-link`, `-global-shortcut` [T-plugins] | n/a | Las notificaciones de Windows necesitan un AUMID registrado (acceso directo del instalador) *(sin verificar)*. |

### 1.8 Dependencias npm (sin `youtubei.js`)

| npm | Crate | Fit | Trampas |
|---|---|---|---|
| `music-metadata` (local.js: tags, portada, duración, bitrate, sample rate, bits, canales, códec, ReplayGain, `tool`) | `lofty` [lofty] para tags y propiedades; `symphonia` para lo que `lofty` no cubre | parcial | `lofty` **no soporta WMA/ASF ni WebM/Matroska** [lofty], y `local.js` indexa `.wma`, `.webm` y `.weba`. Hacen falta `symphonia` (que sondea MKV/WebM) o reglas aparte para esos formatos. Campos como `codecProfile`, `tool` (encoder) y `numberOfSamples` hay que sacarlos a mano de los tags (`ENCODER`, `©too`) o de los encabezados. El "bitrate sin la portada" de local.js:89 se recalcula igual. Riesgo: pequeñas diferencias en las cifras de la ficha técnica. |
| `fflate` (backup `.bitchord` = zip; ¿algo en `src/mux`?) | `zip` (con `deflate`) | completo | El formato `.bitchord` es un zip normal (backup.js usa `zipSync`/`unzipSync`), así que es compatible en los dos sentidos. |
| `src/mux/*` (WebM→Ogg Opus, etiquetado MP4) — código propio | Port a Rust | n/a | Fuera de este informe. `lofty` puede **escribir** Vorbis Comments e ilst MP4 [lofty], lo que ahorra la mitad de `mp4-tag.js`. |

---

## 2. ¿Puede la app en Rust leer los datos actuales de `%APPDATA%\BitChord`?

Contenido real del perfil (listado local, solo nombres): `auth.bin`, `settings.json`, `local-index.json`, `local-folders.json` *(si existe)*, `downloads.json` *(si existe)*, `yt-playlist-covers.json`, `playlist-covers\`, `spotify.json`, `yt-cache\`, `Local State`, `Local Storage\leveldb\`, `IndexedDB\file__0.indexeddb.leveldb\`, `Partitions\google-login\`, `Partitions\spotify\` y las cachés de Chromium.

### 2.1 `auth.bin` (cookie de Google): **sí**, sin volver a iniciar sesión

Comprobado en este PC, solo cabeceras y sin descifrar nada: `auth.bin` empieza por los bytes ASCII `v10` (2701 bytes), y `Local State` tiene `os_crypt.encrypted_key`, que en base64 decodifica a un blob que empieza por `DPAPI`.

El formato que produce Electron en Windows, según el código de Chromium:

1. **Clave**: `Local State` → JSON `os_crypt.encrypted_key` (`kOsCryptEncryptedKeyPrefName = "os_crypt.encrypted_key"`) → base64-decode → quitar el prefijo `DPAPI` (`kDPAPIKeyPrefix = {'D','P','A','P','I'}`) → `CryptUnprotectData(...)` → 32 bytes (`kAES256GCMKeySize`, algoritmo `kAES256GCM`) [Cr-dpapi][Cr-win].
2. **Datos**: prefijo `v10` (`kKeyTag = "v10"`, que "debe coincidir con kEncryptionVersionPrefix" del os_crypt síncrono, para que los datos sean compatibles) [Cr-dpapi]. Después, nonce de 12 bytes (`kNonceLength = 96/8`) y luego texto cifrado AES-256-GCM con la etiqueta [Cr-enc].
3. El Encryptor añade y quita el prefijo del proveedor al principio de los datos [Cr-enc].
4. Electron documenta que en Windows las claves se generan o protegen con DPAPI, y que cualquier proceso **del mismo usuario de Windows** puede descifrar (no protege frente a otras apps del mismo usuario) [E-safe]. Por eso un exe distinto (la app Tauri) puede leerlo sin problema con el mismo usuario.

Receta en Rust (crates `serde_json`, `base64`, `windows` con `Win32_Security_Cryptography`, `aes-gcm`):

```text
key_b64 = LocalState["os_crypt"]["encrypted_key"]
blob    = base64(key_b64);  assert blob[0..5] == b"DPAPI"
key     = CryptUnprotectData(blob[5..])          // 32 bytes
data    = read("auth.bin")
if data[0..3] == b"v10":
    nonce = data[3..15];  ct_tag = data[15..]
    cookie = AES-256-GCM(key).decrypt(nonce, ct_tag)   // UTF-8
else:
    cookie = data as UTF-8   // auth.js guarda en claro si isEncryptionAvailable() era false
```

Trampas:

- **No hay "v20"** (App-Bound Encryption) en este archivo. Eso es de las cookies de Google Chrome, no de `safeStorage` de Electron. El archivo real empieza por `v10`.
- `isEncryptionAvailable()` solo es `true` después de `ready` [E-safe]. Si alguna vez dio `false`, `auth.bin` estaría **en claro** (auth.js:22/28). Hay que tratar los dos casos.
- La API síncrona de `safeStorage` está **obsoleta y se retirará en Electron 46**. La nueva, asíncrona, pasa por `os_crypt_async` [E-safe][E-src-safe] y usa el mismo `v10` + `Local State` [Cr-dpapi]. Las versiones futuras de Electron no cambian el formato de lo que ya hay en disco.
- DPAPI va ligado al **usuario de Windows**: si Iván copia el perfil a otro PC u otro usuario, no se descifra (lo mismo pasa hoy con Electron).
- La cookie de YouTube caduca o rota igual que ahora. Migrar la cookie no garantiza que siga siendo válida.
- Qué cifrado usa la app nueva **al guardar**: lo más sencillo es DPAPI directo (`CryptProtectData`) a un archivo nuevo, `auth.dpapi`. Mantener `Local State` + `v10` también es fácil (misma clave) y deja la puerta abierta a volver a Electron.
- `webdav-servers.json` → `passEnc` es `base64(v10…)` o `plain:base64` (webdav.js:24-27). Se descifra con la misma receta.

### 2.2 `settings.json`, `local-index.json`, `local-folders.json`, `downloads.json`, `yt-playlist-covers.json`, `spotify.json`, `playlist-covers\*.jpg`: **sí, directamente**

Son JSON o JPG normales escritos por `fs` (settings.js:163-171, local.js:114/153, downloads.js:32-34). En Rust basta con `serde_json::Value`, o con structs con `#[serde(default)]` y `#[serde(flatten)] extra: Map` para no perder claves desconocidas. Hay que reproducir la lógica de `settings.load` (fusionar con `DEFAULTS`, reordenar `lyricsOrder` y `sidebar`, borrar `uiStyle`). Trampas:

- `local-index.json` guarda `mtime` como f64 de JS (ver §1.4). Si se compara como entero, se re-escanea todo una vez (molesto, pero no grave).
- Los IDs `L…`/`F…` se calculan con SHA-1 sobre la ruta exacta (ver §1.4).
- `downloads.json` guarda rutas absolutas, así que sirve tal cual.
- **Decisión de ubicación**: para que Iván conserve los datos, la app Rust tiene que leer **`%APPDATA%\BitChord`**, no `app_data_dir()` (que sería `%APPDATA%\<identifier>`) [T-path]. Hay dos opciones: (a) usar `data_dir().join("BitChord")` como carpeta de datos propia; (b) copiar los archivos una vez a la carpeta nueva. Lo que **no** hay que hacer es poner el `data_directory` de WebView2 en `%APPDATA%\BitChord`: allí están `Local State`, `Network\Cookies`, etc. de Chromium/Electron. Tauri por defecto ya usa `app_local_data_dir()` (`%LOCALAPPDATA%\<identifier>`) como data directory de WebView2 en Windows [T-mgr], con el subdirectorio `EBWebView` [T-wv2prof], así que no chocan.

### 2.3 Sesión de Spotify y cookies de `Partitions\google-login`: **posible, pero no hace falta en el primer paso**

- `auth.bin` ya contiene la cabecera `Cookie` completa de YouTube, así que no hace falta leer `Partitions\google-login`.
- La sesión de Spotify vive **solo** en las cookies de Chromium de `Partitions\spotify` (spotify-web.js usa la partición `persist:spotify`). En teoría están cifradas con la misma clave `v10` de `Local State` *(sin verificar: no se consultó el código de cookies de Chromium)*. Se podrían leer con `rusqlite` y meter con `Webview::set_cookie` [T-wv] en el perfil de Spotify de la app nueva. Es más simple **pedir a Iván que vuelva a vincular Spotify**: un clic, sin contraseña de Google.

### 2.4 `localStorage` (`bc.*`) e IndexedDB (caché de Automix): **no directamente**

- El renderer guarda en `localStorage` (`core.js` `store`, claves `bc.*`): cola, posición, historial, ecualizador, etc. Chromium lo guarda en `Local Storage\leveldb` con su propio formato de claves y valores, bajo el origen `file://`. En Tauri el origen será `http://tauri.localhost`, en otro data directory, así que **empieza vacío**.
- Hay un camino que ya existe y no necesita parsear leveldb: `config-export` (backup.js) **ya exporta `localStorage` `bc.*`** en `local-storage.json` dentro del `.bitchord`, sin `queue`, `resumeAt`, `history` ni `homeSeen`. Propuesta: una última versión de Electron (0.6.71) que, al abrirse, vuelque **todas** las claves `bc.*` a `%APPDATA%\BitChord\local-storage-export.json`. La app Tauri lo importaría en el primer arranque (inyectándolo con un `initialization_script` o por un comando `migrate-local-store` que el shim llama antes de arrancar `app.js`).
- La alternativa sin tocar Electron es leer `Local Storage\leveldb` con `rusty-leveldb` y decodificar las claves `_file://\0\x01bc.*` y los valores UTF-16/Latin-1 *(formato sin verificar: la fuente primaria `local_storage_impl.cc` no muestra los prefijos y Chromium está migrando localStorage a SQLite)*. Es frágil; mejor la primera opción.
- La caché de análisis de Automix (IndexedDB) se puede perder: se regenera sola.

---

## 3. `window.bc` → Tauri (`invoke` + eventos) con el renderer casi intacto

### 3.1 Cómo es hoy

- `preload.cjs` expone `window.bc` con un método camelCase por canal de `channels` (77 canales), todos `ipcRenderer.invoke(canal, ...args)` con **argumentos posicionales**.
- Extras: `proxyPort`, `openLog`, `setFullscreen`, `windowControl`, `openExternal`, `appInfo` (`invoke`); `playerState` y `setProgress` (**`send`, sin respuesta**); `on(ch, fn)` con una lista blanca de 9 eventos (`command`, `downloads`, `local-scan`, `spotify-sync`, `yt-status`, `fullscreen`, `maximized`, `window-visible`, `update-progress`); y `platform` (string síncrono).
- En main.js, `wrap` convierte cada respuesta en `{ok:true,data}` / `{ok:false,error}`, y `core.js` `api(name,…)` desenvuelve y lanza `Error(r.error)`. Los extras (`proxyPort`, `appInfo`…) devuelven el valor **sin** sobre.
- `wrap` espera a `started` (módulos cargados + proxy escuchando) antes de atender cualquier canal.

### 3.2 Cómo es en Tauri

- Comandos: `#[tauri::command]` + `generate_handler!`. Los argumentos van **por nombre** en un objeto JSON, con las claves en camelCase por defecto [T-cmd]. El valor devuelto tiene que ser `Serialize`; un `Err` rechaza la promesa [T-cmd]. Los comandos `async` corren fuera del hilo principal y no admiten `&str` prestados [T-cmd].
- Sin bundler: `app.withGlobalTauri = true` → `window.__TAURI__.core.invoke` y `window.__TAURI__.event.listen` [T-cmd][T-evt].
- Eventos: `Emitter::emit`/`emit_to`, payload `Serialize + Clone`; `listen` devuelve una función para dejar de escuchar [T-evt]. Los nombres solo admiten alfanuméricos, `-`, `/`, `:` y `_` [T-evname], así que los 9 nombres actuales (`local-scan`, `update-progress`…) **valen tal cual**.
- Rendimiento: los eventos "no están pensados para baja latencia ni mucho volumen" y viajan como JSON evaluado en el webview [T-evt]. Para progreso muy frecuente se recomiendan los `Channel` [T-cmd][T-evt]. Los eventos de BitChord son de baja frecuencia (`downloads` limitado a 300 ms, `local-scan` cada 25 archivos), así que **eventos normales sirven**.
- Binarios: los payloads grandes en JSON son lentos. Para devolver binario está `tauri::ipc::Response`, y para recibirlo, `tauri::ipc::Request` con un `ArrayBuffer`/`Uint8Array` como cuerpo [T-cmd].

### 3.3 Diseño recomendado: **un solo comando dispatcher** + shim de ~40 líneas

En lugar de 83 comandos con argumentos por nombre (habría que reescribir cada llamada), un solo comando recibe el canal y los argumentos posicionales:

```rust
#[tauri::command]
async fn bc(app: tauri::AppHandle, ch: String, args: Vec<serde_json::Value>) -> serde_json::Value {
    // espera a `started` (tokio::sync::OnceCell / watch) igual que `wrap`
    match dispatch(&app, &ch, args).await {
        Ok(data) => json!({ "ok": true, "data": data }),
        Err(e)   => { log::error!("[ipc] {e}"); json!({ "ok": false, "error": e.to_string() }) }
    }
}
```

Al devolver siempre `Ok` con el sobre `{ok,data,error}`, **`core.js` `api()` no cambia**. Dentro, `dispatch` es un `match ch.as_str() { "home" => …, "search" => { let (q, ty) = args2(args)?; … } }`. Los extras (`proxy-port`, `app-info`…) pueden ir en el mismo dispatcher con `raw: true` o como comandos aparte.

Shim (se carga antes que `app.js`: un `<script>` clásico al principio de `index.html`, o `initialization_script` [T-wvb]). Mantiene **exactamente** la misma superficie que `preload.cjs`:

```js
(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const channels = [/* la misma lista que preload.cjs, copiada o generada */];
  const fix = (a) => (a instanceof Uint8Array ? Array.from(a) : a); // ver trampa de binarios
  const call = (ch) => (...args) => invoke('bc', { ch, args: args.map(fix) });
  const raw  = (ch) => (...args) => invoke('bc_raw', { ch, args });   // sin sobre {ok,data}
  const fire = (ch) => (arg) => { invoke('bc_fire', { ch, args: [arg] }).catch(() => {}); };
  const api = {};
  for (const ch of channels) api[ch.replace(/-(\w)/g, (_, c) => c.toUpperCase())] = call(ch);
  const EVENTS = ['command','downloads','local-scan','spotify-sync','yt-status','fullscreen','maximized','window-visible','update-progress'];
  window.bc = {
    ...api,
    proxyPort: raw('proxy-port'), openLog: raw('open-log'), setFullscreen: raw('set-fullscreen'),
    windowControl: raw('window-control'), openExternal: raw('open-external'), appInfo: raw('app-info'),
    playerState: fire('player-state'), setProgress: fire('set-progress'),
    on: (ch, fn) => { if (EVENTS.includes(ch)) listen(ch, (e) => fn(e.payload)); },
    platform: 'win32',
  };
  // console → bitchord.log (sustituye a 'console-message' de Electron)
  for (const l of ['warn', 'error']) { const o = console[l]; console[l] = (...a) => { o(...a); fire('renderer-log')({ l, m: a.map(String).join(' ') }); }; }
})();
```

### 3.4 Trampas del puente

1. **Binarios** (`ytCoverData(id, bytes)`, `localFolderCoverData(id, bytes)`): el renderer manda un `Uint8Array` (app.js:992). Electron lo copia con structured clone. En Tauri, metido en un array de argumentos, se serializa como JSON. El cuerpo binario solo existe cuando el `ArrayBuffer`/`Uint8Array` **es** el payload [T-cmd]. Que un `Uint8Array` anidado se convierta en `{"0":…}` *(sin verificar; es el comportamiento estándar de `JSON.stringify`)*. Solución: `Array.from` en el shim (portadas de ≤1000 px, aceptable), o un comando aparte `bc_bytes` que reciba el `Uint8Array` como cuerpo con `tauri::ipc::Request` y el id en una cabecera [T-cmd].
2. **`send` sin respuesta** (`playerState`, `setProgress`): en Tauri todo es `invoke` con promesa. `fire` descarta el resultado. `player-state` se manda a menudo (cada cambio de posición): el comando tiene que ser ligero y no esperar a `started`.
3. **`bc.on` no se puede desuscribir** hoy (update-dialog.js:9 lo dice). `listen` devuelve una promesa de unlisten [T-evt] que se puede ignorar sin problema: "keeps the event listener registered for the entire lifetime" [T-evt].
4. **`emit` va a todos los webviews**. Si las ventanas de login/Spotify/PO token cargan páginas externas sin el shim no pasa nada, pero conviene `emit_to("main", …)` [T-evt].
5. **Capabilities/ACL**: el comando `bc` tiene que estar permitido para la ventana `main` en `capabilities/*.json`. Las ventanas con páginas remotas (`accounts.google.com`, `open.spotify.com`) **no** deben tener acceso a `bc`, ni a `__TAURI__` si se puede evitar.
6. **Orden de arranque**: hoy `preload.cjs` existe antes que cualquier script de la página. Si el shim va como `<script>` en `index.html`, tiene que ir **antes** de `<script type="module" src="app.js">`. `core.js` lee `window.bc` al importarse (core.js:2).
7. **`started`**: el dispatcher tiene que esperar igual que `wrap` (cargar módulos y proxy), si no las primeras llamadas (`settings-get`, `proxy-port`) fallan.
8. **Deadlock de cookies**: el comando `login` lee cookies, así que tiene que ser `async` [T-wv].
9. **Eventos de ventana** `maximized`/`window-visible`/`fullscreen`: Tauri no los da directamente (ver §1.2). Hay que generarlos en Rust con el mismo nombre y payload `bool`.
10. **`bc.platform`**: síncrono. Se fija en el shim (`'win32'`), porque no hay `process` en el webview.

---

## 4. Recomendaciones

1. **Leer el perfil existente en sitio**: usar `%APPDATA%\BitChord` (`data_dir().join("BitChord")`) como carpeta de datos de la app Rust para los JSON y `auth.bin`, y dejar a Tauri el `EBWebView` en `%LOCALAPPDATA%\<identifier>` [T-mgr]. Así se conservan los ajustes, el índice local, las descargas y las portadas sin copiar nada, y se puede volver a la versión Electron.
2. **Migrar `auth.bin` con la receta de §2.1** (DPAPI + AES-256-GCM `v10`), aceptando también el caso en claro. Escribir con el mismo formato `v10` para poder volver atrás.
3. **Versión puente de Electron** (0.6.71) que vuelque `localStorage` `bc.*` a JSON. La app Tauri lo importa en el primer arranque.
4. **Un solo comando `bc(ch, args)`** con el sobre `{ok,data,error}` y un shim que copie la superficie de `preload.cjs`. `app.js`, `core.js` y las vistas no cambian.
5. **Prototipos de riesgo antes de portar nada más**, por orden:
   - (a) Login de Google en WebView2 con UA de Firefox + `initialization_script` [WV2-diff].
   - (b) Audio sin cortes con la ventana minimizada o en la bandeja >5 min, porque `background_throttling` no está soportado en Windows [T-wvb].
   - (c) `navigator.mediaSession` → SMTC en WebView2 (si no, `souvlaki`).
   - (d) `additional_browser_args` con `--enable-features=SharedArrayBuffer` y `--autoplay-policy=no-user-gesture-required`, con el mismo conjunto de args en **todas** las ventanas o un directorio de datos propio para cada una [T-wvb].
6. **Código Win32 propio** (crate `windows`): botones de miniatura con subclase del HWND [MS-thumb], y AUMID. Lo demás sale de plugins oficiales: single-instance, dialog, opener, process, log y, opcionalmente, window-state [T-plugins].
7. **Metadatos locales**: `lofty` para lo común y `symphonia` para WMA/WebM [lofty]. Hacer una prueba de regresión contra el `local-index.json` actual: mismos IDs y cifras parecidas.
8. **Barra de título**: aceptar que el modo `windowButtons:'windows'` pasa a botones dibujados en HTML, porque no hay `titleBarOverlay` en Tauri [T-wvb][T-win]. Otra opción es quitar ese modo.

## 5. Preguntas abiertas para Iván

1. ¿Te vale tener que **volver a vincular Spotify** una vez tras el cambio? (Google se conserva con `auth.bin`.)
2. ¿Quieres conservar la **cola, la posición y el historial** del renderer (`localStorage`)? Eso pide la versión puente de Electron de §4.3. Si basta con los ajustes, el `.bitchord` de "Copia de la configuración" ya los lleva.
3. ¿Pueden convivir las dos apps (Electron y Tauri) usando la misma carpeta `%APPDATA%\BitChord`, o la Tauri tiene que ser un reemplazo con instalador nuevo? Afecta al AUMID, a los accesos directos y a si se escribe `auth.bin` en formato `v10`.
4. ¿El modo de **botones nativos de Windows** (`windowButtons:'windows'`) es importante para ti, o puede quedar solo el estilo mac dibujado por la app?
5. Actualizaciones: ¿seguimos con el instalador propio (`Setup.cs` + release de GitHub) o pasamos a `tauri-plugin-updater` (pide claves de firma propias)?
6. Si el inicio de sesión de Google no funciona en WebView2, ¿aceptas como alternativa pegar la cookie (ya existe) o abrir el navegador del sistema y pegar la cookie desde allí?
7. ¿Hace falta la opción de "GPU dedicada" (`force_high_performance_gpu`)? En WebView2 no está garantizado que funcione. La alternativa es la preferencia de gráficos por aplicación de Windows.
