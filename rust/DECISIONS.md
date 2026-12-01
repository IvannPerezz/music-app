# Decisiones del port a Rust

Cada decisión es un ADR corto, numerado en orden y nunca renumerado. Si una decisión cambia, se
añade un ADR nuevo que la sustituye. Este archivo es la fuente de verdad del port.

## ADR-001: Tauri como forma de la app
Status: accepted (2026-11-29)
Context: BitChord es una app Electron. La interfaz (`renderer/`, ~7.000 líneas de HTML/CSS/JS) no
se puede grabar y comparar como un CLI o un servidor, y reescribirla en una UI nativa de Rust sería
casi otra app. El proceso principal (`main.js`, `src/`) sí es lógica portable.
Decision: La app en Rust es una app Tauri: el backend (lo que hoy hacen `main.js` y `src/`) en
Rust, y la interfaz actual de `renderer/` dentro del webview (WebView2 en Windows).
Consequences: `renderer/` se queda en JS/HTML/CSS (unidad `keep`); solo cambia cómo llama al
backend. Electron, `preload.cjs` y los IPC de Electron desaparecen al final.

## ADR-002: Investigar YouTube antes de decidir cómo portarlo
Status: accepted (2026-11-29)
Context: `src/yt.js` depende de youtubei.js 18 (inicio, búsqueda, biblioteca, `resolveStream`),
y `src/potoken.js` genera PO tokens con BotGuard en una ventana oculta. Es el núcleo de la app y
lo más frágil frente a cambios de YouTube.
Decision: Investigar primero las opciones en Rust (crates de YouTube, PO tokens en un webview
oculto de Tauri, conservar una parte en JS). Mientras tanto se portan las unidades que no
dependen de YouTube. El cortacircuitos de 429/403 y el orden de `CLIENTS` se conservan tal cual.
Consequences: `src/yt.js`, `src/potoken.js`, `src/proxy.js` y lo que dependa de ellos esperan a
`research/youtube.md` y a un ADR nuevo.

## ADR-003: Alcance completo, actualizador de Tauri
Status: accepted (2026-11-29)
Context: La app tiene descargas, música local, letras, Spotify, Discord, scrobbling, Automix y
visualizador. El sistema de actualización (`loader.js`, `update.bin`, `current.txt`) existe por
cómo Electron bloquea `app.asar`.
Decision: Se portan todas las funciones actuales. `loader.js` y el sistema `update.bin` se
sustituyen por el actualizador de Tauri, que lee las releases de GitHub de IvannPerezz/music-app.
Consequences: `loader.js` (bloqueado por código dinámico) no se porta: se reemplaza. Los
scripts de empaquetado (`scripts/`) se sustituyen por el empaquetado de Tauri.

## ADR-004: Trabajo en la rama `rust-port`
Status: accepted (2026-11-29)
Context: Iván trabaja desde más de un ordenador, y `main` publica versiones Electron.
Decision: Todo el port va en la rama `rust-port` del mismo repositorio, bajo `rust/`.
Consequences: `main` sigue publicando versiones Electron. Antes de cada ola se trae `main` a
`rust-port` y se ejecuta `rust-anything map` para ver qué cambió en el original.

## ADR-005: Paradas después de cada ola
Status: accepted (2026-11-29)
Context: El port durará muchas sesiones.
Decision: Se para para el visto bueno de Iván después de cada ola del plan, con informe de
unidades portadas, resultados de gate y diff, y lo que falta. Se actualizan `MAP.md` y
`HANDOFF.md` en cada parada.
Consequences: Ninguna ola empieza sin su visto bueno.

## ADR-006: Solo Windows x64; Electron sigue siendo la oficial hasta la paridad
Status: accepted (2026-11-29)
Context: BitChord se usa en Windows.
Decision: Objetivo único Windows x64. La versión Electron sigue siendo la oficial hasta que la de
Rust haga lo mismo; Iván decide cuándo cambiar.
Consequences: No hace falta compatibilidad con macOS ni Linux. El cambio final lo decide Iván.

