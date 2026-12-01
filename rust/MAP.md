# Mapa del port a Rust

**Objetivo:** BitChord como app Tauri para Windows x64: backend en Rust (lo que hoy hacen
`main.js` y `src/`), con la interfaz actual de `renderer/` en el webview. La versión Electron
sigue siendo la oficial hasta la paridad. Rama `rust-port`.

Al empezar una sesión: lee este archivo y después `HANDOFF.md` si existe. Reclama una unidad aquí
antes de portarla. El estado medido está en `PORT_MAP.md` (`rust-anything map --write`).

## Decisiones (`DECISIONS.md`)

- ADR-001 Tauri como forma de la app
- ADR-002 Investigar YouTube antes de decidir cómo portarlo
- ADR-003 Alcance completo, actualizador de Tauri
- ADR-004 Trabajo en la rama `rust-port`
- ADR-005 Paradas después de cada ola
- ADR-006 Solo Windows x64; Electron sigue siendo la oficial hasta la paridad
- ADR-007 Criterio de equivalencia
- ADR-008 `window.bc` se conserva con un shim sobre Tauri
- ADR-009 Mismos datos en `%APPDATA%\BitChord`
- ADR-010 Reproducción por el proxy local
- ADR-011 Automix y visualizador se quedan en el webview
- ADR-012 Modo mock en Rust y base asíncrona
- ADR-013 youtubei.js y BotGuard en webviews ocultos como paso intermedio
- ADR-014 Ola de prototipos antes de portar
- ADR-015 Grabar con youtubei.js 18.1.0
- ADR-016 Spotify se vuelve a vincular
- ADR-017 Versión puente 0.6.71 para cola, posición e historial
- ADR-018 Las dos apps conviven
- ADR-019 Botones de la barra de título en HTML
- ADR-020 `tauri-plugin-updater` con clave de firma
- ADR-021 Alternativa si Google bloquea el login en WebView2
- ADR-022 Se quita la opción "GPU dedicada"
- ADR-023 Login de Google en WebView2 sin disfraz de Firefox
- ADR-031 Spotify en cuatro partes
- ADR-032 Las funciones puras de Spotify pasan por `bridge`/`gate`
- ADR-033 Inicio de sesión de Spotify en WebView2 sin disfraz
- ADR-034 Pruebas de Spotify en vivo: solo lectura salvo permiso
- ADR-035 Llamadas a la vez y horas en `ipc-replay`
- ADR-036 Descargas con un YouTube falso y archivos comparados por hash

## Prototipos (ADR-014), antes de cualquier unidad

| Prototipo | Estado | Resultado |
| --- | --- | --- |
| (a) Login de Google en WebView2 | done (2026-11-29) | Con UA de Firefox y el script de `src/login-preload.cjs`, Google rechaza (`/v3/signin/rejected`). Sin disfraz (WebView2 tal cual, como Edge) Iván inició sesión: llegó a `music.youtube.com` con 21 cookies y `SAPISID`. ADR-023. |
| (b) Audio minimizado / en la bandeja > 5 min | done (2026-11-29) | Pasa con la ventana oculta (como en la bandeja) 360 s: el audio avanzó 360 s (100 %), sin `waiting`/`stalled`, y los temporizadores siguieron cada 2 s. WebView2 no avisó del cambio de visibilidad (`visibilityState` siguió en `visible`). No se probó minimizar, que es el caso más suave. |
| (c) `mediaSession` → controles multimedia de Windows | done (2026-11-29) | Pasa: Windows envió `play`, `pause`, `nexttrack` y `previoustrack` a la página. |
| (d) BotGuard genera PO tokens desde Tauri | done (2026-11-29) | Pasa. Con `po_token.html` sin cambios en una ventana oculta (origen `http://tauri.localhost`) da tokens de 86 bytes y TTL de 720 min, igual que la app Electron (85–86 bytes, 720 min). Pendiente para la unidad: bloquear la red de la página como hace Electron (`WebResourceRequested`). La prueba funcional no distingue: hoy YTMUSIC sirve el audio a 2,5 MiB con y sin token, y WEB/MWEB no dan URL (`validate.mjs`). |

