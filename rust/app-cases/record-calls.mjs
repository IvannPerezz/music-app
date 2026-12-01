// Graba casos IPC concretos con la app Electron en modo mock (ADR-024): para cada
// rust/app-cases/calls/<caso>.json escribe rust/app-cases/ipc/calls-<caso>.jsonl.
//
// Un caso es { "seed": { "<archivo>": "<contenido>" }, "calls": [["settingsSet", {…}], …],
//              "after": ["settings.json"] }:
// - seed: archivos de la carpeta de datos antes de arrancar (la primera línea del .jsonl);
// - calls: llamadas a window.bc, en orden (cada una queda grabada por wrap() en main.js);
// - after: archivos cuyo contenido final se guarda en la última línea, {"after": {…}}, para que
//   ipc-replay compare también lo que queda escrito en disco.
//
// Uso (desde la raíz del repo): node rust/app-cases/record-calls.mjs [caso…]
import { _electron } from 'playwright-core';
import { createRequire } from 'node:module';
import { execFileSync, spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..', '..');
const casesDir = path.join(here, 'calls');
const outDir = path.join(here, 'ipc');
const only = process.argv.slice(2);

// En los casos: "$LIB" dentro de una cadena es la biblioteca de prueba (fixtures/audio-lib);
// {"$folderId": ruta} y {"$trackId": ruta} son los ids que src/local.js da a esa carpeta o archivo.
const LIB = path.join(here, 'fixtures', 'audio-lib');
const sha15 = (s) => crypto.createHash('sha1').update(s).digest('hex').slice(0, 15);
const expand = (v) => {
  if (typeof v === 'string') return v.split('$LIB').join(LIB);
  if (Array.isArray(v)) return v.map(expand);
  if (v && typeof v === 'object') {
    if ('$folderId' in v) return 'F' + sha15(path.resolve(expand(v.$folderId)).toLowerCase());
    if ('$trackId' in v) return 'L' + sha15(expand(v.$trackId));
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, expand(x)]));
  }
  return v;
};
const names = fs.readdirSync(casesDir).filter((f) => f.endsWith('.json')).map((f) => f.slice(0, -5))
  .filter((n) => !only.length || only.includes(n));