## ADR-007: Criterio de equivalencia
Status: accepted (2026-11-29)
Context: Hay que decidir qué cuenta como "igual" al comparar el backend de Rust con el de JS.
Decision: Cada función del backend devuelve el mismo valor JSON que el original; el orden de las
claves no cuenta salvo donde la interfaz depende de él. Los textos que ve el usuario y los
errores que muestra la interfaz coinciden exactamente.
Consequences: `record` y `diff` comparan valores JSON. Un orden que sí llega a la interfaz
(listas, claves que se pintan en orden) se conserva con `Vec` o `indexmap`.

## ADR-008: `window.bc` se conserva con un shim sobre Tauri
Status: accepted (2026-11-29)
Context: La interfaz llama al backend con `api('canal', …)` sobre `window.bc` (lista `channels`
de `preload.cjs`) y escucha eventos main→renderer (lista `on`).
Decision: Mismos nombres de canal y de evento. Un shim pequeño en JS sustituye a `preload.cjs`
y traduce `window.bc` a `invoke` y eventos de Tauri.
Consequences: `renderer/` apenas cambia. Cada canal IPC de `main.js` es un comando de Tauri.

## ADR-009: Mismos datos en `%APPDATA%\BitChord`
Status: accepted (2026-11-29)
Context: Iván no debe perder ajustes, música local, portadas ni descargas al cambiar de app.
Decision: La app en Rust usa la misma carpeta y los mismos formatos (ajustes, índice local,
portadas de playlists, descargas, `bitchord.log`). `auth.bin` se decide aparte, con
`research/electron-to-tauri.md`.
Consequences: Los formatos en disco son contrato: se graban y se comparan como el resto.

## ADR-010: Reproducción por el proxy local
Status: accepted (2026-11-29)
Context: El `<audio>` de la interfaz lee de `src/proxy.js` en `127.0.0.1:47831`.
Decision: Se mantiene el modelo: el proxy (`/stream`, `/local`, `/cover`, `/plcover`,
`/webdav`…) se reescribe en Rust, con rangos y el cambio de cliente a mitad de canción.
Consequences: Las rutas, códigos de estado y cabeceras del proxy son contrato y se graban como
casos HTTP.

## ADR-011: Automix y visualizador se quedan en el webview
Status: accepted (2026-11-29)
Context: `renderer/automix/` (análisis, motor, vendor) y `renderer/visualizer/` corren en la
interfaz; los `vendor/` usan código dinámico.
Decision: Se quedan en JS dentro del webview. Solo pasa a Rust lo que hoy está en el proceso
principal (`main.js`, `src/`).
Consequences: Estas unidades son `keep`; no se portan.

## ADR-012: Modo mock en Rust y base asíncrona
Status: accepted (2026-11-29)
Context: `npm run mock` y la prueba de humo con capturas (`tests/smoke.mjs`) permiten probar sin
internet.
Decision: El modo mock se porta al backend de Rust para que la prueba de humo funcione contra la
app de Tauri. Base: tokio (asíncrono), axum (servidor HTTP del proxy y del mock), reqwest
(cliente HTTP).
Consequences: Los datos de prueba de `src/mock.js` se conservan.

## ADR-013: youtubei.js y BotGuard en webviews ocultos como paso intermedio
Status: accepted (2026-11-29)
Context: `research/youtube.md`: ningún crate de Rust cubre los clientes `2AMB`, los tokens
ligados al vídeo, el inicio de YTM y la escritura en la cuenta a la vez.
Decision: youtubei.js 18 (build web, con un `fetch` que delega en un comando Rust) y
`assets/po_token.html` corren en dos ventanas ocultas de Tauri. En Rust desde el principio: el
transporte HTTP, el cortacircuitos, el proxy, `probe()`, el orden de `CLIENTS` y el gestor de PO
tokens. Más tarde se pasan a Rust por partes (primero los `/player` móviles, luego la cuenta con
ytmapi-rs), cada parte con `record`/`diff` contra la salida de youtubei.js.
Consequences: No hace falta Node. El plan B (sidecar Node o V8 embebido) se decide solo si los
prototipos de ADR-014 fallan. Los crates de un solo mantenedor se deciden al llegar a esa fase.

