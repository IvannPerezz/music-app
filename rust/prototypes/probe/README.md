# Prototipos de riesgo (ADR-014)

App Tauri mínima para comprobar en el PC de Iván lo que la investigación no puede asegurar. No
forma parte de la app.

```powershell
cd rust\prototypes\probe
cargo run
```

El registro va a `%TEMP%\bitchord-probe.log`.

| Prueba | Qué hacer | Pasa si |
| --- | --- | --- |
| (d) BotGuard | Botón «Probar BotGuard», o `cargo run -- --auto-botguard <id>` sin interfaz | Da un token del mismo tamaño que Electron (`npx electron rust/prototypes/probe/electron-baseline.mjs <id>`) |
| (b) Audio | «Reproducir», luego minimizar 6 min o «Ocultar 6 min» | El informe dice «Sin cortes» y se oye el pitido cada segundo todo el rato |
| (c) Controles de Windows | Con el audio sonando, panel de volumen de Windows o teclas multimedia | Aparece «BitChord prueba — Prototipo» y las acciones salen en la lista |
| (a) Login de Google | «Abrir inicio de sesión», iniciar sesión, «Comprobar» | Llega a YouTube Music y hay `SAPISID` |

`validate.mjs` intenta además la prueba funcional del token (leer el audio a 2,5 MiB con y sin
token), pero hoy no distingue: YTMUSIC sirve sin token y WEB/MWEB no dan URL.
