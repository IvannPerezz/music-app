# Relevo

Para una sesión nueva: lee `MAP.md` y después esto. Carga el skill `rust-anything`
(guía `whole-app.md`), adaptado por ADR-024 a ADR-026.

## Dónde está el port (2026-12-01)

- Prototipos de ADR-014: los cuatro pasan (`MAP.md`, sección Prototipos).
- Ola 0 (esqueleto), ola 1 (Ajustes) y Música local (ola 2) terminadas. La interfaz en Tauri
  carga la barra lateral sin errores y se para en `home` (grupo YouTube).
- Fallback: 589/744 llamadas grabadas (79,2 %).
- Letras terminadas (salvo los 3 proveedores que dependen de Spotify y YouTube).
- Olas 0 a 2 terminadas. Ola 3: índice de descargas, `mux` y actualizaciones (salvo descargar
  e instalar de verdad, ADR-020). Spotify, `download` y la copia de configuración dependen de
  YouTube: pasan a la ola 4.
- YouTube en modo mock (4a) terminado: en mock, la app de Tauri ya tiene casi todo. Fallback de
  las grabaciones: 15,5 % (Spotify, `yt-covers`, copia de configuración y llamadas al YouTube
  de verdad).
- YouTube de verdad en marcha (4b, ADR-030): `src/yt.js` en la ventana oculta `yt` (protocolo
  `bcyt`, `rust/app/src/ytweb/`). Catálogo sin sesión comprobado en vivo contra Electron.
- Audio hecho (4c): `potoken.rs`, `sources.rs`, `proxy.rs`; suena con YouTube de verdad.
- Login hecho (4d, `login.rs`); falta probarlo con Iván en una ventana visible.
- Portadas animadas (4e) hechas: `canvas.rs`, `canvas-for` 38/38 (servidor falso) y 8/8 en vivo.
  Fallback de las grabaciones: 137/861 (15,9 %).
- Spotify (ADR-031): (a) mock y (b) Spotify falso hechos (`spotify.rs`, `rust/spotify-match-rs`
  con `rust-anything gate` en verde). Fallback: 11/994 (1,1 %; solo la copia de configuración).
  Prueba de humo regrabada (ADR-035) y OK. (c) hecho: `spotify_web.rs` (login en WebView2, token y
  `seenOps` con `WebResourceRequested`), probado con Iván. (d): lectura en vivo OK (29 listas); falta comparar `count` (null en 28)
  con Electron y, solo con permiso expreso, sincronizar una playlist de prueba.
  Probar el login: `BITCHORD_HIDE_WINDOW=1 BITCHORD_LOGIN_VISIBLE=1 BITCHORD_USERDATA=<tmp>
  BITCHORD_YT_CHECK=<salida> BITCHORD_YT_CHECK_IN=<llamadas .jsonl SIN BOM> BITCHORD_YT_CHECK_CH=...`.
- `ytweb::shim` acepta `shims.js` con CRLF (Git en Windows lo saca así en un worktree nuevo).
- Descargas (`download`) hechas (ADR-036). Fallback: 11/1238 (0,9 %, solo la copia de
  configuración). Siguiente: copia de configuración y «Ventana y sistema».
- Funciones puras: `rust-anything bridge/record/gate` (como `rust/spotify-match-rs`, ADR-032).
- Para el resto, `rust-anything gate` no se aplica: pide un crate de `bridge` y aquí la prueba es `ipc-replay`
  más fmt, clippy y tests (ADR-024, ADR-026). Esos son el «gate» de cada grupo.
- Probar sin ventanas: `BITCHORD_HIDE_WINDOW=1` y lanzar el .exe de desarrollo con
  `Start-Process -WindowStyle Hidden` (si no, sale su consola). `BITCHORD_YT_CHECK=<salida>` y
  `BITCHORD_YT_CHECK_IN=<grabación>` + `BITCHORD_YT_CHECK_CH=<canales>` repiten llamadas grabadas;
  `compare-live.mjs` las compara.