## ADR-014: Ola de prototipos antes de portar
Status: accepted (2026-11-29)
Context: `research/electron-to-tauri.md` y `research/youtube.md` señalan riesgos que solo se
comprueban en el PC de Iván.
Decision: Antes de portar ninguna unidad se prueban: (a) login de Google en WebView2 con UA de
Firefox, (b) audio sin cortes con la ventana minimizada o en la bandeja más de 5 min, (c)
`navigator.mediaSession` en los controles multimedia de Windows, (d) BotGuard genera tokens
válidos desde Tauri. Si alguno falla, se para y se decide el plan B.
Consequences: Los prototipos viven en `rust/prototypes/` y no forman parte de la app.

## ADR-015: Grabar con youtubei.js 18.1.0
Status: accepted (2026-11-29)
Context: La app usa hoy youtubei.js 18.1.0; existe la 18.3.0.
Decision: El comportamiento de referencia se graba con la 18.1.0. Actualizar se hace aparte, en
`main`, y después se vuelve a grabar.
Consequences: Una actualización en `main` implica `record` de nuevo para las unidades de YouTube.

## ADR-016: Spotify se vuelve a vincular
Status: accepted (2026-11-29)
Context: La sesión de Spotify no pasa de Electron a Tauri.
Decision: Iván vuelve a vincular Spotify una vez tras el cambio.
Consequences: No se migra la sesión de Spotify.

## ADR-017: Versión puente 0.6.71 para cola, posición e historial
Status: accepted (2026-11-29)
Context: El `localStorage` de la interfaz (`bc.*`) no pasa a Tauri, porque cambia el origen.
Decision: Una versión Electron 0.6.71 guarda esas claves en un JSON que la app Tauri importa en su
primer arranque. Se publica cerca del cambio final.
Consequences: La app Tauri tiene un importador de ese JSON.

## ADR-018: Las dos apps conviven
Status: accepted (2026-11-29)
Context: Durante la prueba Iván tiene que poder volver a Electron.
Decision: Las dos apps comparten `%APPDATA%\BitChord`. La de Tauri vuelve a escribir `auth.bin`
en formato `v10` y tiene su propio acceso directo y su propio AUMID durante la prueba. El
`EBWebView` de Tauri va en `%LOCALAPPDATA%\<identifier>`.
Consequences: Los formatos en disco no pueden cambiar de forma incompatible.

## ADR-019: Botones de la barra de título en HTML
Status: accepted (2026-11-29)
Context: Tauri no tiene `titleBarOverlay`, así que no existe el modo `windowButtons:'windows'`.
Decision: Ese modo pasa a botones dibujados en HTML con el mismo aspecto.
Consequences: `renderer/` cambia en la barra de título.

## ADR-020: `tauri-plugin-updater` con clave de firma
Status: accepted (2026-11-29)
Context: ADR-003 sustituye `loader.js`/`update.bin` por el actualizador de Tauri, que exige
firmar las actualizaciones.
Decision: `tauri-plugin-updater` con las releases de GitHub. Se genera una clave de firma; la
privada la guarda Iván como secreto, fuera del repositorio.
Consequences: La clave pública va en la configuración de Tauri; sin la privada no se publica.

## ADR-021: Alternativa si Google bloquea el login en WebView2
Status: accepted (2026-11-29)
Context: Microsoft documenta que Google puede bloquear el inicio de sesión en WebView2.
Decision: Si falla, se usa la opción que ya existe de pegar la cookie, con un botón que abre el
navegador del sistema para copiarla.
Consequences: La ventana de login de Google se conserva solo si el prototipo (a) funciona.

## ADR-022: Se quita la opción "GPU dedicada"
Status: accepted (2026-11-29)
Context: `force_high_performance_gpu` no está garantizado en WebView2.
Decision: Se quita la opción; si hace falta, se usa la preferencia de gráficos por aplicación de
Windows.
Consequences: `renderer/` pierde ese ajuste.

## ADR-023: Login de Google en WebView2 sin disfraz de Firefox
Status: accepted (2026-11-29)
Context: Prototipo (a) de ADR-014. Con la identidad de Firefox de `src/auth.js` y
`src/login-preload.cjs` (UA, `userAgentData`, `window.chrome`…), Google rechaza el inicio de
sesión en WebView2 (`accounts.google.com/v3/signin/rejected`). Sin cambiar nada (WebView2 se
presenta como Edge) el inicio de sesión funciona y deja `SAPISID`.
Decision: La ventana de login de la app Tauri usa WebView2 tal cual: sin `user_agent` propio ni
script de inicio. `LOGIN_UA` y `src/login-preload.cjs` no se portan. ADR-021 queda como reserva
si Google lo bloquea más adelante.
Consequences: La unidad `src/auth.js` cambia de comportamiento a propósito en este punto; los
demás pasos (esperar a `music.youtube.com`, exigir `SAPISID` o `__Secure-3PAPISID`, guardar la
cookie) se conservan.

