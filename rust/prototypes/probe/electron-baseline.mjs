// Referencia para el prototipo (d): el PO token que genera hoy la app Electron (src/potoken.js).
// Uso (desde la raíz del repo): npx electron rust/prototypes/probe/electron-baseline.mjs <videoId>
import { app } from 'electron';
import { tokensFor } from '../../../src/potoken.js';

const videoId = process.argv[process.argv.length - 1];
app.whenReady().then(async () => {
  const t = await tokensFor(videoId);
  console.log(JSON.stringify({ videoId, bytes: t ? Buffer.from(t.player, 'base64url').length : null }));
  app.quit();
});
