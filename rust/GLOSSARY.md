# Glosario

Términos de BitChord, qué significan y cómo se llaman en Rust. Se amplía con cada unidad.

| Término | Significado | Nombre en Rust |
| --- | --- | --- |
| canal IPC | Nombre de una llamada de la interfaz al backend (`api('canal', …)`, lista `channels` de `preload.cjs`) | comando de Tauri con el mismo nombre (ADR-008) |
| evento | Mensaje backend→interfaz (lista `on` de `preload.cjs`), p. ej. `yt-status` | evento de Tauri con el mismo nombre |
| `CLIENTS` | Lista ordenada de clientes de InnerTube con los que se intenta resolver el audio | por decidir (ADR-002) |
| PO token | Token de BotGuard que YouTube exige a los clientes web; ligado al ID del vídeo | por decidir (ADR-002) |
| GVS / `pot=` | PO token que va en la URL del audio | por decidir (ADR-002) |
| `probe()` | Comprobación de que una URL de audio sirve más de ~1 MiB, leyendo ~2,5 MiB | por decidir (ADR-002) |
| cortacircuitos | Pausa de las peticiones a YouTube (2→60 min) tras 429/403 o rechazos seguidos | por decidir (ADR-002) |
| proxy | Servidor local `127.0.0.1:47831` que sirve audio, portadas y archivos locales | por decidir (ADR-010) |
| modo mock | App con datos de prueba sin internet (`npm run mock`) | por decidir (ADR-012) |