## ADR-024: Comprobar en el borde IPC/HTTP
Status: accepted (2026-11-29)
Context: La grabación por funciones de rust-anything (`bridge`/`record`) no sirve para la mayoría
de unidades del proceso principal: reciben objetos de Node (`res` en `src/vis-files.js` y
`src/automix-files.js`), funciones (`search` en `src/spotify-match.js`) o tienen efectos (socket
en `src/discord.js`, archivos en `src/settings.js`). En cambio, los 88 canales IPC pasan por
`wrap()` en `main.js`, y existen el modo mock y `tests/smoke.mjs`.
Decision: La prueba principal está en el borde: cada llamada de canal (nombre, argumentos,
respuesta `{ok,data,error}`) se graba en modo mock y con la prueba de humo, y el servidor local
con `rust-anything app record --http`. Cada canal o ruta portado tiene que dar la misma respuesta
(ADR-007), con un test que reproduce las grabaciones contra el backend de Tauri. `bridge`/`record`
se siguen usando donde encajan (funciones puras: `src/mux/`, partes de `src/lyrics.js`,
`src/local.js`, `src/spotify-sync.js`…).
Consequences: Los casos viven en `rust/app-cases/ipc/` y `rust/app-cases/http/`. La tasa de
fallback se mide por canal: canales grabados que el backend de Tauri aún no responde.

## ADR-025: Registro de llamadas IPC en `wrap()` (solo en `rust-port`)
Status: accepted (2026-11-29)
Context: ADR-024 necesita grabar las llamadas reales.
Decision: `wrap()` en `main.js` escribe cada llamada en un archivo JSONL cuando existe la
variable `BITCHORD_RECORD_IPC` (ruta del archivo). Sin la variable, no cambia nada. Solo en la
rama `rust-port`.
Consequences: `main` no cambia. Al traer `main` a `rust-port` se conserva este cambio.

## ADR-026: Orden de trabajo: esqueleto primero, luego canales por grupos
Status: accepted (2026-11-29)
Context: ADR-024 cambia la unidad de trabajo de "archivo de `src/`" a "grupo de canales". No hay
fallback posible al proceso principal de Electron desde Tauri.
Decision: Ola 0: esqueleto de la app Tauri (`rust/app`): ventana, comando `bc` con el sobre
`{ok,data,error}`, shim de `window.bc`, modo mock; la interfaz carga aunque los canales respondan
«no portado». Olas siguientes: los canales por grupos (ajustes, música local, descargas, letras,
Spotify, Discord…) y al final YouTube y el proxy. Cada grupo termina cuando sus grabaciones
coinciden. Los archivos de prueba de `src/mux/` se generan en modo mock si se puede; si no, con
dos o tres descargas de Iván solo en local, sin subirlas.
Consequences: La tabla de unidades de `MAP.md` pasa a ser una tabla de grupos de canales. La app
Tauri no es usable hasta que sus grupos estén portados; Electron sigue siendo la oficial
(ADR-006).

## ADR-027: Música local: etiquetas exactas, datos técnicos con margen
Status: accepted (2026-11-29). Excepción a ADR-007 para `src/local.js`.
Context: `src/local.js` toma de music-metadata textos técnicos con su propio vocabulario (códec,
contenedor, perfil) y su forma de calcular duración y bitrate. Copiarlo formato a formato son
semanas, e Iván casi no usa la música local (0 carpetas, 3 FLAC en el índice).
Decision: Coinciden exactamente: lo que sale de las etiquetas (título, artistas, álbum, pista,
disco, año, género, carátula, ReplayGain), los identificadores, el orden y las carpetas como
playlists. Con margen: duración ±1 s, bitrate ±2 %, y códec/contenedor/perfil traducidos al
vocabulario de music-metadata con una tabla. Las entradas de `local-index.json` que Electron ya
escribió no se vuelven a leer mientras el archivo no cambie.
Consequences: `ipc-replay` necesita reglas de margen por ruta JSON para estos canales.