## Grupos de canales (ADR-024, ADR-026)

Un grupo está `done` cuando `cargo run --bin ipc-replay` (en `rust/app`) da OK en todos sus
canales grabados. Casos: `rust/app-cases/ipc/` (ADR-025: `BITCHORD_RECORD_IPC` + `node
tests/smoke.mjs`). Estados: `open`, `claimed by <sesión> <fecha>`, `done`, `waiting`.

| Ola | Grupo | Canales | Archivos de origen | Estado |
| ---: | --- | --- | --- | --- |
| 0 | Esqueleto | ventana, `bc`/`bc_raw`/`bc_send`, shim, `gpu-start`, `app-info`, `window-control`, `set-fullscreen` | `main.js`, `preload.cjs` | done (2026-11-29) |
| 1 | Ajustes | `settings-get/set/defaults`, `lyrics-providers`, `font-status/import/faces`, `app-relaunch` | `src/settings.js`, `src/fonts.js`, `src/i18n.js` | done (2026-11-29): `ipc-replay` OK en todos (settings-set 54/54, settings-get 22/22, font-faces 11/11…) y `settings.json` igual byte a byte en 3 casos. Los efectos de `settings-set` en otros grupos (Discord, idioma de YouTube, bandeja, carpetas locales) quedan en `Host::settings_changed` para cada grupo. `font-import` sin grabación: cubierto por tests. |
| 3 | Copia de configuración | `config-export/open/apply` | `src/backup.js` (zip con `fflate`) | open: después de Spotify y portadas, porque su manifiesto cuenta portadas y enlaces de Spotify que crean esos grupos |
| 2 | Música local | `local-*`, `local-folder-*` | `src/local.js`, `src/playlists.js` (`coverPath`) | done (2026-11-29): `ipc-replay` OK en los 10 canales (local-folders 16/16, local-tracks 3/3, local-details 4/4…) y `local-folders.json` igual; también con los 3 FLAC de Iván (caso privado, sin subir). FLAC y WAV con lectores propios que copian music-metadata (exacto); MP3/M4A/Opus/Ogg con lofty (ADR-027, sin grabaciones); WMA y WebM sin datos técnicos ni etiquetas (lofty no los lee). `local-folder-cover-data` y `local-folder-open` sin grabación. |
| 2 | WebDAV | `webdav-*` | `src/sources/webdav.js` | done (2026-11-29): contra un WebDAV falso (`fakes/webdav.mjs`, puerto fijo 47871) los 6 canales OK, las peticiones (con la contraseña descifrada en `Authorization`) y `webdav-index.json` iguales. Contraseñas con `os_crypt.rs`, compatible con `safeStorage` en los dos sentidos (`fixtures/safestorage-check.mjs`). `source()` para el proxy, sin probar. (`src/sources/index.js` y `jiosaavn.js` son del grupo Audio y proxy.) |
| 2 | Letras | `lyrics`, `spicy-test` | `src/lyrics.js` | done (2026-11-29) salvo `musixmatch`, `spicy` y `youtube`, que esperan a Spotify y YouTube (responden «no portado»). Modo mock: 238/238. lrclib con servidor falso (`fakes/lrclib.mjs`): 12/12, URL incluida. En vivo (sin subir, ADR-029): 124/137; las 13 diferencias son de lrclib, que da 429 a peticiones seguidas. |
| 2 | Scrobbling y Discord | `listenbrainz-validate`, `lastfm-*`, `player-state` | `src/scrobble.js`, `src/discord.js` | done (2026-11-29): contra servidores falsos (`fakes/scrobble.mjs`, `fakes/discord.mjs`), las 7 peticiones a ListenBrainz, las 7 a Last.fm (firma comprobada), los 24 mensajes a Discord y `settings.json`, iguales y en el mismo orden; los 4 canales OK. Grabaciones y replay nunca usan el Discord de verdad (`BITCHORD_DISCORD_PIPE`). |
| 3 | Descargas (índice) | `downloads`, `download-cancel/remove/show`, `choose-folder` | `src/downloads.js` | done (2026-11-29): `calls/downloads-index.json` (archivos en la carpeta de datos con `$USERDATA`) OK, también los archivos borrados y `downloads.json`. |
| 3 | Remux y etiquetas | (sin canal: lo usa `download`) | `src/mux/` | done (2026-11-29): `rust/app/src/mux.rs`, 71 casos sintéticos (`fixtures/mux-cases.mjs`) iguales byte a byte; test `js_outputs` con `BITCHORD_MUX_DIR`. |
| 4 | Descargar (`download`) | `download` | `src/downloads.js` → `run()` | done (2026-12-01): `downloads.rs` (cola de dos, rangos, 403 con otro cliente, reintentos, carátula, `.lrc`, remux). `calls/download-fake.json` (`fakes/download.mjs`, ADR-036): los 4 canales OK, `downloads.json` igual y los 9 archivos (Opus, M4A, carátulas, letra) iguales por hash; fallo sembrado detectado. Sin probar en vivo contra googlevideo. |
| 4 | Spotify | `spotify-*` | `src/spotify-web.js`, `src/spotify-sync.js`, `src/spotify-match.js` | claimed by sesión 2026-12-01 (ADR-031). (a) y (b) hechas: `spotify.rs`; puntuación en `rust/spotify-match-rs` (`rust-anything gate` pasa, 881/881 exactos, ADR-032). `calls/spotify-mock.json` y `calls/spotify-fake.json` (`fakes/spotify.mjs`, puerto 47874; 86 peticiones iguales): los 9 canales OK y `spotify.json` igual. Prueba de humo vuelta a grabar (ADR-035): OK entera. (c) hecho (2026-12-01): `spotify_web.rs`, login en WebView2 sin disfraz y token y `seenOps` con `WebResourceRequested`; Iván inició sesión y el perfil llegó por GraphQL. (d) en parte (2026-12-01): con permiso, `spotify-playlists` en vivo desde Rust lee sus 29 listas y «Me gusta». Sin comparar con Electron (su perfil de prueba no tiene sesión de Spotify): en 28 listas `count` sale `null`; comprobar si Electron da lo mismo. Sin probar en vivo: sincronizar (escribe en YouTube Music, ADR-034). |
| 3 | Actualizaciones | `update-*` | `src/updater.js` | done (2026-11-29) en parte: `update-check` igual (mock y GitHub falso, `fakes/github.mjs`); `update-download/install` solo en modo mock. Lo real queda «no portado» hasta decidir cómo se publica la app de Tauri (ADR-020). |
| 4a | YouTube en modo mock | los mismos canales | `src/mock.js` → `mock_yt.rs`; `src/playlists.js` → `playlists.rs`; cookie de `src/auth.js` → `auth.rs` | done (2026-11-29): la prueba de humo coincide en todos (home 23/23, account-playlists 38/38…). `yt-covers` responde pero sus grabaciones esperan a Spotify. |
| 4b | YouTube de verdad (catálogo) | `home`, `search`, `suggestions`, `album`, `playlist`, `artist`, `up-next`, `account*`, `library`, `history`, `rate`, `yt-*`, `yt-status`, `login-cookie`, `logout` | `src/yt.js` en la ventana oculta (ADR-030) | en curso (2026-11-29): funciona sin sesión. En vivo contra Electron, 9/13 llamadas iguales; las otras 4 difieren igual entre dos pasadas de Electron (variación de YouTube). Sin probar: con la sesión de Iván, `library`, `history`, `rate`, escribir en la cuenta. |
| 4c | Audio y BotGuard | `prefetch`, `refresh-stream`, `stream-info`, `proxy-port`, rutas del proxy | `src/yt.js` (`resolveStream`), `src/potoken.js`, `src/proxy.js` | hecho (2026-11-29): `potoken.rs` (BotGuard en la ventana oculta «potoken»), `sources.rs` (JioSaavn), `proxy.rs` (axum, puerto 47831). Prueba oculta: 3 MB servidos de 2 canciones (206 audio/webm, cliente ANDROID (2AMB), itag 251); proxy mock comprobado. Falta: bloquear la red de la ventana de BotGuard (WebResourceRequested). |
| 4d | Login de Google | `login` | `src/auth.js` (ventana, ADR-023) | hecho (2026-11-30): `login.rs`, WebView2 sin disfraz y datos aparte en `google-login/`. Prueba oculta: abre accounts.google.com, al cerrarla devuelve null, `logout` borra los datos (o deja `google-login.clear` si WebView2 aún los tiene abiertos). Falta: iniciar sesión de verdad (necesita a Iván y una ventana visible). |
| 4e | Animaciones de portada | `canvas-for` | `src/canvas.js` | done (2026-12-01): `canvas.rs`. Contra un servidor falso (`fakes/canvas.mjs`, puerto fijo 47873, `BITCHORD_CANVAS_URL`) los 18 casos de `calls/canvas-fake.json` y las 43 peticiones (token de Apple elegido, rechazado y vuelto a pedir, pausa de 30 min, puntuación, álbum por id y por URL, HLS, Tidal, comunidad, cachés) iguales; `canvas-for` 38/38 en `ipc-replay`. Funciones de texto contra las del original (`fixtures/canvas-text.mjs`, 71 cadenas trampa). En vivo (sin subir): 8/8 iguales a Electron. País con `GetLocaleInfoEx` como `app.getLocaleCountryCode()`. |
| 5 | Audio y proxy | `prefetch`, `refresh-stream`, `stream-info`, `proxy-port`, rutas HTTP | `src/proxy.js`, `src/vis-files.js`, `src/automix-files.js` (casos `app record --http`) | open |
| 5 | Ventana y sistema | bandeja, botones de miniatura, `set-progress`, `open-log`, `open-external` | `main.js` (Win32, `research/electron-to-tauri.md`) | open |
| 5 | Modo mock | datos de prueba para todos los grupos | `src/mock.js` (ADR-012) | open |

