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

## Prototipos (ADR-014), antes de cualquier unidad

| Prototipo | Estado | Resultado |
| --- | --- | --- |
| (a) Login de Google en WebView2 | done (2026-11-29) | Con UA de Firefox y el script de `src/login-preload.cjs`, Google rechaza (`/v3/signin/rejected`). Sin disfraz (WebView2 tal cual, como Edge) Iván inició sesión: llegó a `music.youtube.com` con 21 cookies y `SAPISID`. ADR-023. |
| (b) Audio minimizado / en la bandeja > 5 min | done (2026-11-29) | Pasa con la ventana oculta (como en la bandeja) 360 s: el audio avanzó 360 s (100 %), sin `waiting`/`stalled`, y los temporizadores siguieron cada 2 s. WebView2 no avisó del cambio de visibilidad (`visibilityState` siguió en `visible`). No se probó minimizar, que es el caso más suave. |
| (c) `mediaSession` → controles multimedia de Windows | done (2026-11-29) | Pasa: Windows envió `play`, `pause`, `nexttrack` y `previoustrack` a la página. |
| (d) BotGuard genera PO tokens desde Tauri | done (2026-11-29) | Pasa. Con `po_token.html` sin cambios en una ventana oculta (origen `http://tauri.localhost`) da tokens de 86 bytes y TTL de 720 min, igual que la app Electron (85–86 bytes, 720 min). Pendiente para la unidad: bloquear la red de la página como hace Electron (`WebResourceRequested`). La prueba funcional no distingue: hoy YTMUSIC sirve el audio a 2,5 MiB con y sin token, y WEB/MWEB no dan URL (`validate.mjs`). |

## Unidades

Estados: `open`, `claimed by <sesión> <fecha>`, `done`, `waiting` (esperando una
investigación o un ADR), `keep` (se queda en JS), `replaced` (no se porta: se sustituye).

| Ola | Unidad | Estado | Nota |
| ---: | --- | --- | --- |
| 0 | `src/vis-files.js` | open | |
| 0 | `src/automix-files.js` | open | |
| 0 | `src/discord.js` | open | |
| 0 | `src/mux/` | open | |
| 0 | `src/settings.js` | open | |
| 0 | `src/spotify-match.js` | open | |
| 0 | `src/potoken.js` | waiting | `research/youtube.md` (ADR-002) |
| 1 | `src/i18n.js` | open | |
| 2 | `src/playlists.js` | open | |
| 2 | `src/fonts.js` | open | |
| 2 | `src/backup.js` | open | |
| 2 | `src/auth.js` | waiting | `research/electron-to-tauri.md` (ADR-009) |
| 2 | `src/scrobble.js` | open | |
| 2 | `src/spotify-web.js` | open | |
| 2 | `src/canvas.js` | open | |
| 2 | `src/sources/` | open | |
| 2 | `src/yt.js` | waiting | `research/youtube.md` (ADR-002) |
| 3 | `src/lyrics.js` | open | |
| 3 | `src/local.js` | open | |
| 3 | `src/spotify-sync.js` | open | |
| 4 | `src/downloads.js` | open | |
| 4 | `src/mock.js` | open | ADR-012 |
| 5 | `src/proxy.js` | waiting | depende de `src/yt.js` (ADR-010) |
| 6 | `main.js` | waiting | `research/electron-to-tauri.md` (ADR-001, ADR-008) |
| - | `preload.cjs` | replaced | shim de Tauri (ADR-008) |
| - | `loader.js` | replaced | actualizador de Tauri (ADR-003) |
| - | `scripts/` | replaced | empaquetado de Tauri (ADR-003) |
| - | `src/login-preload.cjs` | replaced | WebView2 sin disfraz (ADR-023) |
| - | `src/spotify-login-preload.cjs` | waiting | por probar con Spotify como en ADR-023 |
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
