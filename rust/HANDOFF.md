# Relevo

Para una sesión nueva: lee `MAP.md` y después esto. Carga el skill `rust-anything`
(guía `whole-app.md`), adaptado por ADR-024 a ADR-026.

## Dónde está el port (2026-11-29)

- Prototipos de ADR-014: los cuatro pasan (`MAP.md`, sección Prototipos).
- Ola 0 (esqueleto), ola 1 (Ajustes) y Música local (ola 2) terminadas. La interfaz en Tauri
  carga la barra lateral sin errores y se para en `home` (grupo YouTube).
- Fallback: 589/744 llamadas grabadas (79,2 %).
- Siguiente: **Letras** (ola 2), según ADR-029. Se leyó `src/lyrics.js`, no hay nada portado:
  - 12 proveedores HTTP (lrclib, kugou, simpmusic, unison, lyricsplus con carrera de espejos,
    binilyrics con `norm()` NFD + `\p{L}\p{N}`, netease, betterlyrics, musixmatch y spicy con la
    sesión de Spotify, youtube con `ytLyrics` de `src/yt.js`) y caché por `proveedor|id`.
  - En modo mock `lyrics` sale de `src/mock.js`: hay que grabar sin `BITCHORD_MOCK` (ADR-029),
    y `musixmatch`, `spicy` y `youtube` dependen de Spotify/YouTube (grupos posteriores).
- Después: Scrobbling y Discord con servidores falsos (ADR-029) y WebDAV.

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
