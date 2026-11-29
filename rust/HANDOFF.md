# Relevo

Para una sesión nueva: lee `MAP.md` y después esto. Carga el skill `rust-anything`
(guía `whole-app.md`), adaptado por ADR-024 a ADR-026.

## Dónde está el port (2026-11-29)

- Prototipos de ADR-014: los cuatro pasan (`MAP.md`, sección Prototipos).
- Ola 0 (esqueleto) terminada: `rust/app` compila, carga `renderer/` en Tauri con el shim de
  `window.bc` (`rust/app/src/shim.js`) y se para en el primer canal sin portar (`settings-get`).
- Fallback: 624/628 llamadas grabadas (99,4 %). Solo `gpu-start` está portado.
- Siguiente: ola 1, grupo **Ajustes** (`MAP.md`).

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

## Avisos

- El primer `node tests/smoke.mjs` tras instalar falló una vez con `TimeoutError`; la segunda y
  tercera pasada salieron bien.
- `lyrics` se llama un número distinto de veces en cada pasada (113 y 125): depende del tiempo.
- Canales como `proxy-port`, `app-info` o `window-control` no pasan por `wrap()` y no se graban:
  van por `bc_raw` en el shim.