for (const name of names) {
  const spec = expand(JSON.parse(fs.readFileSync(path.join(casesDir, name + '.json'), 'utf8')));
  const userData = fs.mkdtempSync(path.join(os.tmpdir(), 'bitchord-calls-'));
  // "$USERDATA" en el contenido de un archivo de partida: la carpeta de datos (escapada para JSON).
  // La primera línea la guarda ("userData"); ipc-replay pone la suya en su lugar.
  const udJson = JSON.stringify(userData).slice(1, -1);
  for (const [f, content] of Object.entries(spec.seed || {})) {
    fs.mkdirSync(path.dirname(path.join(userData, f)), { recursive: true });
    fs.writeFileSync(path.join(userData, f), String(content).split('$USERDATA').join(udJson));
  }
  const out = path.join(outDir, `calls-${name}.jsonl`);
  // "mock": false graba la app de verdad (con internet), para lo que el modo mock sustituye
  // (letras, ADR-029). La primera línea lo dice para que ipc-replay haga lo mismo.
  const mock = spec.mock !== false;
  // "fakes": { "VARIABLE": "script.mjs" }: servidores falsos de rust/app-cases/fakes. Cada uno
  // escribe «PORT n» (la variable es su URL) o «VALUE x» (la variable vale x), y guarda lo que
  // recibe en un archivo, que acaba en la línea {"fakeLog": …} (ADR-029). ipc-replay hace lo mismo.
  const fakes = [];
  const fakeEnv = {};
  const fakeLogs = {};
  for (const [name, script] of Object.entries(spec.fakes || {})) {
    const logFile = path.join(userData, `fake-${name}.log`);
    const child = spawn(process.execPath, [path.join(here, 'fakes', script), logFile], { stdio: ['ignore', 'pipe', 'inherit'] });
    const value = await new Promise((resolve, reject) => {
      child.stdout.on('data', (d) => {
        const p = /PORT (\d+)/.exec(String(d)); if (p) resolve(`http://127.0.0.1:${p[1]}`);
        const v = /VALUE (\S+)/.exec(String(d)); if (v) resolve(v[1]);
      });
      child.once('exit', () => reject(new Error(`${script} terminó sin puerto`)));
    });
    fakes.push(child);
    fakeEnv[name] = value;
    fakeLogs[name] = logFile;
  }
  // "env": variables de entorno de la app en este caso (p. ej. BITCHORD_MOCK_UPDATE).
  fs.writeFileSync(out, JSON.stringify({ seed: spec.seed || {}, mock, fakes: spec.fakes || {}, env: spec.env || {}, userData }) + '\n');
  // BITCHORD_HIDE_WINDOW: la ventana no se muestra (main.js, rama rust-port).
  // BITCHORD_DISCORD_PIPE: nunca el Discord de verdad (src/discord.js), salvo un Discord falso.
  // BITCHORD_TEST_SEQ_IDS: ids de servidores WebDAV en orden (src/sources/webdav.js).
  const env = { ...process.env, BITCHORD_DISCORD_PIPE: 'bitchord-grabacion-sin-discord-', BITCHORD_TEST_SEQ_IDS: '1', ...fakeEnv, BITCHORD_HIDE_WINDOW: '1', BITCHORD_USERDATA: userData, BITCHORD_RECORD_IPC: out, BITCHORD_TEST_EXPORT: path.join(userData, 'prueba.bitchord') };
  Object.assign(env, spec.env || {});
  if (mock) env.BITCHORD_MOCK = '1'; else delete env.BITCHORD_MOCK;
  const app = await _electron.launch({ executablePath: createRequire(import.meta.url)('electron'), args: [root], env });
  const win = await app.firstWindow();
  // Las llamadas que hace la propia interfaz al arrancar se quedan: pueden cambiar el estado.
  await win.waitForTimeout(1500);
  const pending = [];
  for (const [fn, ...args] of spec.calls) {
    // ["wait", ms]: pausa (para que termine algo que la app hace sola, como un escaneo).
    // También queda en la grabación ({"wait": ms}) para que ipc-replay espere lo mismo.
    if (fn === 'wait') { fs.appendFileSync(out, JSON.stringify({ wait: args[0] }) + '\n'); await win.waitForTimeout(args[0]); continue; }
    // ["start", fn, …args]: lanza la llamada sin esperarla (para llamar a otras mientras tanto).
    // main.js graba su comienzo ({"start": canal, "args": …}); ipc-replay la lanza en ese punto y
    // la compara al llegar a su respuesta.
    if (fn === 'start') {
      const [f, ...a] = args;
      pending.push(win.evaluate(([g, b]) => window.bc[g](...b), [f, a]));
      await win.waitForTimeout(50);
      continue;
    }
    // ["global", nombre, valor]: lo que hacen las pruebas con app.evaluate (main.js lo graba).
    if (fn === 'global') { await app.evaluate((_e, [n, v]) => { globalThis[n] = v; }, args); continue; }
    // (playerState es un ipcRenderer.send: main.js lo graba como {"send": canal, "arg": …}, también
    // los que manda la propia interfaz.)
    await win.evaluate(([f, a]) => window.bc[f](...a), [fn, args]);
  }
  await Promise.all(pending);
  await win.waitForTimeout(300);
  // Sin cerrar la ventana: al cerrarla, main.js guarda `windowBounds` (grupo «Ventana y sistema»),
  // y lo que se compara aquí es solo lo que escriben las llamadas.
  // `proc.kill()` no cierra los procesos hijos de Electron en Windows: taskkill con /T sí.
  const pid = app.process().pid;
  try { execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' }); } catch {}
  await new Promise((r) => setTimeout(r, 1500));
  for (const f of fakes) f.kill();
  const keep = fs.readFileSync(out, 'utf8').trim().split('\n');
  const after = {};
  for (const f of spec.after || []) { try { after[f] = fs.readFileSync(path.join(userData, f), 'utf8'); } catch { after[f] = null; } }
  if (spec.fakes) {
    const fakeLog = {};
    for (const [name, f] of Object.entries(fakeLogs)) {
      try { fakeLog[name] = fs.readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)); } catch { fakeLog[name] = []; }
    }
    keep.push(JSON.stringify({ fakeLog }));
  }
  // "afterHash": archivos binarios (audio, portadas): su SHA-1, o null si no existen. En los .opus,
  // el número de serie Ogg (al azar en webmToOggOpus) y el CRC de cada página van a cero antes.
  const oggNorm = (b) => {
    for (let i = 0; i + 27 <= b.length && b.toString('latin1', i, i + 4) === 'OggS';) {
      b.fill(0, i + 14, i + 18); b.fill(0, i + 22, i + 26);
      const n = b[i + 26]; let len = 27 + n;
      for (let k = 0; k < n; k++) len += b[i + 27 + k];
      i += len;
    }
    return b;
  };
  const afterHash = {};
  for (const f of spec.afterHash || []) {
    try {
      const b = fs.readFileSync(path.join(userData, f));
      afterHash[f] = crypto.createHash('sha1').update(f.endsWith('.opus') ? oggNorm(b) : b).digest('hex');
    } catch { afterHash[f] = null; }
  }
  if (spec.afterHash) keep.push(JSON.stringify({ afterHash }));
  if (spec.after) keep.push(JSON.stringify({ after }));
  fs.writeFileSync(out, keep.join('\n') + '\n');
  // Los procesos hijos de Electron pueden tardar en soltar la carpeta: se borra si se puede.
  try { fs.rmSync(userData, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); } catch {}
  console.log(`${name}: ${keep.length - 1 - (spec.after ? 1 : 0)} llamadas (con las de la interfaz al arrancar) → ${path.relative(root, out)}`);
}