- Ojo: `host.js` sustituye `fetch`, pero el IPC de Tauri también lo usa: las URLs de
  `ipc.localhost` van al fetch original (si no, la página se bloquea).
- `ipc-replay`: las pasadas `smoke-*` se reproducen con `BITCHORD_MOCK_ACCOUNT=1`; un canal que
  responde «no portado» en ese modo cuenta como pendiente.
- Casos: `"env"` pone variables de entorno; `"$USERDATA"` en los archivos de partida es la
  carpeta de datos, y `ipc-replay` cambia la grabada por la suya en todo lo comparado.
- `os_crypt.rs` (safeStorage) ya está y es compatible con Electron: sirve para `auth.bin`.
- La comprobación de la interfaz en Tauri (`BITCHORD_UI_CHECK`) abre una ventana: pedir permiso
  a Iván antes.
- Servidores falsos: un caso con `"fakes": {"VARIABLE": "script.mjs"}`; el script escribe
  «PORT n» o «VALUE x» y guarda lo recibido en el archivo de argv[2]; `ipc-replay` lo compara.
- Discord: grabaciones y replay ponen `BITCHORD_DISCORD_PIPE` a una tubería que no existe, para
  no tocar nunca el Discord de Iván. `tests/smoke.mjs` (sin tocar) sí puede conectarse a él.

## Ventanas

Iván no quiere ventanas en pantalla sin avisar. `record-calls.mjs` arranca Electron con
`BITCHORD_HIDE_WINDOW=1` (en `main.js`, solo en esta rama): la ventana nunca se muestra. La app
Tauri y `tests/smoke.mjs` sí abren ventana: avisa antes.

## Cómo se trabaja un grupo

1. Reclámalo en `MAP.md`.
2. Lee los archivos de origen del grupo y `RULES.md` (`rust-anything rules <repo>`).
3. Porta los canales en `rust/app/src/channels/<grupo>.rs`, añádelos a `PORTED` y a `handle` en
   `rust/app/src/channels/mod.rs`.
4. `cd rust/app; cargo run --bin ipc-replay`: todos los canales del grupo en OK.
5. `cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test`.
6. Comprueba la interfaz: `BITCHORD_UI_CHECK=<json> BITCHORD_MOCK=1 BITCHORD_USERDATA=<tmp>
   target/debug/bitchord.exe` escribe el estado de la página y sale.
7. Marca el grupo `done` en `MAP.md` con el resultado de `ipc-replay`.

En una sesión nueva en otro checkout: `node_modules` puede ser un enlace (junction) al de `main` si
`package-lock.json` es igual (`git diff origin/main -- package-lock.json`).

Para grabar más casos: `BITCHORD_RECORD_IPC=<archivo.jsonl> node tests/smoke.mjs` desde la raíz
del repo (necesita `npm ci` y el binario de Electron: `node node_modules/electron/install.js`).

Casos concretos (archivos de partida, llamadas, archivos finales a comparar):
`rust/app-cases/calls/<caso>.json` y `node rust/app-cases/record-calls.mjs [caso]`. Abre una
ventana de Electron por caso y la cierra con `taskkill /T` (sin cerrar la ventana, para que
`windowBounds` no entre en los archivos comparados).

Los bytes viajan como `{"$bytes": "<base64>"}` en los dos sentidos (shim y grabación).

## Avisos

- `settings-set` con un parche que no es objeto guarda y luego da error (`'discordRpc' in
  patch`); el port lo hace igual.
- `tests/check_settings_constants.mjs` compara `DEFAULTS` y `LYRICS_PROVIDERS` de Rust con los
  de `src/settings.js`: ejecútalo si cambian en `main`.

- El primer `node tests/smoke.mjs` tras instalar falló una vez con `TimeoutError`; la segunda y
  tercera pasada salieron bien.
- `lyrics` se llama un número distinto de veces en cada pasada (113 y 125): depende del tiempo.
- Canales como `proxy-port`, `app-info` o `window-control` no pasan por `wrap()` y no se graban:
  van por `bc_raw` en el shim.
