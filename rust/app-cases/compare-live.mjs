// Compara una grabación de Electron (record-calls.mjs) con lo que respondió la app de Tauri a las
// mismas llamadas (BITCHORD_YT_CHECK): llamada a llamada, como ipc-replay (el orden de las
// claves no cuenta) y sin mostrar valores, solo la ruta y la forma de la primera diferencia.
// Uso: node rust/app-cases/compare-live.mjs <grabación.jsonl> <tauri.jsonl> <canal,canal…>
import fs from 'node:fs';

const [recFile, gotFile, chList] = process.argv.slice(2);
const chans = chList.split(',');
const read = (f) => fs.readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l));
const rec = read(recFile).filter((r) => chans.includes(r.ch));
// (El segundo archivo puede ser otra grabación de Electron: entonces se filtra igual.)
const got = read(gotFile).filter((r) => chans.includes(r.ch));
const shape = (v) => (v === null || v === undefined ? String(v) : Array.isArray(v) ? `lista de ${v.length}` : typeof v === 'object' ? `objeto (${Object.keys(v).slice(0, 3).join(',')})` : typeof v === 'string' ? `texto de ${[...v].length} car.` : JSON.stringify(v));
function diff(a, b, p = '$') {
  if (a && b && typeof a === 'object' && typeof b === 'object' && Array.isArray(a) === Array.isArray(b)) {
    if (Array.isArray(a)) {
      if (a.length !== b.length) return `${p}: ${a.length} grabados, ${b.length} en Tauri`;
      for (let i = 0; i < a.length; i++) { const d = diff(a[i], b[i], `${p}[${i}]`); if (d) return d; }
      return null;
    }
    for (const k of Object.keys(a)) { if (!(k in b)) return `${p}.${k}: falta en Tauri`; const d = diff(a[k], b[k], `${p}.${k}`); if (d) return d; }
    for (const k of Object.keys(b)) if (!(k in a)) return `${p}.${k}: sobra en Tauri`;
    return null;
  }
  return JSON.stringify(a) === JSON.stringify(b) ? null : `${p}: grabado ${shape(a)}, Tauri ${shape(b)}`;
}
let ok = 0;
rec.forEach((r, i) => {
  const g = got[i];
  const label = `${r.ch}(${JSON.stringify(r.args).slice(1, -1).slice(0, 40)})`;
  if (!g || g.ch !== r.ch) { console.log(`  ✗ ${label}: Tauri no tiene esta llamada`); return; }
  const d = diff(r.res, g.res);
  if (!d) { ok++; console.log(`  ✓ ${label}`); } else console.log(`  ✗ ${label}: ${d}`);
});
console.log(`${ok}/${rec.length} iguales`);
