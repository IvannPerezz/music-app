// Comprueba que rust/app/src/os_crypt.rs y safeStorage de Electron se entienden (ADR-018).
// Sin ventana. Uso (desde la raíz del repo):
//   npx electron rust/app-cases/fixtures/safestorage-check.mjs <carpeta> cifrar   → <carpeta>/electron.b64
//   npx electron rust/app-cases/fixtures/safestorage-check.mjs <carpeta> descifrar → lee <carpeta>/rust.b64
import { app, safeStorage } from 'electron';
import fs from 'node:fs';
import path from 'node:path';

const [dir, mode] = process.argv.slice(-2);
app.setPath('userData', dir);
app.whenReady().then(() => {
  try {
    if (mode === 'cifrar') {
      fs.writeFileSync(path.join(dir, 'electron.b64'), safeStorage.encryptString('contraseña ñ 🎵').toString('base64'));
      console.log('ELECTRON_CIFRO');
    } else {
      const s = safeStorage.decryptString(Buffer.from(fs.readFileSync(path.join(dir, 'rust.b64'), 'utf8'), 'base64'));
      console.log('ELECTRON_LEE ' + JSON.stringify(s));
    }
  } catch (e) { console.log('ERROR ' + e.message); }
  app.quit();
});