**Parada de la ola 2 (2026-11-29):** Ajustes, Música local, Letras, Scrobbling y Discord y WebDAV
terminados. `ipc-replay`: 26 de 52 canales grabados portados y todos OK; fallback 371/810 llamadas
(45,8 %). Lo que queda es YouTube, Spotify, Descargas, Actualizaciones, Copia de configuración y
Audio y proxy.

Medido el 2026-11-29 tras la ola 1: 35 de 88 canales tienen grabaciones (prueba de humo y 5
casos de `rust/app-cases/calls/`, 695 llamadas). Fallback: 585/695 llamadas (84,2 %). Los
canales sin grabar necesitan casos propios antes de portarse: un `.json` en
`rust/app-cases/calls/` y `node rust/app-cases/record-calls.mjs <caso>`.

## Archivos que no se portan

| Archivo | Estado | Nota |
| --- | --- | --- |
| `preload.cjs` | replaced | shim de Tauri (ADR-008) |
| - | `loader.js` | replaced | actualizador de Tauri (ADR-003) |
| - | `scripts/` | replaced | empaquetado de Tauri (ADR-003) |
| - | `src/login-preload.cjs` | replaced | WebView2 sin disfraz (ADR-023) |
| - | `src/spotify-login-preload.cjs` | replaced | WebView2 sin disfraz (ADR-033), probado con Iván |
| - | `renderer/`, `renderer/i18n/` | keep | ADR-001 |
| - | `renderer/automix/`, `renderer/visualizer/` (y sus `vendor/`) | keep | ADR-011 |

## Preguntas abiertas

- Plan B si los webviews ocultos dejan de servir para youtubei.js o BotGuard (sidecar Node o V8
  embebido): solo si hace falta (ADR-013).
- Crates de un solo mantenedor para pasar YouTube a Rust: al llegar a esa fase (ADR-013).
- `fflate`: crate por elegir al portar la unidad que lo usa. `music-metadata`: `lofty` + `symphonia`
  (`research/electron-to-tauri.md`).

## Fuera de alcance

- macOS y Linux (ADR-006).
- Reescribir la interfaz en una UI nativa de Rust (ADR-001).