## ADR-028: Archivos de prueba de la música local
Status: accepted (2026-11-29)
Context: ADR-027 necesita archivos de audio con etiquetas para grabar casos.
Decision: Se generan archivos WAV y FLAC con etiquetas (en el repo). Los 3 FLAC de Iván se usan
solo en local si siguen en su sitio: esos casos no se suben. MP3, M4A y Opus solo con tests de
Rust, salvo que Iván pase archivos.
Consequences: Los casos con archivos de Iván van en una carpeta ignorada por git.

## ADR-029: Letras en vivo, scrobbling y Discord con servidores falsos
Status: accepted (2026-11-29)
Context: En modo mock las letras salen de `src/mock.js`, y Last.fm, ListenBrainz y Discord envían
datos fuera de la app.
Decision: Letras: se graban llamadas reales (sin mock) a los proveedores públicos con unas 20
canciones conocidas y se repiten en Rust justo después; lo que un proveedor cambie entre pasadas
es ruido y se vuelve a comprobar. Last.fm y ListenBrainz: las dos versiones envían a un servidor
falso local y se compara lo enviado. Discord: una tubería falsa que hace de Discord y guarda los
mensajes. Nunca se envía nada a las cuentas de Iván.
Consequences: Las URL base de esos servicios y el nombre de la tubería de Discord tienen que
poder cambiarse con variables de entorno en las dos versiones (en `main.js` solo en `rust-port`).

## ADR-030: `src/yt.js` tal cual en una ventana oculta, con `fetch` por Rust
Status: accepted (2026-11-29). Concreta ADR-013 para la fase 1.
Context: youtubei.js 18.1.0 trae `bundle/browser.js` (ESM sin dependencias). `src/yt.js` solo
importa youtubei.js, `node:vm` (descifrado) e `i18n.js`. Una página no puede pedir a YouTube por
CORS, y en el navegador `fetch` no deja poner User-Agent, Origin ni Cookie.
Decision: Una ventana oculta de Tauri carga `src/yt.js` sin cambios desde un protocolo propio
(`bcyt`) con un import map: `youtubei.js` → `bundle/browser.js`, `node:vm` → `new Function`,
`i18n.js` → el mismo diccionario. Su `fetch` global lo hace Rust (`reqwest`), con todas las
cabeceras. `Platform.shim.server = true`, para que youtubei.js mande las mismas cabeceras que en
Node. Cada canal real de YouTube llama a la misma función de `yt.js` en esa ventana. El
cortacircuitos, la orquestación de clientes y la caché siguen en `yt.js` (JS) en esta fase.
Consequences: Lo que hace YouTube es lo mismo que en Electron, salvo: el descifrado sin límite
de 5 s (no hay `vm` con `timeout`), y la caché de youtubei.js en IndexedDB del webview en vez
de archivos. Se comprueba en vivo, llamada a llamada contra Electron, como las letras (ADR-029).
Para el instalador, los archivos que sirve `bcyt` se tendrán que empaquetar.

## ADR-031: Spotify en cuatro partes
Status: accepted (2026-12-01)
Context: El grupo Spotify (`spotify-*`) mezcla lógica que se puede comprobar sin nadie (modo
mock, lectura de la API GraphQL, emparejado con YouTube Music) con el inicio de sesión y el token
del reproductor web, que necesitan la cuenta de Iván y una ventana visible.
Decision: (a) modo mock; (b) la lectura de verdad (GraphQL, páginas, descripciones, emparejado,
sincronización) contra un Spotify falso con un token falso, como ADR-029; (c) inicio de sesión y
token en WebView2, con Iván; (d) pruebas en vivo con su cuenta. (a) y (b) sin pedir nada; antes
de (c) se avisa.
Consequences: `src/spotify-web.js` y `src/spotify-sync.js` aceptan en `rust-port` variables de
entorno para el servidor falso y el token falso.

