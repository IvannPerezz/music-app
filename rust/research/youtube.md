# Investigación: YouTube Music en la app Tauri/Rust

Fecha: 2026-11-29. Rama `rust-port`. Responde al ADR-002 (`rust/DECISIONS.md:16-25`).

Fuentes: solo primarias. Son el código de este repositorio (`archivo:línea`), el código publicado de cada crate
(descargado de `static.crates.io` y citado como `https://docs.rs/crate/<crate>/<versión>/source/<ruta>` con su
línea), los metadatos de crates.io, la API de GitHub y Codeberg (fechas de commits), el código de youtubei.js en la
etiqueta `v18.1.0` (la versión instalada, `package-lock.json:537-540`), y la documentación de Tauri, WebView2 y Node.js.

Las versiones y fechas son las de hoy (2026-11-29).

---

## 1. Qué usa hoy BitChord (lo que hay que reproducir)

| Pieza | Dónde | Qué hace |
|---|---|---|
| Evaluador JS para el descifrado | `src/yt.js:12-16` | `Platform.shim.eval` con `vm.runInNewContext`, sin globales de Node y con `timeout: 5000`. youtubei.js 18 ya no trae evaluador: por defecto lanza un error (`src/platform/jsruntime/default.ts:4-9` de youtubei.js v18.1.0, https://github.com/LuanRT/YouTube.js/blob/v18.1.0/src/platform/jsruntime/default.ts). |
| Cortacircuitos 429/403 | `src/yt.js:24-70` | `guardedFetch` solo vigila hosts de API, no `googlevideo` (`:58`). 429 siempre cuenta como bloqueo; 403 solo si el cuerpo es la página "Sorry" (`:64-67`). Pausas de 2, 5, 10, 20, 30 y 60 min (`:45`). Dos ámbitos: `all` y `playback` (`:28`, `:50`). |
| Sesión con cookie y reinicio al cambiarla | `src/yt.js:72-105` | Un `Innertube` con `cookie` y `fetch: guardedFetch`. Si falla el reproductor, sigue con `retrieve_player: false` (`:95-100`). |
| Inicio, búsqueda, álbum, playlist, artista, radio, letras, sugerencias | `src/yt.js:273-434` | `c.music.*` de youtubei.js, más la normalización propia `norm`/`normSection` (`:156-269`). Depende de los nombres de nodo de youtubei.js (`MusicResponsiveListItem`, `MusicTwoRowItem`, `MusicCardShelf`…). |
| Cuenta | `src/yt.js:684-837` | `/browse` como `YTMUSIC` con `browseId` `FEmusic_*` (`:686`), `playlist.addVideos/removeVideos`, `/browse/edit_playlist`, `/playlist/create` y `/playlist/delete` en crudo (`:720`, `:748`, `:820`), `/feedback` como `YTMUSIC` (`:738`), `interact.like/dislike`, `account.getInfo`. |
| Lista `CLIENTS` en orden | `src/yt.js:466-477` | `ANDROID (2AMB)`, `IOS (2AMB)`, `YTMUSIC`+pot, `WEB`+pot, `TV`, `MWEB`+pot, `ANDROID_VR`, `IOS`, `ANDROID`. |
| `/player` propio | `src/yt.js:480-490` | Payload hecho a mano con `params` opcional y `serviceIntegrityDimensions.poToken`, ejecutado con `c.actions.execute('/player', …)` y envuelto en `YT.VideoInfo`. |
| Móviles sin cookies | `src/yt.js:570-583`, `:591-593` | `NO_COOKIE = {ANDROID_VR, IOS, ANDROID}` van con una sesión anónima aparte. Si hay sesión y todo falla, los clientes web se repiten de forma anónima. |
| Puntuación y banquillo | `src/yt.js:491-506` | `clientScore` reordena los clientes. `markRefused` aparta un cliente 30 min para esa canción. |
| `pot=` ligado al vídeo | `src/yt.js:600`, `:608`; `src/potoken.js:102-115` | El mismo token, ligado al ID del vídeo, va en el `/player` y en la URL. |
| `probe()` | `src/yt.js:536-564` | Lee 16 KiB desde ~2,5 MiB (`:546`) con un rango del tamaño del trozo del cliente (`:453-457`). Exige 206/200, un `content-type` de audio y bytes que lleguen de verdad. Plazo: 7 s. |
| Fallo general = bloqueo blando | `src/yt.js:648-654` | Si todos los clientes rechazan 3 canciones en 2 min, salta el cortacircuitos con ámbito `playback`. |
| Caché de resoluciones | `src/yt.js:508-511`, `:566-568`, `:660-675` | URL válida 1 h, vídeos sin audio 10 min, y deduplicación de peticiones en vuelo. |
| BotGuard | `src/potoken.js:50-77`, `assets/po_token.html:93-213` | Ventana oculta con partición propia. Todo lo que no sea `data:`/`about:`/`file:` se cancela (`:53`). HTML cargado como `data:` con `baseURLForDataURL: 'https://www.youtube.com/'` (`:60`). `Create` y `GenerateIT` se piden desde Node (`:67`, `:71`). El minter se crea una vez (`po_token.html:122-169`) y se reutiliza (`:178-213`). Caduca al TTL menos 10 min (`potoken.js:75`). Tras 3 fallos se desactiva 10 min (`:83-86`). Plazo de 8 s por token (`:95-98`). |
| Proxy por rangos y cambio de cliente | `src/proxy.js:137-204` | Pide trozos con las cabeceras del cliente. Con algo que no sea 206, `markRefused` y nueva resolución del **mismo `itag`** (`:164-174`). Solo sigue si el tamaño coincide (`:171`). |

---

## 2. Crates de Rust

### 2.1 Resumen

| | **innertube-rs** 0.12.0 | **rustypipe** 0.11.4 | **ytmapi-rs** 0.3.4 | **rusty_ytdl** 0.7.4 | **ytmusicapi** 0.5.0 |
|---|---|---|---|---|---|
| Última versión | 2026-11-12 | **2025-04-23** | 2026-11-07 | **2024-08-10** | 2026-07-05 |
| Último commit | 2026-11-20 | 2026-08-03 (docs); código 2025-06-18 | 2026-11-28 | 2026-01-18 | 2026-07-05 |
| Madurez | Repo creado el 2026-08-23, 6 estrellas | 39 estrellas (Codeberg) | 210 estrellas | 187 estrellas | 17 estrellas |
| Licencia | MIT | GPL-3.0 | MIT | MIT/Apache | MIT |
| YouTube Music (WEB_REMIX) | Sí | Sí, solo lectura | Sí: es su objetivo | No | Sí, básico |
| Inicio de YTM | Sí | **No** | **No** | No | No |
| Búsqueda/álbum/artista/playlist | Sí | Sí | Sí | Solo YouTube | Parcial |
| Biblioteca e historial | Sí | Sí, solo lectura | Sí | No | Parcial |
| Crear playlist, añadir/quitar, renombrar, me gusta | Sí | **No** | Sí | No | Sí |
| Cookies (SAPISIDHASH) | Sí | Sí | Sí | Limitado | Sí |
| Elegir cliente por petición | Sí (`client`) | Sí (`ClientType`) | No (solo WEB_REMIX) | No | No |
| `params` del `/player` (`2AMB`) | Solo con POST en crudo | No | No | No | No |
| Audio (descifrado `sig`/`n`) | Sí, con **rquickjs** | Sí, con **rquickjs** 0.9 | **No** | Sí, con **boa** | No |
| PO token | Lo acepta, no lo genera | Llama al binario `rustypipe-botguard` | No | No | No |

Fuentes de las fechas: API de crates.io (`/api/v1/crates/<nombre>`), `gh api repos/<repo>/commits`,
y para rustypipe `https://codeberg.org/api/v1/repos/ThetaDev/rustypipe/commits`.

### 2.2 innertube-rs 0.12.0 (https://github.com/caya8205-2/innertube-rs)

Es el único crate que intenta ser «youtubei.js en Rust»: *"ported from YouTube.js"* (`README.md`).

- **API cercana a la de youtubei.js.** Tiene los mismos `SUPPORTED_CLIENTS`
  (https://docs.rs/crate/innertube-rs/0.12.0/source/src/constants.rs, líneas 79-95) y las mismas versiones de
  cliente que youtubei.js v18.1.0: `WEB_REMIX` 1.20250219.01.00, `ANDROID` 21.03.36 y `ANDROID_VR` 1.65.10
  (`constants.rs:20-45` frente a `src/utils/Constants.ts:51-64` de youtubei.js).
- **Gestores para todo lo que usa BitChord.**
  - YouTube Music: `search`, `get_album`, `get_artist`, `get_home` (+ continuación), `get_playlist_page`
    (+ continuación), `get_lyrics`, `get_up_next`, `get_search_suggestions`, `get_library`, `get_history`
    (`src/core/managers/music.rs:27-185`).
  - Playlists: `create`, `delete`, `add_videos`, `remove_videos`, `set_name`, `set_description`
    (`src/core/managers/playlist.rs:29-194`).
  - Interacción: `like`, `dislike`, `remove_rating` y un `execute(endpoint, payload)` en crudo
    (`src/core/managers/interaction.rs:17-68`).
  - Cuenta: `get_accounts` (`src/core/managers/account.rs:44`).
- **Cookies.** `SessionOptions.cookie`; firma SAPISIDHASH, SAPISID1PHASH y SAPISID3PHASH (`src/core/session.rs:127-141`).
- **Elegir cliente.** `GetVideoInfoOptions { client, po_token, playback_context }` (`src/models/video.rs:89-96`), y
  `Session::post_innertube_client(client_name, endpoint, payload)` es público (`src/core/session.rs:1240-1249`).
  Con él se puede mandar el payload de `playerInfo` tal cual, con `params: '2AMB'`. El camino de alto nivel **no
  tiene `params`**.
- **Descifrado.** Usa rquickjs. Busca el nombre de la función `n` con una **expresión regular** sobre `base.js`
  (`src/utils/decipher.rs:46-56`) y ejecuta el `base.js` **entero** con polyfills de `document`/`navigator`
  (`:58-90`). No pone `set_interrupt_handler` ni límite de memoria: el fichero no los menciona. youtubei.js, en
  cambio, analiza el `base.js` con un AST (`JsAnalyzer`/`JsExtractor` sobre meriyah, `src/core/Player.ts:91-105` de
  v18.1.0) y solo evalúa el fragmento extraído.
- **PO token.** Lo acepta por sesión o por petición y lo pone en `serviceIntegrityDimensions`
  (`src/endpoints/player.rs:52-63`). No lo genera.
- **Mantenimiento.** Mucho movimiento (13 versiones en 3 meses, PRs de otros), pero un solo dueño y 6 estrellas.
  El `CHANGELOG.md` incluido es **el de YouTube.js** (empieza por «18.0.0 … LuanRT/YouTube.js»): no dice nada de los
  cambios propios del crate.

### 2.3 rustypipe 0.11.4 (https://codeberg.org/ThetaDev/rustypipe)

- **Funciones.** YTM en solo lectura: playlist, álbum, artista, búsqueda, radio, letras, géneros, listas, novedades,
  guardados e historial (`README.md:27-40`). **No hay inicio ni operaciones de escritura**: `src/client/` no tiene
  nada de crear o editar playlists, ni me gusta.
- **Clientes.** `ClientType::{Desktop, DesktopMusic, Mobile, Tv, Android, Ios}` (`src/client/mod.rs:66-92`). No hay
  `params` en el `/player`.
- **Descifrado.** rquickjs 0.9 (`Cargo.toml:108-109`). Solo `Ios` se salta el descifrado (`src/client/mod.rs:100-102`).
- **PO token.** Llama al ejecutable `rustypipe-botguard`, que tiene que estar en el PATH o configurarse con
  `.botguard_bin(path)` (`README.md:229-242`, `src/client/mod.rs:416`, `:753-754`). **El `pot=` del stream va ligado al
  visitorData o al Data Sync ID** (`src/client/player.rs:147-172`): justo lo que, según `CLAUDE.md:52`, YouTube ignora
  desde 2026 (corta a ~1 MiB). El propio BgUtils dice que el token de sesión *"YouTube's web client does not use this
  token type anymore"* (README de LuanRT/BgUtils, línea 293).
- **Mantenimiento.** Sin versión desde abril de 2025 y sin cambios de código desde junio de 2025. Descartado.

### 2.4 ytmapi-rs 0.3.4 (https://github.com/nick42d/youtui)

- Es el más maduro y activo para la **parte de cuenta de YTM**: búsquedas con filtros, artista, álbum, playlist,
  letras, `create_playlist`, `add_video_items_to_playlist`, `remove_playlist_items`, `edit_playlist`,
  `delete_playlist`, `rate_song`, biblioteca e historial
  (https://docs.rs/crate/ytmapi-rs/0.3.4/source/src/simplified_queries.rs, líneas 58-1173).
- Autenticación con cookies del navegador (`BrowserToken::from_str`, `src/auth/browser.rs:59`), OAuth y sin sesión.
  Acepta un `reqwest::Client` propio (`src/builder.rs:62`, `:171`), y con él el cortacircuitos podría ir en un
  middleware.
- **Sin audio.** Su único `/player` sirve para la URL de seguimiento, con un `signatureTimestamp` aproximado
  (`src/query/song.rs:95-127`). **Sin inicio**: `FEmusic_home` solo aparece en `set_taste_profile`
  (`src/query/recommendations.rs:68`).
- Hay un trait `Query` público y `json_query` (`src/lib.rs:261-279`), así que se pueden añadir consultas propias.

### 2.5 Otros

- **rusty_ytdl** 0.7.4: sin versión desde agosto de 2024, solo YouTube, cifrado con boa_engine
  (https://docs.rs/crate/rusty_ytdl/0.7.4/source/src/utils.rs, líneas 1 y 425), sin PO token
  (`src/info.rs:184`: si detecta el experimento de PO token, vuelve al cliente iOS). Descartado.
- **ytmusicapi** (11philip22) 0.5.0: 13 funciones (`src/client.rs:217-575`), sin audio. Demasiado pequeño.
- **rustube** (2022) y **ytextract** (2023): abandonados.
- **ytdlp-ejs** 0.1.1 (https://github.com/ahaoboy/ytdlp-ejs): port a Rust del solucionador
  [yt-dlp/ejs](https://github.com/yt-dlp/ejs), con SWC para analizar el JS y QuickJS o Boa para ejecutarlo
  (`README.md`, `Cargo.toml` `[features]`). Tiene 4 estrellas. Su interés es que copia el método de yt-dlp (AST, no
  regex). yt-dlp/ejs funciona oficialmente con `quickjs`/`quickjs-ng` (README de yt-dlp/ejs, «Runtime requirements»),
  así que QuickJS sirve para el descifrado.
- **bgutil-ytdlp-pot-provider** (Rust) 0.8.1: un servidor axum para yt-dlp que usa `rustypipe-botguard` como
  biblioteca (https://docs.rs/crate/bgutil-ytdlp-pot-provider/0.8.1/source/Cargo.toml, línea 173). Está hecho para
  yt-dlp, no para integrarlo.

### 2.6 Motores JS para el descifrado

| Motor | Versión y fecha | Notas |
|---|---|---|
| rquickjs | 0.15.0, 2026-11-27 | Tiene `set_interrupt_handler`, `set_memory_limit` y `set_max_stack_size` (https://docs.rs/rquickjs/latest/rquickjs/struct.Runtime.html): equivalen al `timeout: 5000` de `node:vm`. Lo usan innertube-rs y rustypipe. |
| boa_engine | 0.22.0, 2026-08-28 | Puro Rust. Lo usa rusty_ytdl. Su descripción dice *"support for some of the language"* (crates.io). |
| deno_core (V8) | 0.413.0, 2026-10-21 | El más compatible, pero trae V8 entero (`rustypipe-botguard/Cargo.toml:72-74`, `v8_use_custom_libcxx`). |
| WebView2 | El del sistema | Ya está en la app Tauri. Sin coste de binario, pero cada llamada pasa por el IPC. |

---

## 3. BotGuard (PO tokens) en un webview oculto de Tauri (WebView2)

**Se puede, con cuatro adaptaciones respecto a Electron.**

1. **Ventana oculta.** `WebviewWindowBuilder::visible(false)` (docs.rs `tauri` 2.13.0,
   `webview/struct.WebviewWindowBuilder.html`). Conviene darle `data_directory` propio para aislarla de la ventana
   principal (equivale a `partition: 'potoken'`, `src/potoken.js:13`, `:51`). Ojo: en Windows, los webviews con
   argumentos de navegador distintos *"must also have different data directories"* (aviso de
   `additional_browser_args`). `background_throttling` **no existe en Windows** (misma página: *"Unsupported on
   Linux, Windows, and Android"*). Equivale a `backgroundThrottling: false` (`potoken.js:57`), y no hay forma de
   desactivarlo desde Tauri. Hay que comprobar que WebView2 no frena los `setInterval(…, 1)` de
   `po_token.html:51-64` con la ventana oculta.
2. **Bloquear la red de la página.** En Electron esto lo hace `webRequest.onBeforeRequest` (`potoken.js:53`). En
   Tauri, `on_web_resource_request` *"Currently only implemented for the `tauri` URI protocol"* y no se ejecuta con
   URLs externas (misma página). La alternativa es `WebviewWindow::with_webview` (feature `wry`), que da acceso al
   controlador WebView2 (`webview/struct.WebviewWindow.html`). Con `webview2-com`,
   `AddWebResourceRequestedFilterWithRequestSourceKinds` + `WebResourceRequested` permite contestar cada petición con
   un 403 vacío o con contenido propio (https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2,
   ejemplo de `put_Response`). La documentación de Tauri avisa de que `webview2-com` *"may be updated in minor
   releases"*: hay que fijar la versión menor de Tauri.
3. **Origen `https://www.youtube.com`.** Electron carga el HTML como `data:` con base `youtube.com`
   (`potoken.js:60`); Tauri no tiene equivalente. Opción: navegar a una URL de `https://www.youtube.com/` y servir
   `po_token.html` desde el manejador `WebResourceRequested` del punto 2, bloqueando todo lo demás. Opción más
   simple: cargarlo desde el protocolo de la app (`tauri://` / `http://tauri.localhost`) si BotGuard no comprueba el
   origen. **No he encontrado fuente primaria que diga si el origen importa** (pregunta abierta 4).
4. **Devolver el resultado a Rust.**
   - `WebviewWindow::eval` devuelve `Result<()>`, sin valor.
   - `eval_with_callback` devuelve el resultado serializado a JSON, pero *"Exception is ignored because of the
     limitation on Windows"*.
   - WebView2 `ExecuteScript` no documenta que espere a las promesas, y `runBotGuard`, `createPoTokenMinter` y
     `obtainPoToken` son asíncronas (`po_token.html:93`, `:122`, `:178`). Electron sí las espera
     (`executeJavaScript(…, true)`, `potoken.js:69-70`).
   - Por tanto, el resultado tiene que volver por IPC: la página llama a un comando de Tauri
     (`invoke('potoken_result', {id, token|error})`) y Rust casa el `id` con un `oneshot` y pone un plazo de 8 s
     (`potoken.js:95-98`).
   - Si la página tiene un origen remoto (`https://www.youtube.com`), la capacidad necesita `remote.urls`. La
     documentación de Tauri dice *"Please consider usage of this feature very carefully"*
     (https://v2.tauri.app/security/capabilities/). Esa capacidad debe limitarse a esa ventana (por su etiqueta) y a
     ese único comando.

Con esto, `src/potoken.js` se porta casi línea a línea:

- `bgRequest` (Create y GenerateIT) pasa a `reqwest`.
- `parseChallenge` y el descifrado base64 pasan a Rust.
- `po_token.html` se queda tal cual.
- `ensure`, el TTL y el desactivado tras 3 fallos pasan a Rust.

**Alternativa sin webview: `rustypipe-botguard`.** Es un CLI que ejecuta BgUtils en deno_core + JSDOM y guarda una
instantánea del entorno (`README.md` del crate, «How it works»). Le das identificadores (sirve el ID del vídeo) y
devuelve los tokens y `valid_until` (sección «Usage»). Su último commit (2026-06-04) actualizó a deno_core 0.403 y
bgutils-js 3.2.0, pero **no hay versión publicada desde 0.1.2 (2025-08-09)**. Su coste es meter V8 entero (un
proceso o una biblioteca aparte) cuando WebView2 ya está en el sistema. Y lanzar un proceso por token es lento si no
se usa la instantánea. Queda como plan B.

---

## 4. youtubei.js en JS como reserva (o como solución)

### 4.1 Dentro de un webview oculto (sin Node)

- youtubei.js tiene una plataforma web (`src/platform/web.ts` de v18.1.0). Su guía dice: *"To use YouTube.js in the
  browser, you must proxy requests through your own server"* y *"You may provide your own fetch implementation"*
  (https://ytjs.dev/guide/browser-usage.html). En Tauri, ese «servidor» es Rust: `Innertube.create({ fetch })` con
  una `fetch` que serializa la petición (método, URL, cabeceras, cuerpo) y la manda por `invoke` a un comando de
  Rust que la hace con `reqwest` y devuelve estado, cabeceras y cuerpo.
- Ventajas:
  - Desaparece CORS.
  - Las cabeceras prohibidas en el navegador (`Cookie`, `User-Agent`, `Origin`) viajan como datos y Rust las pone.
  - **El cortacircuitos se queda entero en Rust**, en ese comando: es `guardedFetch` (`src/yt.js:59-70`).
  - `src/yt.js` y la normalización se conservan **sin cambios de lógica**, y el `diff` contra Electron es trivial.
- `Platform.shim.eval` se resuelve dentro del mismo webview con `new Function` (la página necesita una CSP con
  `unsafe-eval`; mejor en un Worker con `terminate()` a los 5 s para tener el plazo de `src/yt.js:15`). También puede
  hacerse con rquickjs en Rust vía `invoke`: el fragmento que extrae youtubei.js es autónomo (`Player.ts:143-165`).
- Coste:
  - Cada respuesta de InnerTube cruza el IPC (son JSON de decenas o cientos de KB; no hay audio).
  - El audio **no** pasa por ahí: el proxy de `src/proxy.js` y `probe()` van en Rust con `reqwest`.
  - Un proceso de WebView2 más, que comparte el runtime del sistema.
  - `UniversalCache` usa IndexedDB en el navegador.
- Esta ventana puede ser la misma de BotGuard (así `tokensFor` no necesita IPC entre ventanas) o una aparte. Aparte
  es más limpio: BotGuard necesita la red bloqueada y youtubei.js no necesita red propia.

### 4.2 Node como sidecar

- Tauri empaqueta binarios externos con `bundle.externalBin`, el sufijo del target triple y la capacidad
  `shell:allow-spawn` con `sidecar: true`, y se comunica por stdin/stdout (https://v2.tauri.app/develop/sidecar/).
  La guía de Node usa `@yao-pkg/pkg` (https://v2.tauri.app/learn/sidecar-nodejs/).
- La alternativa oficial de Node, SEA, está en *"Stability: 1.1 - Active development"*. Por defecto solo carga
  módulos integrados, así que hay que **empaquetar en un solo archivo**, y `import()` desde disco *"will throw an
  error"* (https://nodejs.org/api/single-executable-applications.html).
- Coste medido aquí: `node.exe` v24.19.0 pesa **92,8 MB** (`C:\Program Files\nodejs\node.exe`). El ejecutable de
  pkg o SEA ronda ese tamaño. Tauri existe en parte para no cargar con eso.
- Ventaja: `node:vm` sigue igual, y youtubei.js corre en su plataforma «oficial» (node).
- El cortacircuitos tendría que vivir en el sidecar, o pasar `fetch` a Rust como en 4.1.

---

## 5. Trampas encontradas

1. **Token ligado al visitor en rustypipe.** El `pot=` del stream lo liga al visitorData o al Data Sync ID
   (`rustypipe/src/client/player.rs:147-172`). BitChord lo liga al vídeo porque lo otro corta a ~1 MiB
   (`src/potoken.js:102-108`). La documentación de rustypipe-botguard aún describe el método antiguo («Stream URLs
   need … session-bound PO token»).
2. **`2AMB` no está en ningún crate.** Ningún crate pone `params` en el `/player` (búsqueda de `2AMB` y `params` en
   innertube-rs, rustypipe y rusty_ytdl). Los dos primeros clientes de `CLIENTS` necesitan un POST en crudo en
   cualquier opción Rust.
3. **innertube-rs lee `.env` en sesiones anónimas.** Si la sesión se crea sin cookie, lee `.env` del directorio actual
   y toma `INNERTUBE_COOKIE` (`src/core/session.rs:197-203`, `src/log.rs:96-108`). Una sesión «anónima» para los
   móviles podría acabar con cookies sin avisar: YouTube responde 400 a los móviles con cookies (`src/yt.js:570-572`).
   Hay que crearla con `generate_session_locally` o con `cookie: Some("")`, y comprobarlo.
4. **innertube-rs guarda cookies.** Su `reqwest::Client` usa `cookie_store(true)` (`session.rs:206-211`) y se crea por
   dentro, sin `fetch` inyectable como el de youtubei.js. Guarda los `Set-Cookie` de las respuestas (puede mezclar
   identidades) y obliga a poner el cortacircuitos alrededor de cada llamada, no en el transporte.
5. **innertube-rs tiene su propio respaldo de clientes.** Sin cliente explícito, si el `/player` falla, prueba él solo
   `ANDROID_VR`, `ANDROID` e `IOS` (`src/endpoints/player.rs:10-25`, `:87-120`). Eso rompe el orden de `CLIENTS`, el
   banquillo y la cuenta de fallos del cortacircuitos (ADR-002 exige conservarlos). Hay que pasar siempre `client`.
6. **Descifrado por regex.** innertube-rs busca la función `n` con una regex sobre `base.js` y ejecuta el player
   entero sin plazo (`decipher.rs:46-90`); youtubei.js usa un AST. Con cada cambio de `base.js` es lo primero que se
   rompe, y un bucle infinito no tendría `timeout` (BitChord pone 5 s).
7. **Los tokens se generan al resolver, no se reciben de fuera.** innertube-rs acepta `po_token` pero no lo genera, y
   el de sesión se aplica a todas las peticiones (`player.rs:58-62`). BitChord genera uno por vídeo y solo para los
   clientes `pot: true`: hay que pasarlo por petición.
8. **El CHANGELOG de innertube-rs es el de YouTube.js**: no sirve para seguir los cambios del crate.
9. **`eval` de Tauri no devuelve valores, y `eval_with_callback` no espera promesas ni avisa de excepciones en
   Windows.** El código de `po_token.html` es asíncrono: hay que devolver el resultado por `invoke`.
10. **`on_web_resource_request` solo funciona con el protocolo `tauri`.** No sirve para bloquear la red de BotGuard
    si la página tiene origen youtube.com: hace falta `with_webview` + `webview2-com`.
11. **Sin `background_throttling` en Windows.** El sondeo `setInterval(…, 1)` de `po_token.html:51-64` puede ir
    más lento en una ventana oculta.
12. **Bloqueos al crear ventanas o leer cookies.** En Windows, `WebviewWindowBuilder::new` y `Webview::cookies()`
    pueden bloquearse si se llaman desde comandos síncronos (documentación de ambos). Tienen que ser comandos
    `async`. Esto afecta también a `src/auth.js` (leer la cookie de Google tras el inicio de sesión).
13. **Clientes y user agents.** Los user agents de `mediaHeadersFor` (`src/yt.js:444-447`, ANDROID 21.26.364,
    IOS 21.26.4) no coinciden con la `clientVersion` que pone youtubei.js (ANDROID 21.03.36, IOS 20.11.6,
    `Constants.ts:26-58`). Funciona hoy. Si el port cambia uno sin el otro, el comportamiento cambia: hay que copiar
    los dos tal cual.
14. **`rustypipe` necesita descifrar en Android.** Solo `Ios` se salta el descifrado (`mod.rs:100-102`), aunque la
    documentación del enum diga «no obfuscated stream URLs» para Android (`:83-87`). Sin evaluador JS, ni
    `ANDROID (2AMB)` está garantizado.
15. **youtubei.js en un webview no puede usar el `fetch` del navegador**: CORS y cabeceras prohibidas. Todo tiene que
    pasar por Rust.

---

## 6. Recomendación

**Por fases, con youtubei.js dentro de un webview oculto y todo lo demás en Rust.**

1. **Pasa a Rust ya (no depende de crates de YouTube):**
   - el transporte HTTP (`reqwest`);
   - el cortacircuitos de `src/yt.js:24-70`, copiado tal cual;
   - el proxy de `src/proxy.js`, `probe()` y `mediaHeadersFor`/`chunkSizeFor`;
   - la orquestación de `resolveUncached`: el orden de `CLIENTS`, `clientScore`, el banquillo, el plan
     anónimo/con sesión, la caché de URLs y `unplayable`;
   - el gestor de PO tokens (Create, GenerateIT, TTL, fallos).
2. **Queda en JS, en webviews ocultos de Tauri:**
   - (a) `assets/po_token.html`, sin cambios, en una ventana con `data_directory` propio y la red bloqueada con
     WebView2 `WebResourceRequested`; devuelve resultados por `invoke`;
   - (b) youtubei.js 18 con un `fetch` que delega en el comando Rust del punto 1, para el catálogo, la cuenta, la
     normalización y el descifrado (`/player` + `decipher`).
   No hace falta Node, la lógica de `src/yt.js` no cambia y el cortacircuitos queda en Rust para todas las
   peticiones.
3. **Más adelante, unidad por unidad** (`rust-anything record/diff` contra la salida de youtubei.js):
   - pasar a Rust los `/player` de `ANDROID (2AMB)` e `IOS (2AMB)` con POST en crudo, más el descifrado `n` con
     **rquickjs** (con `set_interrupt_handler` = 5 s), empezando por innertube-rs (`post_innertube_client` +
     `PlayerDecipherer`) o el método de ytdlp-ejs;
   - pasar las operaciones de cuenta a **ytmapi-rs** (la única biblioteca madura y activa para eso), con un
     `reqwest::Client` propio que lleve el cortacircuitos.
   Solo cuando el `diff` salga limpio se retira la unidad de youtubei.js correspondiente.
4. **Descartados:** rustypipe (sin versión desde abril de 2025, token ligado al visitor, sin inicio ni escritura) y
   rusty_ytdl (sin versión desde agosto de 2024, sin YTM, sin PO token).
5. **Plan B** si el webview no sirve para youtubei.js o BotGuard: sidecar Node (~93 MB) para youtubei.js, o
   `rustypipe-botguard` (V8) para los tokens.

Por qué no «todo en Rust ya»: ningún crate reúne inicio de YTM, escritura en la cuenta, `params` del `/player` y
tokens ligados al vídeo. El que más se acerca (innertube-rs) tiene 3 meses, un solo dueño y las trampas 3 a 7. Y
youtubei.js es lo que hoy funciona, con 5.447 estrellas y versión 18.3.0 del 2026-10-23 (registro de npm).

---

## 7. Preguntas que tiene que decidir Iván

1. **¿Aceptas JS dentro de la app Rust** (youtubei.js y `po_token.html` en webviews ocultos) como solución
   intermedia, o el objetivo es cero JS fuera de `renderer/`?
2. **Si el webview no sirve, ¿prefieres sidecar Node (~93 MB más en el instalador) o V8 embebido**
   (`rustypipe-botguard`/deno_core) para BotGuard?
3. **¿Se actualiza youtubei.js de 18.1.0 a 18.3.0** antes de grabar el comportamiento de referencia, o se graba con
   la 18.1.0 actual?
4. **Prueba necesaria en este PC:** ¿BotGuard genera tokens válidos desde el origen `tauri://` o hace falta simular
   `https://www.youtube.com`? Decide si basta con el protocolo de la app o hace falta `with_webview` + `webview2-com`.
5. **¿Una o dos ventanas ocultas** (BotGuard y youtubei.js juntos o separados)? Recomiendo dos.
6. **¿Se aceptan crates de un solo mantenedor** (innertube-rs) para la fase 3, o solo los más asentados (ytmapi-rs)
   y el resto propio?
7. **Licencias:** rustypipe es GPL-3.0 (compatible con BitChord, GPL-3.0); innertube-rs, ytmapi-rs y rquickjs son
   MIT. ¿Algún requisito además de la compatibilidad con GPL-3.0?
