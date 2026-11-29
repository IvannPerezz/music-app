// Comprueba que las constantes de rust/app/src/settings.rs son las de src/settings.js.
// Uso (desde la raíz del repo): node rust/app/tests/check_settings_constants.mjs
import { DEFAULTS, LYRICS_PROVIDERS } from '../../../src/settings.js';
import fs from 'node:fs';

const src = fs.readFileSync(new URL('../src/settings.rs', import.meta.url), 'utf8');
const grab = (name) => {
  const m = src.match(new RegExp(`const ${name}: &str = r#+"([\\s\\S]*?)"#+;`));
  return JSON.parse(m[1]);
};
const d = grab('DEFAULTS_JSON');
const providers = grab('LYRICS_PROVIDERS_JSON');
d.sidebar = grab('SIDEBAR_DEFAULT_JSON');
d.lyricsOrder = providers.map((x) => x.id);

const ka = Object.keys(DEFAULTS), kb = Object.keys(d);
let bad = 0;
ka.forEach((k, i) => {
  if (kb[i] !== k || JSON.stringify(DEFAULTS[k]) !== JSON.stringify(d[k])) { bad++; console.log('diferencia en', i, k, '→', kb[i]); }
});
if (ka.length !== kb.length) { bad++; console.log('claves: js', ka.length, 'rust', kb.length); }
if (JSON.stringify(LYRICS_PROVIDERS) !== JSON.stringify(providers)) { bad++; console.log('LYRICS_PROVIDERS distintos'); }
console.log(bad ? `MAL: ${bad} diferencias` : `OK: ${ka.length} claves y ${providers.length} proveedores iguales`);
process.exit(bad ? 1 : 0);