## ADR-032: Las funciones puras de Spotify pasan por `bridge`/`gate`
Status: accepted (2026-12-01). Aplica ADR-024 a Spotify.
Context: `norm`, `similarity`, `artistScore` y `score` de `src/spotify-match.js` y `plainText`
de `src/spotify-sync.js` no tocan nada de fuera, pero no se exportan, y `bridge` solo ve exports.
Decision: En `rust-port` (nunca en `main`) se exportan esas funciones tal cual. Se portan con
`rust-anything bridge --end-state scaffold`, `record`, `diff` y `gate`; el crate es una
biblioteca de `rust/app`, que lo usa para `spotify-*`.
Consequences: `rust-anything gate` se aplica de verdad a esa unidad. En el lift desaparecen sus
bindings (scaffold).

## ADR-033: Inicio de sesión de Spotify en WebView2 sin disfraz
Status: accepted (2026-12-01). Como ADR-023 para Google.
Context: En Electron la ventana se presenta como Chrome y, en las páginas de Google, como
Firefox (`src/spotify-login-preload.cjs`). En WebView2 sin disfraz Google sí dejó entrar
(ADR-023).
Decision: WebView2 tal cual, sin cambiar la identidad ni el script de Firefox, con sus datos
aparte (`spotify-login/` en la carpeta de datos). Si «Continuar con Google» falla, queda el
inicio de sesión con correo y contraseña de Spotify.
Consequences: `src/spotify-login-preload.cjs` pasa a `replaced`. Hay que probarlo con Iván.

## ADR-034: Pruebas de Spotify en vivo: solo lectura salvo permiso
Status: accepted (2026-12-01)
Context: Leer las playlists y vincularlas «solo en BitChord» no escribe nada; sincronizar una
copia escribe en la cuenta de YouTube Music de Iván.
Decision: En vivo, solo lectura y vínculos «solo en BitChord», pidiendo permiso antes de cada
prueba. Escribir en YouTube Music solo si Iván lo dice expresamente, y con una playlist de
prueba.
Consequences: La sincronización a YouTube Music se comprueba sobre todo con el servidor falso.

## ADR-035: Llamadas a la vez y horas en `ipc-replay`
Status: accepted (2026-12-01). Concreta ADR-007 para las grabaciones IPC.
Context: Spotify sincroniza en segundo plano: la interfaz pide el estado mientras tanto, y las
respuestas llevan `Date.now()` (`lastSync`, `?v=` de las portadas). Las grabaciones solo tenían
el final de cada llamada, y la prueba de humo cambia `globalThis.__mockSpotifyExtra` sin IPC.
Decision: `wrap()` (main.js, `rust-port`) graba también el comienzo de cada llamada
(`{"start"}`) y los cambios de `__mockSpotifyExtra` (`{"global"}`); `ipc-replay` lanza cada
llamada en su comienzo y la compara al llegar a su respuesta. Una hora de 13 cifras grabada y
otra tomada por Rust durante la misma reproducción cuentan como iguales; una fecha anterior al
comienzo del caso no (comprobado con un fallo sembrado).
Consequences: Las grabaciones anteriores (`smoke-run2/3`) no tienen comienzos ni `global`: sus
llamadas de Spotify durante la sincronización no cuadran hasta volver a grabar la prueba de humo
(abre una ventana: con permiso de Iván).

## ADR-036: Descargas con un YouTube falso y archivos comparados por hash
Status: accepted (2026-12-01). Como ADR-029 para `download`.
Context: `src/downloads.js` importa `yt.js` y `lyrics.js` de verdad también en modo mock, y el
resultado son archivos binarios (Ogg Opus con número de serie al azar, M4A, carátulas).
Decision: En `rust-port`, `BITCHORD_DOWNLOAD_FAKE=<url>` hace que `resolveStream` y
`markRefused` vayan a un servidor falso (`fakes/download.mjs`, puerto 47875) que sirve como
audio las entradas deterministas de `fixtures/mux-cases.mjs`, las carátulas y lrclib. Los casos
comparan los archivos por SHA-1 (`"afterHash"`); en los `.opus`, con el número de serie y el CRC
de cada página Ogg a cero.
Consequences: Comprobado con un fallo sembrado (la etiqueta `encoder` del M4A). La descarga de
verdad (googlevideo con las cabeceras del cliente) usa el mismo código con `src/yt.js` en su
ventana, sin probar aún en vivo.
